//! Intents and the FileProvider (DIL's dil_android.cpp, "Intents and the FileProvider"):
//! a URL opened, files and text shared, a file opened in another app, and which apps can.
//!
//! A path here is relative to the app's files directory, never absolute and never with a
//! "..": the same root DilFileProvider serves. Those calls need the app's `file_provider`
//! feature, which puts the provider in the APK and its manifest.

use crate::activity::{package_id, with_activity};
use crate::loge;
use rdil_sys::android::glue::Activity;
use rdil_sys::android::jni::{Env, Obj, Ref, Val};

const NEW_TASK: i32 = 0x1000_0000;
const GRANT_READ: i32 = 1;

/// Uri.parse()
pub(crate) fn parse_uri(env: Env, s: &str) -> Option<Obj> {
    let (cls, s) = (env.class(c"android/net/Uri")?, env.jstring(s)?);
    env.s_obj(&cls, c"parse", c"(Ljava/lang/String;)Landroid/net/Uri;", &[Val::L(&s)])
}

/// An Intent being put together. Every setter answers the Intent itself, let go at once.
struct Intent {
    env: Env,
    cls: Obj,
    it: Obj,
}

impl Intent {
    fn new(env: Env, action: &str) -> Option<Intent> {
        let cls = env.class(c"android/content/Intent")?;
        let action = env.jstring(action)?;
        let it = env.new_object(&cls, c"(Ljava/lang/String;)V", &[Val::L(&action)])?;
        Some(Intent { env, cls, it })
    }

    fn set_type(&self, mime: &str) -> Option<()> {
        let t = self.env.jstring(mime)?;
        self.env.obj(&self.it, c"setType", c"(Ljava/lang/String;)Landroid/content/Intent;", &[Val::L(&t)]).map(drop)
    }

    fn add_flags(&self, flags: i32) -> Option<()> {
        self.env.obj(&self.it, c"addFlags", c"(I)Landroid/content/Intent;", &[Val::I(flags)]).map(drop)
    }

    /// startActivity(this); false when nothing takes it (ActivityNotFoundException).
    fn start(&self, a: &Activity) -> bool {
        start(self.env, a, &self.it)
    }

    /// startActivity(createChooser(this, title)); an empty title is the platform's own.
    fn choose(&self, a: &Activity, title: &str) -> bool {
        let title = if title.is_empty() { None } else { self.env.jstring(title) };
        let title = title.as_ref().map_or(Val::Null, |t| Val::L(t));
        let chooser = self.env.s_obj(&self.cls, c"createChooser", c"(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;", &[Val::L(&self.it), title]);
        chooser.is_some_and(|c| start(self.env, a, &c))
    }
}

fn start(env: Env, a: &Activity, intent: &dyn Ref) -> bool {
    env.void(&a.object, c"startActivity", c"(Landroid/content/Intent;)V", &[Val::L(intent)])
}

/// ACTION_VIEW of a URL: the browser for http(s), the dialer for tel:, the mail app for
/// mailto:. False when nothing handles it.
pub fn open_url(url: &str) -> bool {
    let ok = with_activity(|env, a| {
        let cls = env.class(c"android/content/Intent")?;
        let (view, uri) = (env.jstring("android.intent.action.VIEW")?, parse_uri(env, url)?);
        let it = env.new_object(&cls, c"(Ljava/lang/String;Landroid/net/Uri;)V", &[Val::L(&view), Val::L(&uri)])?;
        let i = Intent { env, cls, it };
        i.add_flags(NEW_TASK)?;
        i.start(a).then_some(())
    });
    let ok = ok.flatten().is_some();
    if !ok {
        loge(&format!("openUrlExternally({url}): nothing opened it"));
    }
    ok
}

/// RFC 3986's unreserved characters and '/' pass through; everything else is %XX.
fn percent_encode(s: &str) -> String {
    const HEX: &[u8] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 15) as usize] as char);
        }
    }
    out
}

/// "content://<applicationId>.dilfileprovider/<path>", percent-encoded. None before there
/// is an activity.
pub fn content_uri_for(path_under_files_dir: &str) -> Option<String> {
    let pkg = package_id();
    (!pkg.is_empty()).then(|| format!("content://{pkg}.dilfileprovider/{}", percent_encode(path_under_files_dir)))
}

/// ACTION_SEND through the system chooser: the receiving app gets read access to the file
/// until it is done. An empty title is the platform's own wording.
pub fn share_file(path: &str, mime: &str, title: &str) -> bool {
    share_files(&[path.to_string()], mime, "", title)
}

pub fn share_text(text: &str, title: &str) -> bool {
    share_files(&[], "text/plain", text, title)
}

/// The same chooser for text and any number of files: EXTRA_TEXT when there is text,
/// EXTRA_STREAM with one file (ACTION_SEND) or a list of them (ACTION_SEND_MULTIPLE).
pub fn share_files(paths: &[String], mime: &str, text: &str, title: &str) -> bool {
    if text.is_empty() && paths.is_empty() {
        return false;
    }
    let ok = with_activity(|env, a| {
        let uris = paths.iter().map(|p| parse_uri(env, &content_uri_for(p)?)).collect::<Option<Vec<Obj>>>()?;
        let i = Intent::new(env, if uris.len() > 1 { "android.intent.action.SEND_MULTIPLE" } else { "android.intent.action.SEND" })?;
        if !text.is_empty() {
            let (key, value) = (env.jstring("android.intent.extra.TEXT")?, env.jstring(text)?);
            env.obj(&i.it, c"putExtra", c"(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;", &[Val::L(&key), Val::L(&value)])?;
        }
        let stream = env.jstring("android.intent.extra.STREAM")?;
        if let [one] = &uris[..] {
            env.obj(&i.it, c"putExtra", c"(Ljava/lang/String;Landroid/os/Parcelable;)Landroid/content/Intent;", &[Val::L(&stream), Val::L(one)])?;
        } else if !uris.is_empty() {
            let list = env.new_object(&env.class(c"java/util/ArrayList")?, c"()V", &[])?;
            for u in &uris {
                env.boolean(&list, c"add", c"(Ljava/lang/Object;)Z", &[Val::L(u)])?;
            }
            env.obj(&i.it, c"putParcelableArrayListExtra", c"(Ljava/lang/String;Ljava/util/ArrayList;)Landroid/content/Intent;", &[Val::L(&stream), Val::L(&list)])?;
        }
        i.set_type(if uris.is_empty() { "text/plain" } else { mime })?;
        if !uris.is_empty() {
            i.add_flags(GRANT_READ)?;
        }
        // startActivity moves EXTRA_STREAM into the chooser's ClipData, with the grant
        i.choose(a, title).then_some(())
    });
    let ok = ok.flatten().is_some();
    if !ok {
        loge(&format!("share ({} chars, {} files): nothing opened it", text.len(), paths.len()));
    }
    ok
}

/// An app that answers ACTION_VIEW of a type: enough to list it, and to open with it later.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppHandler {
    pub label: String,
    pub package: String,
    pub activity: String,
}

fn package_manager(env: Env, a: &Activity) -> Option<Obj> {
    env.obj(&a.object, c"getPackageManager", c"()Landroid/content/pm/PackageManager;", &[])
}

const LOAD_LABEL: &std::ffi::CStr = c"(Landroid/content/pm/PackageManager;)Ljava/lang/CharSequence;";

/// Every activity that answers ACTION_VIEW of `mime`. Needs the matching
/// <queries><intent> in the app's manifest (Android 11 hides the rest).
pub fn query_handlers(mime: &str) -> Vec<AppHandler> {
    with_activity(|env, a| {
        let i = Intent::new(env, "android.intent.action.VIEW")?;
        i.set_type(mime)?;
        let pm = package_manager(env, a)?;
        let list = env.obj(&pm, c"queryIntentActivities", c"(Landroid/content/Intent;I)Ljava/util/List;", &[Val::L(&i.it), Val::I(0)])?;
        let n = env.int(&list, c"size", c"()I", &[])?;
        let mut out = Vec::new();
        for k in 0..n {
            let Some(ri) = env.obj(&list, c"get", c"(I)Ljava/lang/Object;", &[Val::I(k)]) else { continue };
            let Some(ai) = env.get_obj(&ri, c"activityInfo", c"Landroid/content/pm/ActivityInfo;") else { continue };
            let text = |name| env.get_obj(&ai, name, c"Ljava/lang/String;").map(|s| env.text(&s)).unwrap_or_default();
            let (package, activity) = (text(c"packageName"), text(c"name"));
            if package.is_empty() {
                continue;
            }
            let label = env.obj(&ri, c"loadLabel", LOAD_LABEL, &[Val::L(&pm)]).map(|l| env.text_of(&l)).unwrap_or_default();
            out.push(AppHandler { label: if label.is_empty() { package.clone() } else { label }, package, activity });
        }
        Some(out)
    })
    .flatten()
    .unwrap_or_default()
}

/// new ComponentName(package, activity)
fn component(env: Env, package: &str, activity: &str) -> Option<Obj> {
    let (p, a) = (env.jstring(package)?, env.jstring(activity)?);
    env.new_object(&env.class(c"android/content/ComponentName")?, c"(Ljava/lang/String;Ljava/lang/String;)V", &[Val::L(&p), Val::L(&a)])
}

/// The label now of an activity asked about earlier; `package` itself once that app is
/// gone.
pub fn handler_label(package: &str, activity: &str) -> String {
    let label = with_activity(|env, a| {
        if activity.is_empty() {
            return None;
        }
        let pm = package_manager(env, a)?;
        let ai = env.obj(&pm, c"getActivityInfo", c"(Landroid/content/ComponentName;I)Landroid/content/pm/ActivityInfo;", &[Val::L(&component(env, package, activity)?), Val::I(0)])?;
        env.obj(&ai, c"loadLabel", LOAD_LABEL, &[Val::L(&pm)]).map(|l| env.text_of(&l))
    });
    label.flatten().unwrap_or_else(|| package.to_string())
}

/// ACTION_VIEW of a file under the files directory. `with` names the app to open it with;
/// None opens the system's chooser. False when nothing on the device can.
pub fn open_file(path: &str, mime: &str, with: Option<(&str, &str)>) -> bool {
    let ok = with_activity(|env, a| {
        let uri = parse_uri(env, &content_uri_for(path)?)?;
        let i = Intent::new(env, "android.intent.action.VIEW")?;
        let ty = env.jstring(mime)?;
        env.obj(&i.it, c"setDataAndType", c"(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;", &[Val::L(&uri), Val::L(&ty)])?;
        i.add_flags(GRANT_READ | NEW_TASK)?;
        match with {
            Some((package, activity)) => {
                env.obj(&i.it, c"setComponent", c"(Landroid/content/ComponentName;)Landroid/content/Intent;", &[Val::L(&component(env, package, activity)?)])?;
                i.start(a).then_some(())
            }
            None => i.choose(a, "").then_some(()),
        }
    });
    let ok = ok.flatten().is_some();
    if !ok {
        loge(&format!("open_file({path}): nothing opened it"));
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_are_percent_encoded() {
        assert_eq!(percent_encode("a b/é.txt"), "a%20b/%C3%A9.txt");
    }
}
