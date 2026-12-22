# dil2rdil report: ../dil/samples/btguide

Converted to `build/dil2rdil/btguide`.

| | count |
|---|---|
| native bodies translated whole | 17 of 17 |
| C++ items translated whole | 30 |
| C++ items translated in part | 23 |
| C++ items left out | 30 |
| statements left as `rdil::todo_cxx!` | 47 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `Ble.start`: translated
- `Ble.requestAccess`: translated
- `Ble.powerOn`: translated
- `Ble.appActivated`: translated
- `Ble.scan`: translated
- `Ble.stopScan`: translated
- `Ble.connect`: translated
- `Ble.disconnect`: translated
- `Ble.reconnect`: translated
- `Ble.forget`: translated
- `Ble.setBound`: translated
- `Ble.resetEnergy`: translated
- `Ble.readBattery`: translated
- `Ble.listPaired`: translated
- `Ble.serialConnect`: translated
- `Ble.serialSend`: translated
- `Ble.serialClose`: translated

## C++ translated in part

- `pulse::parse_heart_rate`
  - hr_protocol.cpp:43: a for without all of init; condition; step
- `pulse::encode_heart_rate`
  - hr_protocol.cpp:68: i8 where &str is wanted
  - hr_protocol.cpp:69: i8 where &str is wanted
  - hr_protocol.cpp:73: i8 where &str is wanted
  - hr_protocol.cpp:74: i8 where &str is wanted
- `pulse::::contains`
  - pulse_link.cpp:29: std::string::find
- `pulse::::SettingsStore::load`
  - device_store.cpp:24: an rdil call that wants the context, where there is none
  - device_store.cpp:25: an rdil call that wants the context, where there is none
  - device_store.cpp:26: an rdil call that wants the context, where there is none
- `pulse::::SettingsStore::save`
  - device_store.cpp:34: an rdil call that wants the context, where there is none
  - device_store.cpp:35: an rdil call that wants the context, where there is none
  - device_store.cpp:36: an rdil call that wants the context, where there is none
- `pulse::bridge::::publish`
  - pulse_bridge.cpp:44: a call to `pulse::bridge::::link`
  - pulse_bridge.cpp:46: a cast to crate::pulse::Phase
  - pulse_bridge.cpp:47: the variable `pulse::bridge::::publish::l`
  - pulse_bridge.cpp:48: the variable `pulse::bridge::::publish::l`
  - pulse_bridge.cpp:49: the variable `pulse::bridge::::publish::l`
  - pulse_bridge.cpp:50: the variable `pulse::bridge::::publish::l`
  - pulse_bridge.cpp:51: the variable `pulse::bridge::::publish::l`
  - pulse_bridge.cpp:52: the variable `pulse::bridge::::publish::l`
  - pulse_bridge.cpp:53: the variable `pulse::bridge::::publish::l`
  - pulse_bridge.cpp:54: the variable `pulse::bridge::::publish::l`
  - pulse_bridge.cpp:57: the variable `pulse::bridge::::publish::l`
  - pulse_bridge.cpp:68: the variable `pulse::bridge::::publish::l`
- `pulse::bridge::::serial_log`
  - pulse_bridge.cpp:87: std::string::erase
- `pulse::bridge::start`
  - pulse_bridge.cpp:112: an rdil call that wants the context, where there is none
  - pulse_bridge.cpp:113: a call to `pulse::bridge::::link`
  - pulse_bridge.cpp:111: Box<dyn FnMut(rdil_bt::Power)> where Option<Box<dyn FnMut(&mut rdil_ui::Cx, rdil_bt::Power)>> is wanted
  - pulse_bridge.cpp:115: a call to `pulse::bridge::::link`
- `pulse::bridge::request_access`
  - pulse_bridge.cpp:121: an rdil call that wants the context, where there is none
  - pulse_bridge.cpp:123: a call to `pulse::bridge::::link`
  - pulse_bridge.cpp:120: a value of the C++ type `AccessDone`
- `pulse::bridge::app_activated`
  - pulse_bridge.cpp:137: a call to `pulse::bridge::::link`
  - pulse_bridge.cpp:139: a call to `pulse::bridge::::link`
- `pulse::bridge::scan`
  - pulse_bridge.cpp:144: a call to `pulse::bridge::::link`
- `pulse::bridge::stop_scan`
  - pulse_bridge.cpp:145: a call to `pulse::bridge::::link`
- `pulse::bridge::connect`
  - pulse_bridge.cpp:146: a call to `pulse::bridge::::link`
- `pulse::bridge::disconnect`
  - pulse_bridge.cpp:147: a call to `pulse::bridge::::link`
- `pulse::bridge::reconnect`
  - pulse_bridge.cpp:150: a call to `pulse::bridge::::link`
- `pulse::bridge::forget`
  - pulse_bridge.cpp:153: a call to `pulse::bridge::::link`
- `pulse::bridge::set_bound`
  - pulse_bridge.cpp:154: a call to `pulse::bridge::::link`
- `pulse::bridge::reset_energy`
  - pulse_bridge.cpp:155: a call to `pulse::bridge::::link`
- `pulse::bridge::read_battery`
  - pulse_bridge.cpp:156: a call to `pulse::bridge::::link`
- `pulse::bridge::list_paired`
  - pulse_bridge.cpp:163: a call to `pulse::SerialLink::paired_devices`
- `pulse::bridge::serial_connect`
  - pulse_bridge.cpp:173: a call to `pulse::bridge::::serial`
- `pulse::bridge::serial_send`
  - pulse_bridge.cpp:177: a call to `pulse::bridge::::serial`
- `pulse::bridge::serial_close`
  - pulse_bridge.cpp:183: a call to `pulse::bridge::::serial`

## C++ left out (commented in the Rust)

- `pulse::PulseLink::backoff_ms`: a method defined outside its class
- `pulse::PulseLink::start`: a method defined outside its class
- `pulse::PulseLink::stop`: a method defined outside its class
- `pulse::PulseLink::power_changed`: a method defined outside its class
- `pulse::PulseLink::scan`: a method defined outside its class
- `pulse::PulseLink::stop_scan`: a method defined outside its class
- `pulse::PulseLink::scan_for_saved`: a method defined outside its class
- `pulse::PulseLink::connect`: a method defined outside its class
- `pulse::PulseLink::name_of`: a method defined outside its class
- `pulse::PulseLink::open`: a method defined outside its class
- `pulse::PulseLink::on_ready`: a method defined outside its class
- `pulse::PulseLink::on_closed`: a method defined outside its class
- `pulse::PulseLink::schedule_retry`: a method defined outside its class
- `pulse::PulseLink::retry`: a method defined outside its class
- `pulse::PulseLink::retry_now`: a method defined outside its class
- `pulse::PulseLink::disconnect`: a method defined outside its class
- `pulse::PulseLink::forget`: a method defined outside its class
- `pulse::PulseLink::set_bound`: a method defined outside its class
- `pulse::PulseLink::reset_energy`: a method defined outside its class
- `pulse::PulseLink::read_battery`: a method defined outside its class
- `pulse::PulseLink::close_gatt`: a method defined outside its class
- `pulse::PulseLink::remember`: a method defined outside its class
- `pulse::PulseLink::set_phase`: a method defined outside its class
- `pulse::PulseLink::changed`: a method defined outside its class
- `pulse::settings_store`: its signature has a type dil2rdil has no Rust for
- `pulse::SerialLink::connect`: a method defined outside its class
- `pulse::SerialLink::send_line`: a method defined outside its class
- `pulse::SerialLink::close`: a method defined outside its class
- `pulse::bridge::::link`: its signature has a type dil2rdil has no Rust for
- `pulse::bridge::::serial`: its signature has a type dil2rdil has no Rust for

## C++ translated whole

- `pulse::kHeartRateService`
- `pulse::kMeasurement`
- `pulse::kBodyLocation`
- `pulse::kControlPoint`
- `pulse::kBatteryService`
- `pulse::kBatteryLevel`
- `pulse::kDeviceInfoService`
- `pulse::kManufacturerName`
- `pulse::kGapService`
- `pulse::kGapDeviceName`
- `pulse::HeartRate`
- `pulse::::u8`
- `pulse::::u16`
- `pulse::body_location_name`
- `pulse::Phase`
- `pulse::SavedDevice`
- `pulse::SavedDevice::empty`
- `pulse::DeviceStore`
- `pulse::Found`
- `pulse::PulseEvents`
- `pulse::::same_address`
- `pulse::phase_name`
- `pulse::::kAddress`
- `pulse::::kName`
- `pulse::::kBound`
- `pulse::::SettingsStore`
- `pulse::SerialEvents`
- `pulse::bridge::::show_access`
- `pulse::bridge::power_on`
- `dil_main`

## Notes

- pulse.preview.cpp: the preview's stand-ins (rdil's preview builds the app's own code); not converted

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
