# dil2rdil report: ../dil/samples/notifywork

Converted to `build/dil2rdil/notifywork`.

| | count |
|---|---|
| native bodies translated whole | 14 of 14 |
| C++ items translated whole | 12 |
| C++ items translated in part | 11 |
| C++ items left out | 3 |
| statements left as `rdil::todo_cxx!` | 23 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `NotifyWork.init`: translated
- `NotifyWork.refresh`: translated
- `NotifyWork.askPermission`: translated
- `NotifyWork.notifyNow`: translated
- `NotifyWork.notifyIn`: translated
- `NotifyWork.progressDemo`: translated
- `NotifyWork.openExactSettings`: translated
- `NotifyWork.cancelAll`: translated
- `NotifyWork.schedulePing`: translated
- `NotifyWork.cancelPing`: translated
- `NotifyWork.runPingHere`: translated
- `NotifyWork.startDownload`: translated
- `NotifyWork.cancelDownload`: translated
- `NotifyWork.clearLog`: translated

## C++ translated in part

- `app::log`
  - notifywork_app.h:50: a call to `strftime` (4 arguments)
  - notifywork_app.h:51: if with a declaration
- `app::tail`
  - notifywork_app.h:62: if with a declaration
  - notifywork_app.h:74: std::string::find
  - notifywork_app.h:75: the variable `app::tail::nl`
  - notifywork_app.h:77: the variable `app::tail::nl`
  - notifywork_app.h:79: the variable `app::tail::nl`
- `app::now_ms`
  - notifywork_app.h:89: std::chrono::duration_cast with 1 arguments
- `app::init for NotifyWork`
  - notifywork_app.h:132: a braced list
  - notifywork_app.h:133: a braced list
  - notifywork_app.h:136: i32 where &mut /* C */ () is wanted
- `app::ask_permission for NotifyWork`
  - notifywork_app.h:144: more arguments than rdil's function takes (1 for 0)
- `app::progress_demo`
  - notifywork_app.h:176: i32 where &mut /* C */ () is wanted
- `app::run_ping_here`
  - notifywork_app.h:221: an expression libclang does not show
  - notifywork_app.h:222: the variable `app::run_ping_here::r`
- `app::clear_log`
  - notifywork_app.h:258: if with a declaration
- `ping`
  - tasks.cpp:15: fewer arguments than rdil's function takes
  - tasks.cpp:17: the variable `::ping::r`
  - tasks.cpp:19: the variable `::ping::r`
  - tasks.cpp:24: the variable `::ping::r`
- `download_done`
  - tasks.cpp:36: a string's bytes changed in place
- `dil_main`
  - main.cpp:18: a lambda where no callback is wanted
  - main.cpp:21: a lambda where no callback is wanted

## C++ left out (commented in the Rust)

- `dil_task_registered_57`: its value: `::ping` used as a value
- `dil_task_registered_58`: its value: `::download_done` used as a value
- `dil_task_registered_59`: its value: `::push_task` used as a value

## C++ translated whole

- `app::State`
- `app::log_path`
- `app::state_name`
- `app::refresh for NotifyWork`
- `app::notify_now`
- `app::notify_in`
- `app::schedule_ping`
- `app::cancel_ping`
- `app::start_download`
- `app::cancel_download`
- `app::state`
- `push_task`

## CMakeLists.txt: not carried over

- PUSH_CONFIG ../dil/samples/notifywork/google-services.json

## Notes

- notifywork.preview.cpp: the preview's stand-ins (rdil's preview builds the app's own code); not converted

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
