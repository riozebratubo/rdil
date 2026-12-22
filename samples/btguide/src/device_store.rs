//! The remembered strap, in the settings file (DIL's src/device_store.cpp): the same file
//! `persist property` writes, so it survives the app being killed and is identical on the
//! phone and on the desktop. Three keys of Pulse's own; a key rdilc does not generate is
//! left alone by everything else that shares the file.

use super::pulse_link::{DeviceStore, SavedDevice};
use rdil_ui::Cx;

const ADDRESS: &str = "pulse.device.address";
const NAME: &str = "pulse.device.name";
const BOUND: &str = "pulse.device.bound";

#[derive(Default)]
pub struct SettingsStore;

impl DeviceStore for SettingsStore {
    fn load(&mut self, cx: &mut Cx) -> SavedDevice {
        SavedDevice {
            address: rdil_ui::settings::get_string(cx, ADDRESS, ""),
            name: rdil_ui::settings::get_string(cx, NAME, ""),
            bound: rdil_ui::settings::get_bool(cx, BOUND, false),
        }
    }

    fn save(&mut self, cx: &mut Cx, d: &SavedDevice) {
        // Written through at once (temp file + rename), so a kill right after a connect
        // still remembers the strap.
        rdil_ui::settings::set_string(cx, ADDRESS, &d.address);
        rdil_ui::settings::set_string(cx, NAME, &d.name);
        rdil_ui::settings::set_bool(cx, BOUND, d.bound);
    }
}

pub fn settings_store() -> Box<dyn DeviceStore> {
    Box::new(SettingsStore)
}
