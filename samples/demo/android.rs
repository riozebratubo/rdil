// The app as Android loads it: the same main.rs, whose main() runs on the activity's
// frame thread (dil_host_app.rs exports ANativeActivity_onCreate, which calls it).
include!("main.rs");
