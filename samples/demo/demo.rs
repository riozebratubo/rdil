//! What demo.h promises main.rs (DIL's demo.cpp, namespace `demo`).

pub fn install_image_providers() {
    rdil_ui::pictures::add_image_provider("swatch", crate::cxx::swatch_provider);
}
