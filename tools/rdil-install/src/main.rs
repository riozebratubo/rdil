//! rdil-install: rdil's versions from the command line (lib.rs has the layout).

use rdil_install::{Place, ensure, install_github, install_local, list, resolve, slash, use_app, variants, version};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: rdil-install [--home <dir>] [--tree <rust dir>] <command>
  install <version or selector> [--force]   install a version (the one a selector picks)
  install <version or selector> --github [--force]   ...from rdil's GitHub repository (RDIL_GITHUB_REPO)
  install <version> --local [--force]       this working tree's files, as they are, as that version
  list                                      the installed versions
  resolve <selector>                        the version a selector picks
  use <app folder> [--local] [--config-out <file>]
                                            which rdil an app builds against, as key=value lines;
                                            installs the version first when it is not
  compare <a> <b>                           -1, 0 or 1
  same <a> <b>                              ON when both are versions and the same one, else OFF
  max <version>...                          the newest
  selector <selector>                       the parts a selector fixes
  variants <app folder>                     the app's variants, one a line
  home                                      the folder versions go in (RDIL_HOME)";

fn main() -> ExitCode {
    match real() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn real() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut take = |flag: &str| -> Result<Option<String>, String> {
        match args.iter().position(|a| a == flag) {
            None => Ok(None),
            Some(i) if i + 1 < args.len() => {
                let v = args.remove(i + 1);
                args.remove(i);
                Ok(Some(v))
            }
            Some(_) => Err(format!("{flag} wants a value")),
        }
    };
    let home = take("--home")?;
    let tree = take("--tree")?;
    let config_out = take("--config-out")?;
    let flag = |args: &mut Vec<String>, f: &str| -> bool {
        let at = args.iter().position(|a| a == f);
        if let Some(i) = at {
            args.remove(i);
        }
        at.is_some()
    };
    let force = flag(&mut args, "--force");
    let local = flag(&mut args, "--local");
    let github = flag(&mut args, "--github");
    if args.is_empty() || flag(&mut args, "--help") || flag(&mut args, "-h") {
        println!("{USAGE}");
        return Ok(());
    }
    let cmd = args.remove(0);
    let one = |args: &[String]| -> Result<String, String> {
        match args {
            [a] => Ok(a.clone()),
            _ => Err(USAGE.to_string()),
        }
    };
    match cmd.as_str() {
        "compare" => {
            let [a, b] = args.as_slice() else { return Err(USAGE.into()) };
            for v in [a, b] {
                if !version::is_version(v) {
                    return Err(version::not_a_version(v));
                }
            }
            println!("{}", version::compare(a, b) as i8);
        }
        "same" => {
            let [a, b] = args.as_slice() else { return Err(USAGE.into()) };
            println!("{}", if version::same(a, b) { "ON" } else { "OFF" });
        }
        "max" => {
            for v in &args {
                if !version::is_version(v) {
                    return Err(version::not_a_version(v));
                }
            }
            println!("{}", version::max(args.iter().map(String::as_str)).unwrap_or(""));
        }
        "variants" => {
            for v in variants(std::path::Path::new(&one(&args)?))? {
                println!("{v}");
            }
        }
        "selector" => println!("{}", version::selector(&one(&args)?)?),
        "home" => println!("{}", slash(&Place::new(home.as_deref(), tree.as_deref())?.home)),
        "resolve" => {
            let p = Place::new(home.as_deref(), tree.as_deref())?;
            println!("{}", resolve(&p, &one(&args)?)?);
        }
        "list" => {
            let p = Place::new(home.as_deref(), tree.as_deref())?;
            let lines = list(&p)?;
            if lines.is_empty() {
                println!("no rdil versions installed in {}", slash(&p.home));
            } else {
                println!("rdil versions in {}:", slash(&p.home));
                for l in lines {
                    println!("  {l}");
                }
            }
        }
        "install" => {
            let p = Place::new(home.as_deref(), tree.as_deref())?;
            let sel = one(&args)?;
            if local && github {
                return Err("--local and --github: one of them".into());
            }
            let (v, root) = if local {
                let root = install_local(&p, &sel, force)?;
                (sel, root)
            } else if github {
                install_github(&p, &sel, force)?
            } else {
                let v = resolve(&p, &sel)?;
                if v != sel {
                    eprintln!("-- rdil \"{sel}\" is {v}");
                }
                let root = ensure(&p, &v, force)?;
                (v, root)
            };
            println!("rdil {v}: {}", slash(&root));
        }
        "use" => {
            let p = Place::new(home.as_deref(), tree.as_deref())?;
            let app = PathBuf::from(one(&args)?);
            let u = use_app(&p, &app, local, config_out.as_deref().map(std::path::Path::new))?;
            let shown = if u.version == "local" { format!("this working tree ({})", slash(&u.tree)) } else { format!("{} ({})", u.version, slash(u.tree.parent().unwrap_or(&u.tree))) };
            eprintln!("rdil        {shown}{}", u.why);
            println!("version={}", u.version);
            println!("selector={}", u.selector);
            println!("tree={}", slash(&u.tree));
            println!("member={}", u8::from(u.member));
            println!("manifest={}", slash(&u.manifest));
            println!("package={}", u.package);
            println!("target={}", slash(&u.target));
            println!("toolchain={}", u.toolchain);
            println!("config={}", u.config.as_deref().map(slash).unwrap_or_default());
        }
        _ => return Err(format!("unknown command {cmd}\n{USAGE}")),
    }
    Ok(())
}
