# dil2rdil report: ../dil/samples/fetch

Converted to `build/dil2rdil/fetch`.

| | count |
|---|---|
| native bodies translated whole | 17 of 18 |
| C++ items translated whole | 31 |
| C++ items translated in part | 9 |
| C++ items left out | 0 |
| statements left as `rdil::todo_cxx!` | 28 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `Fetch.watchNetwork`: translated
- `Fetch.sendGet`: translated
- `Fetch.sendPost`: 1 statement(s) to write
  - fetch.dil:193: a value of the C++ type `impl Into<Vec<u8>>`
- `Fetch.startDownload`: translated
- `Fetch.cancelDownload`: translated
- `Fetch.startUpload`: translated
- `Fetch.setCookie`: translated
- `Fetch.showCookies`: translated
- `Fetch.forgetCookies`: translated
- `Fetch.retryDemo`: translated
- `Fetch.learnPin`: translated
- `Fetch.fetchJson`: translated
- `Fetch.postJson`: translated
- `Fetch.fetchPinned`: translated
- `Fetch.cacheTwice`: translated
- `Fetch.clearCache`: translated
- `Fetch.streamRows`: translated
- `Fetch.proxyGet`: translated

## C++ translated in part

- `app::start_download for Fetch`
  - fetch_app.h:144: a lambda where no callback is wanted
- `app::make_upload_file`
  - fetch_app.h:178: a call to `fopen` (2 arguments)
  - fetch_app.h:179: the variable `app::make_upload_file::f`
  - fetch_app.h:182: fprintf to a FILE
  - fetch_app.h:183: a call to `fclose` (1 arguments)
- `app::start_upload for Fetch`
  - fetch_app.h:214: a lambda where no callback is wanted
- `app::now_us`
  - fetch_app.h:374: a declaration that is not a variable
  - fetch_app.h:375: std::chrono::duration_cast with 1 arguments
- `app::fetch_json for Fetch`
  - fetch_app.h:413: rdil_json::Error made empty (no Default in rdil)
  - fetch_app.h:414: more arguments than rdil's function takes (1 for 0)
  - fetch_app.h:417: the variable `app::fetch_json::(lambda at ..\dil\samples\fetch\fetch_app.h:402:32)::operator()::err`
  - fetch_app.h:425: the variable `app::fetch_json::(lambda at ..\dil\samples\fetch\fetch_app.h:402:32)::operator()::doc`
  - fetch_app.h:426: the variable `app::fetch_json::(lambda at ..\dil\samples\fetch\fetch_app.h:402:32)::operator()::show`
  - fetch_app.h:427: the variable `app::fetch_json::(lambda at ..\dil\samples\fetch\fetch_app.h:402:32)::operator()::show`
  - fetch_app.h:428: the variable `app::fetch_json::(lambda at ..\dil\samples\fetch\fetch_app.h:402:32)::operator()::show`
  - fetch_app.h:429: the variable `app::fetch_json::(lambda at ..\dil\samples\fetch\fetch_app.h:402:32)::operator()::show`
- `app::post_json for Fetch`
  - fetch_app.h:441: rdil_json::Value::new
  - fetch_app.h:442: rdil_json::Value::new
  - fetch_app.h:443: rdil_json::Value::new
  - fetch_app.h:444: rdil_json::Value::new
  - fetch_app.h:445: rdil_json::Value::new
  - fetch_app.h:446: rdil_json::Value::push_back (rdil has no such method)
  - fetch_app.h:450: a value of the C++ type `impl Into<Vec<u8>>`
- `app::cache_twice for Fetch`
  - fetch_app.h:507: a lambda holding the screen itself (keep `&self` in a variable first)
- `app::stream_rows for Fetch`
  - fetch_app.h:537: dil::json::stream_elements (no rdil twin found)
  - fetch_app.h:549: the variable `app::stream_rows::rows`
- `app::fill_slides`
  - fetch_json.cpp:40: a range-for over rdil_json::Value (no iter() in rdil)

## C++ translated whole

- `app::State`
- `app::file_in_dir`
- `app::watch_network for Fetch`
- `app::post_body`
- `app::begin for Fetch`
- `app::arrived for Fetch`
- `app::cancel_download for Fetch`
- `app::use_cookies`
- `app::session_begin for Fetch`
- `app::session_done for Fetch`
- `app::set_cookie for Fetch`
- `app::show_cookies for Fetch`
- `app::forget_cookies for Fetch`
- `app::retry_demo for Fetch`
- `app::learn_pin for Fetch`
- `app::fetch_pinned for Fetch`
- `app::json_begin for Fetch`
- `app::ms_since`
- `app::use_cache`
- `app::more_begin for Fetch`
- `app::clear_cache for Fetch`
- `app::proxy_get for Fetch`
- `app::state`
- `app::::deck`
- `app::slides`
- `app::clear_slides`
- `bind at fetch.dil:132`
- `bind at fetch.dil:172`
- `bind at fetch.dil:173`
- `bind at fetch.dil:174`
- `dil_main`

## Notes

- fetch.preview.cpp: the preview's stand-ins (rdil's preview builds the app's own code); not converted

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
- README.md
