// The smallest libmain.so NativeActivity would load: the one entry point, doing
// nothing but touching std (a Vec and a thread-safe write to the log fd) so the
// measurement includes what any real host pulls in.
use std::ffi::c_void;
use std::io::Write;

#[unsafe(no_mangle)]
pub extern "C" fn ANativeActivity_onCreate(_activity: *mut c_void, _state: *mut c_void, size: usize) {
    let v: Vec<u8> = vec![b'x'; size % 8 + 1];
    let _ = std::io::stderr().write_all(&v);
}
