// The app's .dil files compiled into OUT_DIR (with every control they reach), and its
// identity on each platform from its manifests (DIL's dil_app(); dil2rdil wrote this from
// CMakeLists.txt). The variant decides the style, as DIL's CMakeLists.txt does: one per
// style, and "brand", the mini-style of part 4 (simple underneath, four parts of its own).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let mut files = vec!["ui/main.dil", "ui/brand.dil", "ui/tag_chip.dil", "ui/buttons.dil", "ui/theme_page.dil", "ui/controls_page.dil"];
    let style = match rdilc::build::variant().as_deref() {
        Some("brand") => {
            files.extend(["ui/brand/state_layer.dil", "ui/brand/button_background.dil", "ui/brand/switch_indicator.dil", "ui/brand/check_indicator.dil"]);
            "simple".to_string()
        }
        Some(v) => v.to_string(),
        None => "material".to_string(),
    };
    println!("cargo:warning=customstyleguide: style {style}");
    rdilc::build::app(&files, &rdilc::build::Options { style, accessibility: true, ..Default::default() });
    rdilc::build::windows_app();
    rdilc::build::android_app();
    rdilc::build::linux_app();
    rdilc::build::macos_app();
}
