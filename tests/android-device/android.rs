// The test APK (DIL's dil_android_test_apk()): rdil-test's runner instead of an app's
// screen. tests/rdil-test-device.ps1 -Apk installs it and reads what it says.
include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

mod device_test;
mod net_device;
mod sqlsys_device;
mod pdf_device;
mod crypto_device;
mod secret_device;
mod work_device;
mod audio_device;
mod bt_device;
mod media_device;

// suites that need nothing of a desktop, run on the phone as they are
#[allow(dead_code)]
#[path = "../proof/g1_screen.rs"]
mod g1_screen;
#[allow(dead_code)]
#[path = "../proof/pictures.rs"]
mod pictures;

fn main() -> std::process::ExitCode {
    rdil::host::testing::run(rdil_test::runner::run)
}
