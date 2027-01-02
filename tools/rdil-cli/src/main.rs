//! rdil -- the command-line tool: starts an app, lists and installs rdil versions (DIL's
//! dil/cli/dil_cli.cpp). README.md has its manual.
//!
//! What an app is made of lives in `template/`, read from the rdil checkout the tool works
//! with; the versions are rdil-install's.

mod app;
mod files;
mod root;

use files::{Fail, Res, shown, usage};
use rdil_install::{Place, mark_line, version};
use std::cmp::Ordering;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

/// rdil's version when this was built.
const VERSION: &str = include_str!("../../../rdil_version.txt").trim_ascii();

macro_rules! create_options {
    () => {
        "Options of --create:
  --add-db                        with a SQLite database: a .qry, and a screen that uses it
  --from-skeleton [<app folder>]  start from a copy of an app, renamed. With no folder:
                                  rdil's own skeleton (samples/appskeleton), with settings,
                                  themes and a database
  --name <title>                  the app's title (default: the folder's name)
  --id <id>                       its id, like org.example.myapp (default: com.example.<folder>)
  --rdil <version>                the rdil it builds with: local (the default: the checkout's own
                                  files), or a version like 1.0.0.7 or 1.0
"
    };
}

const CREATE_HELP: &str = concat!(
    "rdil --create <folder> [options]  start an app in a new folder, for every platform

",
    create_options!(),
    "
  rdil --create myapp
  rdil --create ../notes --name \"My Notes\" --id org.example.notes --add-db
"
);

const HELP: &str = concat!(
    " -- starts rdil apps, lists and installs rdil versions

Commands:
  --create <folder> [options]     start an app in a new folder, for every platform
  --list                          the rdil versions installed on this machine
  --install <version>             install a version from GitHub (1.0.0.7; 1.0 is the newest 1.0.x.x)
  --install-local <version>       install the local checkout's files, as they are, as this version
  --set-rdil-root [<folder>]      keep RDIL_ROOT set for you, to this rdil checkout: every rdil build
                                  then uses it. With no folder: the one this program is in
  --version, --help

",
    create_options!(),
    "
Options of --install and --install-local:
  --force                         replace the version when it is installed already

Options of --create, --install and --install-local:
  --rdil-root <folder>            the rdil checkout to work with (default: RDIL_ROOT, else the one
                                  this program is in, else the nearest found going up from the
                                  current folder to the root, in folders named rdil too)
"
);

/// To stdout; a reader that has gone away (`rdil --list | head`) is no error.
pub fn say(text: &str) {
    let _ = std::io::stdout().write_all(text.as_bytes());
}

fn list_versions() -> Res<()> {
    let p = Place::new(None, None)?;
    let home = p.checked_home()?;
    let mut versions: Vec<String> = std::fs::read_dir(home)
        .map(|d| d.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|v| version::is_version(v)).collect())
        .unwrap_or_default();
    versions.sort_by(|a, b| version::compare(a, b).then(Ordering::Less));
    if versions.is_empty() {
        say(&format!("no rdil versions installed in {}\n", shown(home)));
        return Ok(());
    }
    say(&format!("rdil versions in {}:\n", shown(home)));
    for v in &versions {
        let root = p.root(v);
        if !root.join("installed.txt").is_file() {
            say(&format!("  {v:<12} incomplete: installed again when next asked for\n"));
            continue;
        }
        let has = |key: &str| mark_line(&root, key).unwrap_or_default();
        let cut = |s: String, n: usize| s.chars().take(n).collect::<String>();
        let mut from = has("from ");
        if has("source ") == "local" {
            from = format!("the files of {from}{}", if has("changed ") == "yes" { ", with uncommitted changes" } else { "" });
        }
        say(&format!("  {v:<12} {}  {}  {from}\n", cut(has("installed "), 10), cut(has("commit "), 9)));
    }
    Ok(())
}

fn install(root: &Path, v: &str, local: bool, force: bool) -> Res<()> {
    let p = Place::new(None, Some(&root.to_string_lossy()))?;
    let (v, at) = if local { (v.to_string(), rdil_install::install_local(&p, v, force)?) } else { rdil_install::install_github(&p, v, force)? };
    say(&format!("rdil {v}: {}\n", shown(&at)));
    Ok(())
}

fn real(args: &[String]) -> Res<()> {
    if args.is_empty() {
        say(&format!("rdil {VERSION}{HELP}"));
        return Ok(());
    }
    let (mut command, mut value) = (String::new(), String::new());
    let mut plan = app::Plan::default();
    let (mut root, mut force) = (String::new(), false);
    let (mut create_only, mut install_only) = ("", ""); // an option given that belongs to one command

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let following = args.get(i + 1).filter(|n| !n.starts_with("--"));
        let next = |what: &str| following.filter(|n| !n.is_empty()).cloned().ok_or_else(|| usage(format!("{a} needs {what}")));
        let mut takes = false; // the argument after this one is its value
        let is_command = matches!(a, "--create" | "--list" | "--install" | "--install-local" | "--set-rdil-root" | "-set-rdil-root");
        if is_command {
            if !command.is_empty() {
                return Err(usage(format!("{command} and {a} are two commands: one at a time")));
            }
            command = a.to_string();
        }
        match a {
            "--help" | "-h" => {
                say(&if command == "--create" { CREATE_HELP.to_string() } else { format!("rdil {VERSION}{HELP}") });
                return Ok(());
            }
            "--version" => {
                say(&format!("rdil {VERSION}\n"));
                return Ok(());
            }
            "--create" => match following.filter(|n| *n != "-h") {
                Some(f) => (value, takes) = (f.clone(), true),
                None if args.get(i + 1).is_some_and(|n| n == "--help" || n == "-h") => {}
                None => return Err(Fail { what: format!("--create needs the new app's folder\n\n{CREATE_HELP}"), code: 2 }),
            },
            "--install" | "--install-local" => (value, takes) = (next("a version, like 1.0.0.7")?, true),
            "--list" => {}
            "--set-rdil-root" | "-set-rdil-root" => {
                if let Some(f) = following {
                    (value, takes) = (f.clone(), true);
                }
            }
            "--add-db" => (plan.db, create_only) = (true, a),
            "--from-skeleton" => {
                (plan.skeleton, create_only) = (true, a);
                if let Some(f) = following {
                    (plan.skeleton_dir, takes) = (f.clone(), true);
                }
            }
            "--name" => (plan.title, create_only, takes) = (next("the app's title")?, a, true),
            "--id" => (plan.id, create_only, takes) = (next("the app's id")?, a, true),
            "--rdil" => (plan.rdil, create_only, takes) = (next("local or a version")?, a, true),
            "--force" => (force, install_only) = (true, a),
            "--rdil-root" => (root, takes) = (next("a folder")?, true),
            _ => return Err(usage(format!("unknown option {a}"))),
        }
        i += if takes { 2 } else { 1 };
    }

    if command.is_empty() {
        return Err(usage("nothing to do: give --create, --list, --install, --install-local or --set-rdil-root".into()));
    }
    if !create_only.is_empty() && command != "--create" {
        return Err(usage(format!("{create_only} goes with --create <folder>")));
    }
    if !install_only.is_empty() && !command.starts_with("--install") {
        return Err(usage(format!("{install_only} goes with --install and --install-local")));
    }
    match command.as_str() {
        "--list" => list_versions(),
        "--create" => {
            plan.folder = value;
            let app = app::App::plan(&plan)?;
            app::create(&root::find(&root)?, &app, &plan)
        }
        "--install" | "--install-local" => {
            let local = command == "--install-local";
            if if local { !version::is_version(&value) } else { version::selector(&value).is_err() } {
                let or = if local { "" } else { " (or 1.0, for the newest 1.0.x.x)" };
                return Err(usage(format!("{command} \"{value}\": a version is three or four numbers, like 1.0.0 or 1.0.0.7{or}")));
            }
            install(&root::find(&root)?, &value, local, force)
        }
        _ if !root.is_empty() => Err(usage(format!("--set-rdil-root takes the folder itself: rdil --set-rdil-root {root}"))),
        _ => root::keep(&root::to_keep(&value)?),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    match real(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(f) => {
            eprintln!("rdil: {}", f.what);
            ExitCode::from(f.code)
        }
    }
}
