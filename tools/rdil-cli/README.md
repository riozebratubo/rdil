# `rdil`, the command-line tool

Starts an app, lists the rdil versions on the machine, and installs them. DIL's `dil`, for rdil.

```
rdil --create myapp                                   an app for every platform, built with the local rdil
rdil --create myapp --add-db                          ...with a SQLite database
rdil --create myapp --from-skeleton                   a copy of samples/appskeleton, renamed
rdil --create myapp --from-skeleton ../myskeleton     a copy of another app, renamed
rdil --list                                           the versions installed
rdil --install 1.0.0.7                                a version, from GitHub
rdil --install-local 1.0.0.8                          this checkout's files, as they are, as 1.0.0.8
rdil --set-rdil-root                                  keep RDIL_ROOT set to this checkout
```

## Getting it

Each machine builds its own copy, which git ignores. Run this again after an update:

| | | |
| --- | --- | --- |
| Windows | `.\update-rdil-cli.ps1` (or `update-rdil-cli.bat`) | `rdil.exe` |
| Linux | `./update-rdil-cli.sh` | `rdil-linux-x86_64`, `rdil-linux-aarch64` |
| macOS | `./update-rdil-cli.sh` | `rdil-macos` |

It is put at the root of the checkout. `-Clean` / `--clean` builds from scratch.

To run it as `rdil` from anywhere, put the checkout's root on `PATH` on Windows; on Linux and macOS link to
it from a folder that is: `ln -s "$PWD/rdil-macos" ~/.local/bin/rdil`. Don't move or copy the program out of
the checkout, because where it is tells it which rdil it belongs to.

**Which checkout it works with:** `--rdil-root <folder>`, else `RDIL_ROOT`, else the one the program is
in, else the nearest found from the current folder up to the root of the drive (an `rdil-root.txt`, a
checkout, or a folder named `rdil` that is one).

## `--create <folder>`

Writes a complete app into a new (or empty) folder: the screen, `main.rs` and `android.rs`, `Cargo.toml`
and `build.rs`, `Manifest.json` and each platform's own manifest, `build.ps1`, `build.bat` and `build.sh`,
a README and git's files. `Manifest.json` says `"rdil": "local"` and lists rdil's four platforms: Android,
Windows, Linux and macOS.

| option | |
| --- | --- |
| `--name <title>` | the title people see; the folder's name by default |
| `--id <id>` | `com.example.<folder>` by default. Change it before you publish: stores know an app by it |
| `--rdil <version>` | `local`, or a version or selector ([RDIL_VERSIONS.md](../../RDIL_VERSIONS.md)) |
| `--add-db` | a database: `src/store.qry` (the schema and the statements), `src/store.rs` (which runs them), and a screen that lists, adds and deletes notes |
| `--from-skeleton [<folder>]` | start from a copy of an app instead of the built-in template: that one, or [`samples/appskeleton`](../../samples/appskeleton) |

The cargo package is the folder's name in small letters and digits (`My-Notes` is `mynotes`), and so is the
program.

The app's build scripts take the options of rdil's `build.ps1` / `build.sh` and hand them over. With no
option at all they build every platform the machine can. They look for rdil in `RDIL_ROOT`, then the nearest
`rdil-root.txt`, then from the app's folder up to the root of the drive for a checkout or a folder named
`rdil`; when that would not lead to this checkout, `--create` also writes an `rdil-root.txt` that names it.

### `--from-skeleton`

Any rdil app that is a workspace of its own can be the skeleton. Its files are copied without `target/`,
`build/`, `out/`, `tools/`, `chats/`, `.git/`, `.cargo/`, `Cargo.lock` and its README, and the new app's names
take the place of the old:

- the id and the title, as the skeleton's manifests have them. A title of one word is changed only in
  manifests and where it is a whole string, because it is often a component's name too;
- the cargo package's name, wherever it stands as a word, in file names too.

`"rdil"` becomes `local` (or what `--rdil` says). Comments about the old app stay.

With no folder, the skeleton is [`samples/appskeleton`](../../samples/appskeleton): settings in a SQLite
database, a settings page, themes, toasts and an app font. To have one of your own by default, name its
folder in `RDIL_SKELETON`, or in an `rdil-skeleton.txt` (one line, relative to the file) at or above the folder
you work in or at the root of the rdil checkout, where git ignores it.

`--add-db` with a skeleton that has a database changes nothing; with one that has none, it is refused.

## `--list`, `--install`, `--install-local`

Versions live in `RDIL_HOME`, else `C:\RDIL` or `~/.rdil`. `--force` replaces one that is there already.

- **`--install`** reads the version tags of rdil's GitHub repository (or the one `RDIL_GITHUB_REPO` names)
  and fetches that tag alone. `1.0` is the newest `1.0.x.x`, and so is `1.0.0` the newest `1.0.0.x`.
- **`--install-local`** needs no tag and no commit: it takes the checkout's files as they are, new ones
  included and ignored ones not, and has the installed copy's `rdil_version.txt` and `rdil::VERSION` say the
  version you gave. The checkout is not changed. An app whose `"rdil"` selects that version then builds with it.

Both are `rdil-install.ps1` / `rdil-install.sh`'s `-GitHub` / `-Local`, which work without this tool.

## `--set-rdil-root [<folder>]`

Keeps `RDIL_ROOT` set for you, to the checkout given or else the one the program is in. Running it again
replaces what it set before.

| | where it is written |
| --- | --- |
| Windows | your user environment variables (`HKEY_CURRENT_USER\Environment`), no administrator needed |
| Linux | `~/.profile`; `~/.bashrc`, `~/.zshenv` or fish's `conf.d/rdil.fish` for your shell, and for the others that have files; `~/.bash_profile` when there is one |
| macOS | `~/.zshenv`, `~/.bash_profile` or fish's, the same way; and `launchctl`, for programs started from the Dock until you log out |

Terminals already open keep the old value; the command prints the line that sets it in one. In a shell's
file it is one line, which ends in `# set by rdil --set-rdil-root`: delete it to undo.

`RDIL_ROOT` comes before everything but `-RdilRoot` / `--rdil-root`: with it set, an app's `rdil-root.txt` and
the checkout whose `build.ps1` you ran no longer decide, and another checkout's `rdil` works with this one too.
Set it when you have one checkout for everything.

## Changing it

`src/main.rs` reads the command line, `app.rs` is `--create`, `root.rs` finds the checkout and keeps
`RDIL_ROOT`, and the installing is `tools/rdil-install`'s. What `--create` writes is in `template/`: `common`
goes into every app, `app` is the built-in one, and `db` goes over it for `--add-db`. `.in` comes off each
file's name, and `@SLUG@`, `@TITLE@`, `@ID@` and `@RDIL@` are filled in. The templates are read when the tool
runs, so changing one needs no rebuild. The tests are `tests/rdil-cli/cli-test.ps1` (`-Part quick` for the ones
that take seconds; `installs` and `apps` can run at the same time) and `cargo test -p rdil-cli -p rdil-install`.
