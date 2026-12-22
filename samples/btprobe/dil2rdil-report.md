# dil2rdil report: ../dil/samples/btprobe

Converted to `build\dil2rdil\btprobe`.

| | count |
|---|---|
| native bodies translated whole | 17 of 17 |
| C++ items translated whole | 12 |
| C++ items translated in part | 25 |
| C++ items left out | 2 |
| statements left as `rdil::todo_cxx!` | 72 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `BtProbe.init`: translated
- `BtProbe.requestAccess`: translated
- `BtProbe.powerOn`: translated
- `BtProbe.startScan`: translated
- `BtProbe.stopScan`: translated
- `BtProbe.connectBle`: translated
- `BtProbe.disconnectBle`: translated
- `BtProbe.selectChr`: translated
- `BtProbe.readChr`: translated
- `BtProbe.writeChr`: translated
- `BtProbe.subscribeChr`: translated
- `BtProbe.readRssi`: translated
- `BtProbe.listPaired`: translated
- `BtProbe.discover`: translated
- `BtProbe.connectClassic`: translated
- `BtProbe.closeClassic`: translated
- `BtProbe.sendClassic`: translated

## C++ translated in part

- `app::clock_text`
  - btprobe_app.h:71: a declaration that is not a variable
  - btprobe_app.h:72: std::chrono::duration_cast with 1 arguments
  - btprobe_app.h:74: the variable `app::clock_text::ms`
- `app::log for BtProbe`
  - btprobe_app.h:82: the variable `app::state`
  - btprobe_app.h:83: the variable `app::state`
  - btprobe_app.h:88: the variable `app::state`
- `app::show_bytes`
  - btprobe_app.h:103: i8 where &str is wanted
  - btprobe_app.h:105: std::string::pop_back
- `app::parse_payload`
  - btprobe_app.h:113: std::string::compare
  - btprobe_app.h:133: i8 where &str is wanted
- `app::props_text`
  - btprobe_app.h:143: a lambda where no callback is wanted
  - btprobe_app.h:147: operator() with 3 operands
  - btprobe_app.h:148: operator() with 3 operands
  - btprobe_app.h:149: operator() with 3 operands
  - btprobe_app.h:150: operator() with 3 operands
  - btprobe_app.h:151: operator() with 3 operands
- `app::short_uuid`
  - btprobe_app.h:159: std::string::compare
- `app::init for BtProbe`
  - btprobe_app.h:181: a lambda where no callback is wanted
  - btprobe_app.h:187: std::string::rfind
- `app::request_access for BtProbe`
  - btprobe_app.h:195: &str where &str is wanted
  - btprobe_app.h:196: a lambda where no callback is wanted
- `app::stop_scan for BtProbe`
  - btprobe_app.h:215: the variable `app::state`
  - btprobe_app.h:217: the variable `app::state`
- `app::start_scan for BtProbe`
  - btprobe_app.h:225: the variable `app::state`
  - btprobe_app.h:232: the variable `app::state`
  - btprobe_app.h:263: &str where &str is wanted
- `app::show_selected for BtProbe`
  - btprobe_app.h:273: the variable `app::state`
  - btprobe_app.h:274: the variable `app::show_selected::any`
  - btprobe_app.h:275: the variable `app::show_selected::c`
  - btprobe_app.h:276: the variable `app::show_selected::c`
  - btprobe_app.h:277: the variable `app::show_selected::c`
  - btprobe_app.h:278: the variable `app::show_selected::c`
- `app::disconnect_ble for BtProbe`
  - btprobe_app.h:284: the variable `app::state`
  - btprobe_app.h:289: the variable `app::state`
  - btprobe_app.h:290: the variable `app::state`
  - btprobe_app.h:291: the variable `app::state`
- `app::connect_ble for BtProbe`
  - btprobe_app.h:302: the variable `app::state`
  - btprobe_app.h:306: the variable `app::state`
  - btprobe_app.h:312: a lambda where no callback is wanted
  - btprobe_app.h:333: a lambda where no callback is wanted
  - btprobe_app.h:338: a lambda where no callback is wanted
  - btprobe_app.h:342: the variable `app::state`
  - btprobe_app.h:343: the variable `app::connect_ble::address`
  - btprobe_app.h:347: the variable `app::connect_ble::address`
- `app::select_chr for BtProbe`
  - btprobe_app.h:353: the variable `app::state`
- `app::read_chr for BtProbe`
  - btprobe_app.h:391: if with a declaration
- `app::write_chr for BtProbe`
  - btprobe_app.h:398: if with a declaration
- `app::subscribe_chr for BtProbe`
  - btprobe_app.h:409: if with a declaration
- `app::read_rssi for BtProbe`
  - btprobe_app.h:417: the variable `app::state`
- `app::put_classic for BtProbe`
  - btprobe_app.h:440: the variable `app::state`
  - btprobe_app.h:442: the variable `app::state`
  - btprobe_app.h:448: the variable `app::state`
- `app::list_paired for BtProbe`
  - btprobe_app.h:454: the variable `app::state`
  - btprobe_app.h:459: the variable `app::state`
- `app::discover for BtProbe`
  - btprobe_app.h:466: the variable `app::state`
  - btprobe_app.h:469: the variable `app::state`
  - btprobe_app.h:476: &str where &str is wanted
- `app::close_classic for BtProbe`
  - btprobe_app.h:482: the variable `app::state`
  - btprobe_app.h:487: the variable `app::state`
- `app::connect_classic for BtProbe`
  - btprobe_app.h:494: the variable `app::state`
  - btprobe_app.h:496: the variable `app::state`
  - btprobe_app.h:500: the variable `app::state`
  - btprobe_app.h:506: a lambda where no callback is wanted
  - btprobe_app.h:510: a lambda where no callback is wanted
  - btprobe_app.h:517: a lambda where no callback is wanted
  - btprobe_app.h:521: the variable `app::state`
  - btprobe_app.h:523: the variable `app::connect_classic::address`
  - btprobe_app.h:524: the variable `app::connect_classic::address`
- `app::send_classic for BtProbe`
  - btprobe_app.h:530: the variable `app::state`
  - btprobe_app.h:535: the variable `app::state`
- `app::rows_put`
  - btprobe_rows.cpp:39: dil::VecModel::row
  - btprobe_rows.cpp:40: the variable `app::rows_put::was`

## C++ left out (commented in the Rust)

- `app::report`: its signature has a type dil2rdil has no Rust for
- `app::selected`: its signature has a type dil2rdil has no Rust for

## C++ translated whole

- `app::ChrRef`
- `app::Which`
- `app::show_access for BtProbe`
- `app::power_on for BtProbe`
- `app::kind_text`
- `app::::list`
- `app::rows`
- `app::rows_clear`
- `bind at btprobe.dil:46`
- `bind at btprobe.dil:51`
- `bind at btprobe.dil:63`
- `dil_main`

## Notes

- btprobe.preview.cpp: the preview's stand-ins (rdil's preview builds the app's own code); not converted

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
