//! Android: JNI, the NDK's calls, NativeActivity's glue in Rust, and EGL (R10, DECISIONS
//! D70). What rdil-host-android is written on, which has no `unsafe` of its own.

/// AAudio streams (R14i, rdil-audio's Android backend).
pub mod aaudio;
pub mod egl;
pub mod glue;
/// MediaCodec's pictures to GL: an AImageReader and its buffers as EGL images (D92).
pub mod imagereader;
pub mod jni;
#[doc(hidden)]
pub mod jni_raw;
pub mod ndk;
/// OpenSL ES streams, for phones with no AAudio (rdil-audio's `opensl`).
pub mod opensl;
