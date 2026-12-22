# dil2rdil report: ../dil/samples/api

Converted to `build\dil2rdil\api`.

| | count |
|---|---|
| native bodies translated whole | 1 of 1 |
| C++ items translated whole | 9 |
| C++ items translated in part | 0 |
| C++ items left out | 0 |
| statements left as `rdil::todo_cxx!` | 0 |

`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release
build: each one is a place to write the Rust by hand. The C++ it stands for is in a
comment above it.

## Native bodies

- `Api.posts_clear`: translated

## C++ translated whole

- `app::User`
- `app::Post`
- `app::users`
- `app::posts`
- `app::user_rows`
- `app::post_rows`
- `bind at api.dil:39`
- `bind at api.dil:40`
- `dil_main`

## Copied as they are

- WindowsManifest.json
- AndroidManifest.xml
- LinuxManifest.json
- MacManifest.json
- IosManifest.json
- README.md
- api.req
