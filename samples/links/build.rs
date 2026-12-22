// The app's .dil files compiled into OUT_DIR (with every control they reach), and its
// identity on each platform from its manifests (DIL's dil_app(); dil2rdil wrote this from
// CMakeLists.txt).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(
        &["links_sample.dil"],
        &rdilc::build::Options {
            routes: vec!["links.nav".to_string()],
            links: vec!["dillinks:".to_string(), "https://example.com/links".to_string()],
            share_in: vec!["text/plain".to_string(), "image/*".to_string(), "*/*".to_string()],
            modules: vec!["inbound".to_string()],
            ..Default::default()
        },
    );
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
