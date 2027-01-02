//! `--create`: a new app, from `template/` or from a copy of another app.

use crate::files::{Res, env, full, named_by, read, read_text, replace_words, shown, usage, write};
use crate::{root, say};
use rdil_install::{json, toml, version};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What the command line asked for.
pub struct Plan {
    pub folder: String,
    pub title: String,
    pub id: String,
    pub rdil: String,
    pub db: bool,
    pub skeleton: bool,
    pub skeleton_dir: String,
}

impl Default for Plan {
    fn default() -> Plan {
        let none = String::new;
        Plan { folder: none(), title: none(), id: none(), rdil: "local".into(), db: false, skeleton: false, skeleton_dir: none() }
    }
}

pub struct App {
    dir: PathBuf,
    /// letters and digits: the cargo package, the exe, the last part of the id
    slug: String,
    title: String,
    id: String,
    rdil: String,
}

/// Java's and Rust's own words, which no part of a package name may be.
const KEYWORDS: &[&str] = &[
    "abstract", "as", "assert", "async", "await", "become", "boolean", "box", "break", "byte", "case", "catch", "char", "class", "const", "continue",
    "crate", "default", "do", "double", "dyn", "else", "enum", "extends", "extern", "false", "final", "finally", "float", "fn", "for", "gen", "goto", "if",
    "impl", "implements", "import", "in", "instanceof", "int", "interface", "let", "long", "loop", "macro", "match", "mod", "move", "mut", "native", "new",
    "null", "override", "package", "priv", "private", "protected", "pub", "public", "ref", "return", "self", "short", "static", "strictfp", "struct", "super",
    "switch", "synchronized", "this", "throw", "throws", "trait", "transient", "true", "try", "type", "typeof", "union", "unsafe", "unsized", "use",
    "virtual", "void", "volatile", "where", "while", "yield",
];

/// Names cargo or rdil uses itself: the slug is a cargo package and, with --from-skeleton, a Rust
/// module beside the app's others. ("app": the build scripts name an app in such a folder after the
/// one above.)
const TAKEN: &[&str] = &[
    "alloc", "app", "build", "core", "deps", "examples", "globals", "incremental", "main", "qry", "rdil", "rdilc", "req", "std", "test",
];

impl App {
    /// What the app is called, worked out from the folder and the options, or why it cannot be.
    pub fn plan(p: &Plan) -> Res<App> {
        let dir = full(&p.folder);
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(c) = name.chars().find(|c| !c.is_ascii_alphanumeric() && !"-_ ".contains(*c)) {
            return Err(usage(format!("\"{name}\": an app's folder is named with letters, digits, - and _, not {c} (--name takes any title)")));
        }
        let slug: String = name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
        if !slug.starts_with(|c: char| c.is_ascii_lowercase()) {
            return Err(usage(format!("\"{name}\": an app's folder starts with a letter")));
        }
        if KEYWORDS.contains(&slug.as_str()) || TAKEN.contains(&slug.as_str()) {
            return Err(usage(format!("\"{slug}\" means something to a compiler the app is built with: name the folder something else")));
        }

        let mut title = p.title.trim().to_string();
        if title.is_empty() {
            title = name[..1].to_ascii_uppercase() + &name[1..];
        }
        // It goes into JSON, XML, TOML and .dil text: what would need writing differently in each is refused.
        if title.chars().any(|c| c.is_control() || "\"\\<>&{}$;@".contains(c)) {
            return Err(usage(format!("--name \"{title}\": not with quotes, backslashes or any of < > & {{ }} $ ; @")));
        }

        let id = if p.id.is_empty() { format!("com.example.{slug}") } else { p.id.clone() };
        let words: Vec<&str> = id.split('.').collect();
        let good = |w: &&str| w.starts_with(|c: char| c.is_ascii_lowercase()) && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
        if words.len() < 2 || !words.iter().all(good) {
            return Err(usage(format!(
                "--id \"{id}\": two or more words joined by dots, each a small letter and then small letters and digits, like org.example.myapp (Android and Apple both take that)"
            )));
        }
        if let Some(w) = words.iter().find(|w| KEYWORDS.contains(*w)) {
            return Err(usage(format!("--id \"{id}\": Android does not take \"{w}\" in a package name")));
        }
        if p.rdil != "local" && version::selector(&p.rdil).is_err() {
            return Err(usage(format!("--rdil \"{}\": local, or a version like 1.0.0.7 or 1.0 (RDIL_VERSIONS.md)", p.rdil)));
        }
        Ok(App { dir, slug, title, id, rdil: p.rdil.clone() })
    }
}

/// Path under the app's folder, with forward slashes -> bytes.
type Files = BTreeMap<String, Vec<u8>>;

/// Every file under `dir` but those `skip` refuses, by its path from there. A folder refused is not
/// looked into.
fn files_under(dir: &Path, skip: &dyn Fn(&str, bool) -> bool) -> Res<Files> {
    fn walk(dir: &Path, at: &str, skip: &dyn Fn(&str, bool) -> bool, out: &mut Files) -> Res<()> {
        for e in std::fs::read_dir(dir).map_err(|e| format!("could not read {}: {e}", shown(dir)))?.flatten() {
            let path = e.path();
            let rel = format!("{at}{}", e.file_name().to_string_lossy());
            if skip(&rel, path.is_dir()) {
                continue;
            }
            if path.is_dir() {
                walk(&path, &format!("{rel}/"), skip, out)?;
            } else if path.is_file() {
                out.insert(rel, read(&path)?);
            }
        }
        Ok(())
    }
    let mut out = Files::new();
    walk(dir, "", skip, &mut out)?;
    Ok(out)
}

/// template/<set>'s files over what is there already, ".in" off their names and the @WORDS@ filled in.
fn add_template(files: &mut Files, root: &Path, set: &str, app: &App) -> Res<()> {
    let dir = root.join("tools/rdil-cli/template").join(set);
    if !dir.is_dir() {
        return Err(format!("{} has no app template ({}): it is an rdil from before `rdil --create`", shown(root), shown(&dir)).into());
    }
    for (path, bytes) in files_under(&dir, &|_, _| false)? {
        let text = String::from_utf8_lossy(&bytes).replace("@SLUG@", &app.slug).replace("@TITLE@", &app.title).replace("@ID@", &app.id).replace("@RDIL@", &app.rdil);
        files.insert(path.trim_end_matches(".in").to_string(), text.into_bytes());
    }
    Ok(())
}

/// The value of `name="..."` in XML text.
fn xml_attr(text: &str, name: &str) -> Option<String> {
    text.match_indices(name).find_map(|(at, _)| {
        let before = text[..at].chars().next_back();
        let rest = text[at + name.len()..].trim_start().strip_prefix('=')?.trim_start().strip_prefix('"')?;
        before.is_some_and(char::is_whitespace).then(|| rest.split('"').next().unwrap_or_default().to_string())
    })
}

/// Manifest.json's text with `"rdil"` saying `rdil`.
fn with_rdil(text: &str, rdil: &str) -> String {
    for (at, key) in text.match_indices("\"rdil\"") {
        let rest = &text[at + key.len()..];
        let Some(value) = rest.trim_start().strip_prefix(':').map(str::trim_start).and_then(|v| v.strip_prefix('"')) else { continue };
        let Some(end) = value.find('"') else { continue };
        return format!("{}\"rdil\": \"{rdil}\"{}", &text[..at], &value[end + 1..]);
    }
    match text.find('{') {
        Some(at) => format!("{}\n  \"rdil\": \"{rdil}\",{}", &text[..=at], &text[at + 1..]),
        None => text.to_string(),
    }
}

/// A copy of the app in `from`, under the new app's names.
fn copy_skeleton(from: &Path, app: &App) -> Res<Files> {
    let cargo = from.join("Cargo.toml");
    let builds = from.join("build.rs");
    if !cargo.is_file() || !builds.is_file() || !read_text(&builds)?.contains("rdilc::build::") {
        return Err(format!("{} is not an rdil app (no Cargo.toml and build.rs that calls rdilc::build)", shown(from)).into());
    }
    let text = read_text(&cargo)?;
    let table = toml::parse(&text).map_err(|e| format!("{}: {e}", shown(&cargo)))?;
    let Some(old_slug) = table.table("package").and_then(|p| p.get("name")).and_then(toml::Value::as_str) else {
        return Err(format!("no package name in {}", shown(&cargo)).into());
    };
    // What only its own place can give it: the workspace it is a member of, a crate beside it.
    let packed: String = text.lines().filter(|l| !l.trim_start().starts_with('#')).flat_map(str::chars).filter(|c| !c.is_whitespace()).collect();
    if packed.contains("workspace=true") || packed.contains("path=\"..") {
        return Err(format!("{} takes things from outside its own folder (`workspace = true`, or a crate by `path = \"..\"`): a copy of it would not build", shown(&cargo)).into());
    }

    let files = files_under(from, &|rel, folder| {
        // What a build or a session left, and the app's own tools, which name its paths.
        const FOLDERS: &[&str] = &[".git", ".vs", ".vscode", ".cargo", "target", "build", "out", "tools", "chats"];
        const FILES: &[&str] = &["README.md", "Cargo.lock", "rdil-root.txt", "rust-toolchain.toml", "dil2rdil.diff", "dil2rdil-report.md"];
        let leaf = rel.rsplit('/').next().unwrap_or(rel);
        // (a tests folder that is a crate of its own has those too)
        if folder { FOLDERS.contains(&rel) || leaf == "target" || leaf == ".cargo" } else { FILES.contains(&rel) || leaf == "Cargo.lock" }
    })?;

    // What it is called now, as its manifests say.
    let (mut ids, mut names): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let note = |to: &mut Vec<String>, v: Option<String>| {
        if let Some(v) = v.filter(|v| !v.is_empty() && !to.contains(v)) {
            to.push(v);
        }
    };
    for (path, bytes) in &files {
        let text = String::from_utf8_lossy(bytes);
        if !path.contains('/') && path.contains("Manifest") && path.ends_with(".json") {
            let Ok(json::Value::Object(members)) = json::parse(text.trim_start_matches('\u{feff}')) else { continue };
            for (k, v) in members {
                let json::Value::Str(v) = v else { continue };
                match k.as_str() {
                    "name" => note(&mut names, Some(v)),
                    "id" | "bundle_id" if v.contains('.') => note(&mut ids, Some(v)),
                    _ => {}
                }
            }
        } else if path == "AndroidManifest.xml" {
            note(&mut ids, xml_attr(&text, "package"));
            note(&mut names, xml_attr(&text, "android:label").filter(|l| !l.starts_with('@')));
        }
    }
    ids.sort_by_key(|v| std::cmp::Reverse(v.len()));
    names.sort_by_key(|v| std::cmp::Reverse(v.len()));

    let mut out = Files::new();
    for (path, bytes) in files {
        let to = replace_words(&path, old_slug, &app.slug);
        let text = match String::from_utf8(bytes) {
            Ok(t) if !t.contains('\0') => t,
            Ok(t) => {
                out.insert(to, t.into_bytes());
                continue;
            }
            Err(e) => {
                out.insert(to, e.into_bytes()); // a picture, a font
                continue;
            }
        };
        // Through marks, so a new name that holds an old one is not replaced again.
        let mut text = ids.iter().fold(text, |t, id| replace_words(&t, id, "\u{1}"));
        for v in &names {
            // A title of one word ("Notes") can be a component's or a struct's name too: only where it
            // is a whole string, or in a manifest.
            text = if v.contains(' ') || to.ends_with(".json") || to.ends_with(".xml") { replace_words(&text, v, "\u{2}") } else { text.replace(&format!("\"{v}\""), "\"\u{2}\"") };
        }
        text = replace_words(&text, old_slug, &app.slug).replace('\u{1}', &app.id).replace('\u{2}', &app.title);
        if to == "Manifest.json" {
            text = with_rdil(&text, &app.rdil);
        }
        out.insert(to, text.into_bytes());
    }
    Ok(out)
}

/// The folder --from-skeleton copies when it names none: RDIL_SKELETON's or an rdil-skeleton.txt's, for
/// who has one of their own, else the checkout's.
fn default_skeleton(root: &Path) -> Res<PathBuf> {
    let e = env("RDIL_SKELETON");
    if !e.is_empty() {
        return Ok(full(e));
    }
    let here = std::env::current_dir().unwrap_or_default();
    if let Some(d) = named_by("rdil-skeleton.txt", &here)? {
        return Ok(d);
    }
    Ok(named_by("rdil-skeleton.txt", root)?.unwrap_or_else(|| root.join("samples").join("appskeleton")))
}

pub fn create(root: &Path, app: &App, plan: &Plan) -> Res<()> {
    let empty = std::fs::read_dir(&app.dir).is_ok_and(|mut d| d.next().is_none());
    if app.dir.exists() && !empty {
        return Err(format!("{} exists already and is not an empty folder; nothing was written", shown(&app.dir)).into());
    }

    let mut files = Files::new();
    add_template(&mut files, root, "common", app)?;
    if plan.skeleton {
        let from = if plan.skeleton_dir.is_empty() { default_skeleton(root)? } else { full(&plan.skeleton_dir) };
        if app.dir.starts_with(&from) {
            return Err(format!("the new app's folder is inside the skeleton's ({})", shown(&from)).into());
        }
        let copy = copy_skeleton(&from, app)?;
        if plan.db {
            if !copy.get("Cargo.toml").is_some_and(|t| String::from_utf8_lossy(t).lines().any(|l| l.trim_start().starts_with("rdil-sql"))) {
                return Err(format!("--add-db goes with the built-in template: {} has no database of its own to start from", shown(&from)).into());
            }
            say("--add-db: the skeleton has a database already, which the app keeps\n");
        }
        files.extend(copy);
    } else {
        add_template(&mut files, root, "app", app)?;
        if plan.db {
            add_template(&mut files, root, "db", app)?;
        }
    }
    // Said only when the app would not find this checkout by looking up from its folder.
    let same = |d: PathBuf| std::fs::canonicalize(d).ok() == std::fs::canonicalize(root).ok();
    if !root::of_app(&app.dir)?.is_some_and(same) {
        let text = format!(
            "# Where rdil is on this machine: the checkout this app builds with (rdil's RDIL_VERSIONS.md, \"Which rdil\n\
             # checkout builds an app\"). Not for git: .gitignore leaves it out.\n{}\n",
            shown(root)
        );
        files.insert("rdil-root.txt".into(), text.into_bytes());
    }

    for (path, bytes) in &files {
        write(&app.dir.join(path), bytes)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(app.dir.join("build.sh"), std::fs::Permissions::from_mode(0o755));
    }

    let uses = if app.rdil == "local" { format!("{}, its own files", shown(root)) } else { app.rdil.clone() };
    say(&format!("{} ({}): {} files in {}\n\n  rdil       {uses}\n", app.title, app.id, files.len(), shown(&app.dir)));
    say(if cfg!(windows) {
        "  build      .\\build.ps1                          everything this machine can build
             .\\build.ps1 -Platform windows -Run   a Windows program, started
             .\\build.ps1 -Install                 an APK, on the attached phone
  elsewhere  ./build.sh (Linux, macOS, Android)
"
    } else if cfg!(target_os = "macos") {
        "  build      ./build.sh                         everything this machine can build
             ./build.sh --platform macos --run  a Mac app, started
             ./build.sh --install               an APK, on the attached phone
  elsewhere  .\\build.ps1 (Windows, Android)
"
    } else {
        "  build      ./build.sh                         everything this machine can build
             ./build.sh --platform linux --run  a Linux program, started
             ./build.sh --install               an APK, on the attached phone
  elsewhere  .\\build.ps1 (Windows, Android)
"
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifests() {
        assert_eq!(with_rdil(r#"{ "rdil" : "1.0", "a": 1 }"#, "local"), r#"{ "rdil": "local", "a": 1 }"#);
        assert_eq!(with_rdil(r#"{ "a": 1 }"#, "local"), "{\n  \"rdil\": \"local\", \"a\": 1 }");
        assert_eq!(xml_attr("<manifest xmlns:a=\"x\"\n    package=\"org.a.b\">", "package").as_deref(), Some("org.a.b"));
        assert_eq!(xml_attr("<!-- the package, the label -->", "package"), None);
    }

    #[test]
    fn names() {
        let plan = |folder: &str, id: &str| App::plan(&Plan { folder: folder.into(), id: id.into(), ..Plan::default() });
        let a = plan("x/My-Notes_2", "").unwrap_or_else(|f| panic!("{}", f.what));
        assert_eq!((a.slug.as_str(), a.title.as_str(), a.id.as_str()), ("mynotes2", "My-Notes_2", "com.example.mynotes2"));
        for (folder, id) in [("mod", ""), ("app", ""), ("9lives", ""), ("a+b", ""), ("ok", "single"), ("ok", "org.new.x"), ("ok", "org.Example.x")] {
            assert!(plan(folder, id).is_err_and(|f| f.code == 2), "{folder} {id}");
        }
        assert!(plan("ok", "org.app.test").is_ok());
    }
}
