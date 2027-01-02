# rdil versions

How an rdil version is written, how two are compared, and how an app picks one. rdil follows
DIL's rules (DIL's `DIL_VERSIONS.md`) exactly (DECISIONS.md D8); what is rdil's own is how a version
is installed and how an app's Cargo build reaches it (D76). The code is `tools/rdil-install`
(`version.rs` for the rules, `lib.rs` for installing and choosing); `rdil-install.ps1` /
`rdil-install.sh` and `build.ps1` / `build.sh` call it.

## Writing a version

A version is three or four whole numbers joined by dots: `major.minor.patch` (`1.0.0`) or
`major.minor.patch.build` (`1.0.0.6`).

- Each part is `0` or a number with no leading zero: `1.02.0` and `01.0.0` are not versions.
- No `v` prefix, no suffix: `v1.0.0`, `1.0.0-rc1` and `1.0.0.0.0` are not versions.
- A version is the git tag of the same name, and the folder `<RDIL_HOME>/<version>` it is
  installed in. `rdil_version.txt` at that tag must say the same version.
- rdil's version is DIL's (`dil/dil_version.h`), always: `tools/check_version.py` fails when
  `rdil_version.txt`, the workspace's Cargo version (`1.0.0+7`, build metadata only), rdil's
  `VERSION` and `dil_version.h` disagree. rdil and DIL are two repositories, so each is tagged
  on its own: an rdil version is this repository's tag, and DIL's tag of the same name is made
  in DIL's repository.

## Comparing versions

Part by part, left to right, each part as a number of any size (the longer part is the larger;
parts of one length compare digit by digit). A three-part version has build `0`.

| a | b | a vs b |
|---|---|---|
| `1.2.3` | `1.2.10` | older |
| `1.10.0` | `1.9.9.9` | newer |
| `1.0.0` | `1.0.0.0` | same |
| `1.0.0.1` | `1.0.0` | newer |

The newest of several is found in one pass; of two names for the same version (`1.0.0` and
`1.0.0.0`) the four-part one wins, whatever the order.

## Choosing a version in `Manifest.json`

```json
"rdil": "1.0"
```

| `"rdil"` | picks |
|---|---|
| `"1"`, `"1."`, `"1.*"` | the newest `1.x.x.x` |
| `"1.2"`, `"1.2."`, `"1.2.*"` | the newest `1.2.x.x` |
| `"1.2.3"`, `"1.2.3."`, `"1.2.3.*"` | the newest `1.2.3.x` (`1.2.3` itself counts as `1.2.3.0`) |
| `"1.2.3.4"` | exactly `1.2.3.4` (and `1.2.3` when the build is `0`) |
| `"local"`, or no `"rdil"`, or no Manifest.json | the working tree |

Not accepted: a wildcard anywhere but at the end (`1.*.3`), a lone `*`, anything after a fourth
part, leading zeros. A selector is resolved against this repository's tags
(`RDIL_INSTALL_REPO` names another) and the versions installed in `RDIL_HOME` (folders with an
`installed.txt`) together; names that are not versions are passed over. A version picked and not
installed yet is installed by the same build. Nothing matching stops the build, naming the
repository and the `RDIL_HOME` looked in.

Over the manifest, always the working tree:

- **a member of this repository's workspace** (the suites; no sample is one): its
  `Cargo.toml` names rdil's crates by path;
- `build.ps1 -LocalRdil`, `build.sh --local-rdil`, or `RDIL_LOCAL=1` in the environment: for
  changing rdil and an app together, before the change has a version.

The build says what it chose:

```
rdil        1.0.0.6 (C:/RDIL/1.0.0.6) for Manifest.json's "1.0"
rdil        this working tree (.)
```

## An app outside the workspace

Its `Cargo.toml` is a workspace of its own and names rdil's crates **by version**, not by path:

```toml
[package]
name = "myapp"
version = "1.0.0"
edition = "2024"

[workspace]

[dependencies]
rdil = "1"
rdil-ui = "1"
rdil-core = "1"
rdil-render = "1"

[build-dependencies]
rdilc = "1"
```

The build scripts write a cargo config (`<target>/rdil-use/<package>.toml`) and pass it with
`--config`: a `[patch.crates-io]` entry for each rdil crate the app names, pointing at the chosen
tree (`<RDIL_HOME>/<version>/rust/crates/...`, or the working tree's), that tree's own patches
(the pinned build helpers in `third_party`), its profiles (the small release build), and
`net.offline = true`: nothing comes from crates.io (D6). `RUSTUP_TOOLCHAIN` is set to the toolchain
that tree pins. A plain `cargo build` in the app folder, without the config, does not build.

## Which rdil checkout builds an app

Two things are kept apart: **which rdil** the app wants (`Manifest.json`'s `"rdil"`: a version,
or `"local"`), committed with the app, and **where an rdil checkout is** on this machine, which is
never committed: the build looks for it. The checkout is the first of:

1. `-RdilRoot <folder>` (`build.ps1`, `build.bat`, `deploy.bat`, `tools\preview.ps1`,
   `tools\cargo-config.ps1`), or `--rdil-root <folder>` (`build.sh`, `deploy.sh`,
   `tools/preview.sh`, `tools/cargo-config.sh`);
2. `RDIL_ROOT` in the environment;
3. `rdil-root.txt`, the nearest at or above the app's folder: its first line that is neither
   empty nor a `#` comment names the folder, relative to the file's own folder or full;
4. the checkout whose script you ran.

When the one found is not the checkout whose script you ran, **that checkout's own script takes
over**, with the same options, so its scripts and its crates always go together (`rdil  D:\work\rdil-next
(its build.ps1 does this)`). In that checkout, `"rdil"` then decides as before: a version
(installed from that checkout's tags, under `RDIL_HOME`) or `"local"` (its working tree;
`-LocalRdil` forces it). A folder named in 1-3 that is not an rdil checkout (one with
`rust-toolchain.toml`, `rdilc\Cargo.toml` and `crates\rdil\Cargo.toml`) stops the build with that
message.

```
# rdil-root.txt, at the root of a repository of apps: every app in it builds with this rdil.
# It says where rdil is on this machine: keep it out of git.
..\rdil
```

**Plain cargo and IDEs.** An app names rdil's crates by version (`rdil = "1"`); the build
scripts hand cargo a config that patches them to the tree on every build. For `cargo build`,
`cargo check` or rust-analyzer in the app's own folder, write that config where cargo finds it
by itself:

```
.\tools\cargo-config.ps1 ..\myapp                 tools/cargo-config.sh ../myapp
```

It takes the tree the build would (the search above, then `"rdil"`), writes the app's
`.cargo\config.toml` with the patches and, when the app has no `rust-toolchain.toml`, a copy of
the tree's -- the nightly rdil is built with. Both files say where rdil is on this machine: keep
them out of the app's git, and run it again after changing `"rdil"` or the checkout. A member of
this repository's workspace (a suite) needs neither; the samples are apps like any other.

**Moving an app.** An app's folder can be moved anywhere, the samples' included: nothing in it says
where rdil is. Its `.cargo\config.toml`, when it has one, names rdil by its full path and still
holds. A file of rdil's own is reached as `${RDIL_DIR}/...` in `[package.metadata.rdil]`, and as
`rdilc::build::rdil_dir()` in a `build.rs`. An app's tests (`<app>\tests`, a crate of its own) run
with `tools\test-app.ps1 <app>`, `tools/test-app.sh <app>`.

## Installing

```
.\rdil-install.ps1 1.0.0.7          ./rdil-install.sh 1.0.0.7
.\rdil-install.ps1 1.* -Force       ./rdil-install.sh '1.*' --force
.\rdil-install.ps1 -List            ./rdil-install.sh --list
```

That installs a tag this repository has. Two other sources, by name:

| | |
|---|---|
| `-GitHub`, `--github` | the tag of rdil's GitHub repository (`RDIL_GITHUB_REPO` names another), fetched by itself; nothing changes in this repository |
| `-Local`, `--local` | the working tree as it is, uncommitted changes and new files included, under the version given. No tag is needed. The installed copy's `rdil_version.txt` and `rdil::VERSION` say that version; the checkout's stay. One that is there already is replaced only with `-Force` |

`installed.txt` says which (`source github`, `source local`). The
[`rdil` command-line tool](tools/rdil-cli/README.md) has both, as `--install` and `--install-local`.

`RDIL_HOME` is the environment's, else `C:\RDIL` on Windows and `~/.rdil` elsewhere, and must be
a full path. A version's folder:

```
<RDIL_HOME>/<version>/rust/          rust/ as `git archive <tag>` has it (the working tree only with -Local)
<RDIL_HOME>/<version>/dil/           dil/ at the tag, when it has one (DIL's fetched libraries)
<RDIL_HOME>/<version>/bin/rdilc      that version's rdilc, built at install (its --version checked)
<RDIL_HOME>/<version>/target/        the cargo target folder every app on the version shares,
                                     each flag set in a sub-folder (small, hybrid, android...)
<RDIL_HOME>/<version>/installed.txt  written last (version, commit, when, from where)
```

A folder without `installed.txt`, or whose rdilc is gone, is installed again from scratch. One
install at a time per version (a lock file beside the folder). A tag that moved after its install
is warned about, and the install kept; `-Force` / `--force` makes it again.

Things to know, as DIL's:

- **A new tag is picked up at the next build.** The scripts resolve every time.
- **Two machines can resolve differently** with different tags fetched or versions installed.
  Use an exact four-part version where that matters (a release build).

## Tests

`tests/rdil-versions/versions-test.ps1` (DIL's `tests/dil-versions`): the rules, the
installer's refusals, a real install from a throwaway repository's tag, resolution against tags
and installed folders, every way an app chooses, and an app built on the version, again, on the
working tree and back. `cargo test -p rdil-install` has the rules' tables. `tests/rdil-cli/cli-test.ps1 -Part installs` has
the GitHub and local sources.
