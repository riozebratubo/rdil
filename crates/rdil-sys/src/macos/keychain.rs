//! The Keychain for rdil-secret (DIL's dil_platform_macos.mm, "dil::secret on the
//! Keychain"): a generic password in the login keychain under {service: the app's id,
//! account: "<key_name>:<random id>"}; the blob handed back is "kc1:<id>", useless without
//! the keychain -- the shape of the Linux Secret Service store.

use super::cf::{CFDictionaryGetValue, CFDictionaryRef, dict, kCFBooleanTrue, CFArrayGetCount, CFArrayGetValueAtIndex, CFDataGetBytePtr, CFDataGetLength, CFRelease, CFTypeRef, Cf, cf_string, string_of};
use core::ffi::c_void;


type OSStatus = i32;
const ERR_SEC_SUCCESS: OSStatus = 0;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataCreate(alloc: *const c_void, bytes: *const u8, n: isize) -> CFTypeRef;
    fn CFGetTypeID(cf: CFTypeRef) -> usize;
    fn CFStringGetTypeID() -> usize;
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecClass: CFTypeRef;
    static kSecClassGenericPassword: CFTypeRef;
    static kSecAttrService: CFTypeRef;
    static kSecAttrAccount: CFTypeRef;
    static kSecValueData: CFTypeRef;
    static kSecAttrAccessible: CFTypeRef;
    static kSecAttrAccessibleAfterFirstUnlock: CFTypeRef;
    static kSecReturnAttributes: CFTypeRef;
    static kSecReturnData: CFTypeRef;
    static kSecMatchLimit: CFTypeRef;
    static kSecMatchLimitAll: CFTypeRef;
    static kSecMatchLimitOne: CFTypeRef;
    fn SecItemAdd(attrs: CFDictionaryRef, result: *mut CFTypeRef) -> OSStatus;
    fn SecItemCopyMatching(query: CFDictionaryRef, result: *mut CFTypeRef) -> OSStatus;
    fn SecItemDelete(query: CFDictionaryRef) -> OSStatus;
    fn SecRandomCopyBytes(rnd: *const c_void, count: usize, bytes: *mut u8) -> i32;
}

fn account(key_name: &str, id: &str) -> Cf {
    cf_string(&format!("{key_name}:{id}"))
}

fn random_id() -> Option<String> {
    let mut raw = [0u8; 16];
    // SAFETY: 16 writable bytes; the default generator is a null reference
    if unsafe { SecRandomCopyBytes(core::ptr::null(), raw.len(), raw.as_mut_ptr()) } != 0 {
        return None;
    }
    Some(raw.iter().map(|b| format!("{b:02x}")).collect())
}

/// Seals under `service` (the app's id): the blob "kc1:<id>", and the key_name's earlier
/// items removed after the new one is in.
pub fn seal(service: &str, key_name: &str, plain: &[u8]) -> Option<String> {
    let id = random_id()?;
    let svc = cf_string(service);
    let acct = account(key_name, &id);
    // SAFETY: a byte slice alive for the call, copied by CFDataCreate
    let data = Cf(unsafe { CFDataCreate(core::ptr::null(), plain.as_ptr(), plain.len() as isize) });
    // SAFETY: the Security constants are statics the framework defines
    let add = unsafe { dict(&[(kSecClass, kSecClassGenericPassword), (kSecAttrService, svc.0), (kSecAttrAccount, acct.0), (kSecValueData, data.0), (kSecAttrAccessible, kSecAttrAccessibleAfterFirstUnlock)]) };
    // SAFETY: a valid attribute dictionary; no result asked for
    if unsafe { SecItemAdd(add.0, core::ptr::null_mut()) } != ERR_SEC_SUCCESS {
        return None;
    }
    // A seal replaces what this key_name held: the earlier items ("<key_name>:<32 hex>") go,
    // after the add, so a failure here never loses the secret.
    // SAFETY: as above
    let list = unsafe { dict(&[(kSecClass, kSecClassGenericPassword), (kSecAttrService, svc.0), (kSecReturnAttributes, kCFBooleanTrue), (kSecMatchLimit, kSecMatchLimitAll)]) };
    let mut found: CFTypeRef = core::ptr::null();
    // SAFETY: a valid query; `found` receives an owned array or nothing
    if unsafe { SecItemCopyMatching(list.0, &mut found) } == ERR_SEC_SUCCESS && !found.is_null() {
        let items = Cf(found);
        let prefix = format!("{key_name}:");
        // SAFETY: SecItemCopyMatching with kSecMatchLimitAll and attributes answers a CFArray
        // of CFDictionaries
        let n = unsafe { CFArrayGetCount(items.0) };
        for i in 0..n {
            // SAFETY: an index in range; the array keeps the item alive
            let item = unsafe { CFArrayGetValueAtIndex(items.0, i) };
            // SAFETY: the item is a dictionary; a missing key answers null
            let a = unsafe { CFDictionaryGetValue(item, kSecAttrAccount) };
            // SAFETY: a CF object of some type, asked its type
            if a.is_null() || unsafe { CFGetTypeID(a) != CFStringGetTypeID() } {
                continue;
            }
            let acct_s = string_of(a);
            let Some(rest) = acct_s.strip_prefix(&prefix) else { continue };
            if rest.len() != id.len() || rest == id || !rest.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) {
                continue;
            }
            // SAFETY: as above
            let del = unsafe { dict(&[(kSecClass, kSecClassGenericPassword), (kSecAttrService, svc.0), (kSecAttrAccount, a)]) };
            // SAFETY: a valid query
            unsafe { SecItemDelete(del.0) };
        }
    }
    Some(format!("kc1:{id}"))
}

/// The secret a "kc1:<id>" blob names.
pub fn open(service: &str, key_name: &str, sealed: &str) -> Option<Vec<u8>> {
    let id = sealed.strip_prefix("kc1:")?;
    let svc = cf_string(service);
    let acct = account(key_name, id);
    // SAFETY: the Security constants are statics the framework defines
    let q = unsafe { dict(&[(kSecClass, kSecClassGenericPassword), (kSecAttrService, svc.0), (kSecAttrAccount, acct.0), (kSecReturnData, kCFBooleanTrue), (kSecMatchLimit, kSecMatchLimitOne)]) };
    let mut out: CFTypeRef = core::ptr::null();
    // SAFETY: a valid query; `out` receives an owned CFData or nothing
    if unsafe { SecItemCopyMatching(q.0, &mut out) } != ERR_SEC_SUCCESS || out.is_null() {
        return None;
    }
    // SAFETY: kSecReturnData with a limit of one answers a CFData, released here
    unsafe {
        let n = CFDataGetLength(out);
        let p = CFDataGetBytePtr(out);
        let v = if p.is_null() || n <= 0 { Vec::new() } else { core::slice::from_raw_parts(p, n as usize).to_vec() };
        CFRelease(out);
        Some(v)
    }
}
