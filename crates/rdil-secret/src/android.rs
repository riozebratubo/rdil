//! Android: AES-256-GCM under an AndroidKeyStore key, through dil.DilSecret (java/, dexed
//! by build.rs). A blob is one byte of IV length, the IV, then the ciphertext and its tag.

use rdil_sys::android::jni::{Env, Global, Obj, Val, take_thrown};
use std::sync::{Mutex, OnceLock};

static SECRET_DEX: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/secret.dex"));

/// DilSecret, looked up once a process; asked again while there is no Context yet.
fn class(env: &Env) -> Option<Obj> {
    static CLS: OnceLock<Mutex<Option<Option<Global>>>> = OnceLock::new();
    let m = CLS.get_or_init(Default::default);
    let mut c = m.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(g) = &*c {
        return g.as_ref().and_then(|g| env.local(g));
    }
    let a = rdil_sys::android::glue::activity()?; // no Context yet: not an answer
    // KeyGenParameterSpec is API 23
    if SECRET_DEX.is_empty() || a.sdk < 23 {
        *c = Some(None);
        return None;
    }
    let cls = env.dex_class(&a.object, a.sdk, SECRET_DEX, "dil.DilSecret", "dil_secret.dex");
    let ok = cls.as_ref().is_some_and(|cl| env.has_static(cl, c"seal", c"(Ljava/lang/String;[B)[B") && env.has_static(cl, c"open", c"(Ljava/lang/String;[B)[B"));
    let _ = take_thrown();
    *c = Some(if ok { cls.as_ref().and_then(|cl| env.global(cl)) } else { None });
    if ok { cls } else { None }
}

fn call(method: &std::ffi::CStr, key_name: &str, input: &[u8]) -> Option<Vec<u8>> {
    let env = Env::here()?;
    let cls = class(&env)?;
    // real UTF-8 through jstring (an emoji in a key name is fine)
    let alias = env.jstring(&format!("dil.secret.{key_name}"))?;
    let bytes = env.bytes(input)?;
    let result = env.s_obj(&cls, method, c"(Ljava/lang/String;[B)[B", &[Val::L(&alias), Val::L(&bytes)]);
    if take_thrown().is_some() {
        return None;
    }
    let result = result?;
    Some(env.read_bytes(&result, usize::MAX))
}

pub fn available() -> bool {
    Env::here().is_some_and(|env| class(&env).is_some())
}

pub fn seal(key_name: &str, plain: &[u8]) -> Option<Vec<u8>> {
    call(c"seal", key_name, plain)
}

pub fn open(key_name: &str, sealed: &[u8]) -> Option<Vec<u8>> {
    call(c"open", key_name, sealed)
}
