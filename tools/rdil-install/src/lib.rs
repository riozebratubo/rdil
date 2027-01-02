//! rdil's installed versions and the choice of an app's rdil (DECISIONS.md D8, D76): DIL's
//! `dil-install.cmake` and `dil-use.cmake` in Rust. `RDIL_VERSIONS.md` has the rules.
//!
//! An installed version is a folder per version under `RDIL_HOME` (the environment's, else
//! `C:\RDIL` on Windows and `~/.rdil` elsewhere):
//!
//! ```text
//! <RDIL_HOME>/<version>/rust/          rdil at the tag, as `git archive <tag>` has it: the tag's
//!                                     whole tree (rdil's repository), or its rust/ (a tag from
//!                                     before rdil had a repository of its own)
//! <RDIL_HOME>/<version>/dil/           dil/ at such an older tag, when it has one (the third-party
//!                                     folders rust/ found there)
//! <RDIL_HOME>/<version>/bin/rdilc      that version's rdilc, built once
//! <RDIL_HOME>/<version>/target/        the cargo target folder every app on the version shares
//! <RDIL_HOME>/<version>/installed.txt  written last: a folder without it is half made
//! ```
//!
//! A version is the git tag of the same name in this repository (`RDIL_INSTALL_REPO` names
//! another), and its `rdil_version.txt` (`rdil_version.txt` at an older tag) must say the
//! same version. Two more sources, when asked for by name: a tag of rdil's GitHub repository
//! ([`install_github`]) and the working tree as it is ([`install_local`]).

pub mod json;
pub mod toml;
pub mod version;

use std::path::{Path, PathBuf};
use std::process::Command;

pub type Res<T> = Result<T, String>;

/// Forward slashes, no `\\?\`: how paths go into TOML and messages.
pub fn slash(p: &Path) -> String {
    let s = p.to_string_lossy();
    s.trim_start_matches(r"\\?\").replace('\\', "/")
}

fn canon(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Where things are: the versions' folder, the repository the tags come from, and the
/// rust/ this tool was built from (the working tree, `"local"`).
#[derive(Clone, Debug)]
pub struct Place {
    pub home: PathBuf,
    pub repo: PathBuf,
    pub tree: PathBuf,
}

impl Place {
    /// From the environment (`RDIL_HOME`, `RDIL_INSTALL_REPO`), `home` overriding.
    pub fn new(home: Option<&str>, tree: Option<&str>) -> Res<Place> {
        let tree = match tree {
            Some(t) => canon(Path::new(t)),
            None => canon(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")),
        };
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let home = match home.map(str::to_string).or_else(|| env("RDIL_HOME")) {
            Some(h) => PathBuf::from(h),
            None if cfg!(windows) => PathBuf::from("C:/RDIL"),
            None => PathBuf::from(env("HOME").unwrap_or_default()).join(".rdil"),
        };
        let repo = match env("RDIL_INSTALL_REPO") {
            Some(r) => PathBuf::from(r),
            // rdil's own repository; the one above it for a tree that is a folder of another
            None if tree.join(".git").exists() => tree.clone(),
            None => tree.parent().map(Path::to_path_buf).unwrap_or_else(|| tree.clone()),
        };
        Ok(Place { home, repo, tree })
    }

    pub fn root(&self, v: &str) -> PathBuf {
        self.home.join(v)
    }

    /// The versions' folder, refused when relative: each caller would read it against its own
    /// folder. Asked only by what needs it, so an app on the working tree never minds.
    pub fn checked_home(&self) -> Res<&Path> {
        if self.home.is_absolute() {
            Ok(&self.home)
        } else {
            Err(format!("RDIL_HOME \"{}\" is relative: give the folder rdil versions go in as a full path", slash(&self.home)))
        }
    }
}

/// The rdilc of an installed version.
pub fn rdilc_of(root: &Path) -> PathBuf {
    root.join("bin").join(if cfg!(windows) { "rdilc.exe" } else { "rdilc" })
}

fn git(repo: &Path, args: &[&str]) -> Option<String> {
    let o = Command::new("git").arg("-C").arg(repo).args(args).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// The repository's tags (none when git or the repository is not there).
pub fn tags(p: &Place) -> Vec<String> {
    git(&p.repo, &["tag", "-l"]).map(|s| s.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect()).unwrap_or_default()
}

/// The commit a tag names.
pub fn tag_commit(p: &Place, v: &str) -> Option<String> {
    git(&p.repo, &["rev-parse", "-q", "--verify", &format!("refs/tags/{v}^{{commit}}")]).filter(|c| !c.is_empty())
}

/// The folders under RDIL_HOME with an installed.txt (any name: the caller filters).
pub fn installed(p: &Place) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(&p.home) else { return Vec::new() };
    let mut v: Vec<String> = rd.flatten().filter(|e| e.path().join("installed.txt").is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

/// The version `sel` picks among the tags and the installed versions together.
pub fn resolve(p: &Place, sel: &str) -> Res<String> {
    let prefix = version::selector(sel)?;
    p.checked_home()?;
    let mut names = tags(p);
    names.extend(installed(p));
    match version::pick(sel, names.iter().map(String::as_str))? {
        Some(v) => Ok(v.to_string()),
        None => Err(format!(
            "rdil \"{sel}\": no version matches it -- no tag in {} and nothing installed in {} is {}. An rdil version is installed from the tag of the same name (`git tag <version> <commit>`, no \"v\"); `git fetch --tags` brings ones made elsewhere.",
            slash(&p.repo),
            slash(&p.home),
            version::what(&prefix)
        )),
    }
}

/// What a tree's rdil_version.txt says.
pub fn tree_version(tree: &Path) -> Option<String> {
    std::fs::read_to_string(tree.join("rdil_version.txt")).ok().map(|s| s.trim().to_string())
}

/// The toolchain a tree pins (its rust-toolchain.toml's channel).
pub fn toolchain_of(tree: &Path) -> Option<String> {
    let t = toml::parse(&std::fs::read_to_string(tree.join("rust-toolchain.toml")).ok()?).ok()?;
    t.table("toolchain")?.get("channel")?.as_str().map(String::from)
}

/// A command for cargo in `tree`, with that tree's toolchain and none of the caller's
/// cargo settings.
pub fn cargo_in(tree: &Path) -> Command {
    let mut c = Command::new("cargo");
    c.current_dir(tree);
    for k in ["RUSTFLAGS", "CARGO_TARGET_DIR", "CARGO_BUILD_TARGET", "CARGO_ENCODED_RUSTFLAGS", "RUSTC", "RUSTC_WRAPPER", "CARGO_MANIFEST_DIR", "CARGO_PKG_NAME"] {
        c.env_remove(k);
    }
    match toolchain_of(tree) {
        Some(t) => c.env("RUSTUP_TOOLCHAIN", t),
        None => c.env_remove("RUSTUP_TOOLCHAIN"),
    };
    c
}

/// Now as `YYYY-MM-DDTHH:MM:SS` (UTC).
fn now() -> String {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rem) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    // civil from days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}", rem / 3600, rem / 60 % 60, rem % 60)
}

/// What a version's installed.txt says after `key` ("commit ", "from "...).
pub fn mark_line(root: &Path, key: &str) -> Option<String> {
    let t = std::fs::read_to_string(root.join("installed.txt")).ok()?;
    t.lines().find_map(|l| l.strip_prefix(key).map(|r| r.trim().to_string()))
}

/// Says (to stderr) what an install does: DIL's `-- DIL install: ...` lines.
fn say(s: &str) {
    eprintln!("-- rdil install: {s}");
}

fn run(what: &str, c: &mut Command) -> Res<String> {
    let o = c.output().map_err(|e| format!("rdil install: {what} could not start: {e}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    if o.status.success() { Ok(text) } else { Err(format!("rdil install: {what} failed ({}):\n{text}", o.status)) }
}

/// The tar that unpacks the archive: Windows' own bsdtar (Git's GNU tar takes "C:" for a
/// host), the one on PATH elsewhere.
fn tar() -> Command {
    if cfg!(windows) {
        let sys = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let t = Path::new(&sys).join("System32").join("tar.exe");
        if t.is_file() {
            return Command::new(t);
        }
    }
    Command::new("tar")
}

/// Where a version's files come from.
enum Source<'a> {
    /// the tag of its name in [`Place::repo`]
    Tag,
    /// the same, `Place::repo` being a clone of this repository
    GitHub(&'a str),
    /// [`Place::tree`]'s files as they are, given the version
    Local,
}

/// `<RDIL_HOME>/<version>`, installed: as it was, or made now (DIL's dil_install_ensure).
/// One install at a time per version (a lock beside the folder); one that waited finds it
/// done.
pub fn ensure(p: &Place, v: &str, force: bool) -> Res<PathBuf> {
    install(p, v, force, &Source::Tag)
}

fn install(p: &Place, v: &str, force: bool, source: &Source) -> Res<PathBuf> {
    if !version::is_version(v) {
        return Err(version::not_a_version(v));
    }
    p.checked_home()?;
    let root = p.root(v);
    let mark = root.join("installed.txt");
    let rdilc = rdilc_of(&root);
    if mark.is_file() && !rdilc.is_file() {
        say(&format!("{v} has lost its rdilc ({}); installing it again", slash(&rdilc)));
        let _ = std::fs::remove_file(&mark);
    }
    if mark.is_file() && !force {
        check_tag(p, v, &root);
        return Ok(root);
    }
    std::fs::create_dir_all(&p.home).map_err(|e| format!("rdil install: cannot make {}: {e}", slash(&p.home)))?;
    let lock_path = p.home.join(format!("{v}.lock"));
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&lock_path).map_err(|e| format!("rdil install: could not open {}: {e}", slash(&lock_path)))?;
    lock.lock().map_err(|e| format!("rdil install: could not lock {}: {e}", slash(&lock_path)))?;
    if mark.is_file() && !force {
        return Ok(root); // another install made it while this one waited
    }
    let local = matches!(source, Source::Local);
    let found = if local { git(&p.tree, &["rev-parse", "HEAD"]) } else { tag_commit(p, v) };
    let Some(commit) = found else {
        if local {
            return Err(format!("rdil install: {} is not a git checkout with a commit in it: which of its files are rdil's is asked of git", slash(&p.tree)));
        }
        return Err(format!("rdil install: there is no tag \"{v}\" in {}. An rdil version is installed from the tag of the same name (`git tag {v} <commit>`, no \"v\"); `git fetch --tags` brings ones made elsewhere.", slash(&p.repo)));
    };
    say(&format!("{v} ({}{commit}) into {}", if local { "this checkout's files, on " } else { "" }, slash(&root)));
    // rdil at the tag's root (its own repository), or under rust/ (an older tag); an rdil from
    // before installable versions has neither.
    let at_root = local || git(&p.repo, &["cat-file", "-e", &format!("{commit}:rdil_version.txt")]).is_some();
    if !at_root && git(&p.repo, &["cat-file", "-e", &format!("{commit}:rust/rdil_version.txt")]).is_none() {
        return Err(format!("rdil install: tag {v} ({commit}) has no rdil_version.txt: it predates installable rdil versions"));
    }
    if root.exists() {
        std::fs::remove_dir_all(&root).map_err(|e| format!("rdil install: cannot clear {}: {e}", slash(&root)))?;
    }
    std::fs::create_dir_all(&root).map_err(|e| format!("rdil install: cannot make {}: {e}", slash(&root)))?;
    let fail = |e: String| -> String {
        let _ = std::fs::remove_dir_all(&root);
        e
    };
    let tree = root.join("rust");
    let mut changed = false;
    if local {
        changed = git(&p.tree, &["status", "--porcelain"]).is_some_and(|s| !s.is_empty());
        copy_working_tree(&p.tree, &tree).and_then(|()| stamp(&tree, v)).map_err(fail)?;
    } else {
        // rust/ and dil/ at the tag, through a tar file in the folder itself (a relative name:
        // no drive letter for tar to misread)
        let tar_name = ".archive.tar";
        let tar_path = root.join(tar_name);
        // The whole tree into rust/ (rdil's repository: its third_party/ is its own); an older tag's
        // rust/, with dil/ when it has one (rust/'s crates found DIL's fetched libraries there).
        let mut archive = Command::new("git");
        archive.arg("-C").arg(&p.repo).args(["archive", "--format=tar", "-o"]).arg(&tar_path);
        if at_root {
            archive.arg("--prefix=rust/").arg(&commit);
        } else {
            archive.arg(&commit).arg("rust");
            if git(&p.repo, &["cat-file", "-e", &format!("{commit}:dil")]).is_some() {
                archive.arg("dil");
            }
        }
        run(&format!("git archive {v}"), &mut archive).map_err(fail)?;
        let unpacked = run("unpacking rust/ and dil/", tar().current_dir(&root).args(["-xf", tar_name]));
        let _ = std::fs::remove_file(&tar_path);
        unpacked.map_err(fail)?;
    }
    let says = tree_version(&tree).unwrap_or_default();
    if !version::same(&says, v) {
        return Err(fail(format!("rdil install: tag {v} ({commit}) is rdil \"{says}\" by its rust/rdil_version.txt. Tag the commit whose rdil_version.txt says {v}.")));
    }
    say(&format!("building rdilc {v} (a few minutes, this once)"));
    let target = root.join("target");
    run("building rdilc", cargo_in(&tree).args(["build", "-q", "--offline", "-p", "rdilc", "--bin", "rdilc", "--release", "--target-dir"]).arg(&target)).map_err(fail)?;
    let built = target.join("release").join(if cfg!(windows) { "rdilc.exe" } else { "rdilc" });
    std::fs::create_dir_all(root.join("bin")).map_err(|e| fail(e.to_string()))?;
    std::fs::copy(&built, &rdilc).map_err(|e| fail(format!("rdil install: the build left no rdilc at {}: {e}", slash(&built))))?;
    let said = Command::new(&rdilc).arg("--version").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    if !said.strip_prefix("rdilc ").is_some_and(|s| version::same(s, v)) {
        return Err(format!("rdil install: {} says \"{said}\", not \"rdilc {v}\"", slash(&rdilc)));
    }
    let from = match source {
        Source::Tag => slash(&p.repo),
        Source::GitHub(url) => format!("{url}\nsource github"),
        Source::Local => format!("{}\nsource local\nchanged {}", slash(&p.tree), if changed { "yes" } else { "no" }),
    };
    std::fs::write(&mark, format!("version {v}\ncommit {commit}\ninstalled {}\nfrom {from}\n", now())).map_err(|e| format!("rdil install: cannot write {}: {e}", slash(&mark)))?;
    say(&format!("{v} done ({})", slash(&root)));
    drop(lock);
    Ok(root)
}

/// The files git knows of in `from` or would take (new ones included, ignored ones not), as they
/// are now, into `to`. Reads the checkout only: its index stays as it was.
fn copy_working_tree(from: &Path, to: &Path) -> Res<()> {
    let list = git(from, &["ls-files", "-co", "--exclude-standard", "-z"]).ok_or_else(|| format!("rdil install: git could not list the files of {}", slash(from)))?;
    for f in list.split('\0').filter(|f| !f.is_empty()) {
        let src = from.join(f);
        if !src.is_file() {
            continue; // deleted, and not committed yet
        }
        let dst = to.join(f);
        if let Some(d) = dst.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("rdil install: cannot make {}: {e}", slash(d)))?;
        }
        std::fs::copy(&src, &dst).map_err(|e| format!("rdil install: cannot copy {}: {e}", slash(&src)))?;
    }
    Ok(())
}

/// Has the copy in `tree` say it is version `v`: rdil_version.txt (rdilc's too) and
/// rdil::VERSION. Not Cargo.toml's: an app names the crates as "1", which a 9.8.7 is not.
fn stamp(tree: &Path, v: &str) -> Res<()> {
    let put = |p: &Path, text: String| std::fs::write(p, text).map_err(|e| format!("rdil install: cannot write {}: {e}", slash(p)));
    put(&tree.join("rdil_version.txt"), format!("{v}\n"))?;
    let lib = tree.join("crates/rdil/src/lib.rs");
    let mut text = std::fs::read_to_string(&lib).map_err(|e| format!("rdil install: cannot read {}: {e}", slash(&lib)))?;
    let n: Vec<&str> = v.split('.').chain(["0"]).take(4).collect();
    let spelt = if n[3] == "0" { n[..3].join(".") } else { n.join(".") };
    for (key, value) in [
        ("pub const VERSION: Version = ", format!("Version {{ major: {}, minor: {}, patch: {}, build: {} }}", n[0], n[1], n[2], n[3])),
        ("pub const VERSION_STRING: &str = ", format!("\"{spelt}\"")),
    ] {
        let at = text.find(key).map(|i| i + key.len()).ok_or_else(|| format!("rdil install: no \"{key}\" in {}", slash(&lib)))?;
        let end = text[at..].find(';').map_or(text.len(), |i| at + i);
        text.replace_range(at..end, &value);
    }
    put(&lib, text)
}

/// The working tree as it is now, uncommitted changes and new files included, installed as
/// version `v`. One that is there already is an error, unless `force`.
pub fn install_local(p: &Place, v: &str, force: bool) -> Res<PathBuf> {
    if !version::is_version(v) {
        return Err(version::not_a_version(v));
    }
    if v.split('.').any(|n| n.len() > 2) {
        return Err(format!("rdil install: {v}: each part of rdil's version is under 100 (rdil::Version::hex)"));
    }
    p.checked_home()?;
    if !force && p.root(v).join("installed.txt").is_file() {
        return Err(format!("rdil install: {v} is installed already ({}); --force (rdil-install.ps1 -Force) replaces it", slash(&p.root(v))));
    }
    install(p, v, force, &Source::Local)
}

/// rdil's repository on GitHub, or the one `RDIL_GITHUB_REPO` names.
pub fn github_repo() -> String {
    std::env::var("RDIL_GITHUB_REPO").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "https://github.com/riozebratubo/rdil.git".into())
}

/// The version `sel` picks among the GitHub repository's tags, installed from there: that tag
/// alone is fetched, into a temporary folder.
pub fn install_github(p: &Place, sel: &str, force: bool) -> Res<(String, PathBuf)> {
    version::selector(sel)?;
    p.checked_home()?;
    let url = github_repo();
    say(&format!("looking for \"{sel}\" in {url}"));
    // (GIT_TERMINAL_PROMPT: an address that is wrong fails, rather than asks for a password)
    let listed = Command::new("git").args(["ls-remote", "--tags", "--refs", &url]).env("GIT_TERMINAL_PROMPT", "0").output().map_err(|e| format!("rdil install: git could not start: {e}"))?;
    if !listed.status.success() {
        return Err(format!("rdil install: could not read the versions of {url}:\n{}", String::from_utf8_lossy(&listed.stderr).trim()));
    }
    let text = String::from_utf8_lossy(&listed.stdout);
    let mut has: Vec<&str> = text.lines().filter_map(|l| l.split("refs/tags/").nth(1)).map(str::trim).filter(|t| version::is_version(t)).collect();
    has.sort_by(|a, b| version::compare(a, b));
    let Some(v) = version::pick(sel, has.iter().copied())? else {
        let what = if has.is_empty() { "It has no versions at all yet (no tag like 1.0.0).".to_string() } else { format!("It has: {}.", has.join(", ")) };
        return Err(format!("rdil \"{sel}\": no such version in {url}. {what}"));
    };
    let root = p.root(v);
    if !force && root.join("installed.txt").is_file() && rdilc_of(&root).is_file() {
        say(&format!("{v} is installed already ({})", slash(&root)));
        return Ok((v.to_string(), root));
    }
    let tmp = std::env::temp_dir().join(format!("rdil-install-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let mut clone = Command::new("git");
    clone.args(["clone", "-q", "--no-checkout", "--depth", "1", "--branch", v, &url]).arg(&tmp).env("GIT_TERMINAL_PROMPT", "0");
    let made = run(&format!("fetching {v}"), &mut clone).and_then(|_| {
        let there = Place { repo: tmp.clone(), ..p.clone() };
        install(&there, v, force, &Source::GitHub(&url))
    });
    let _ = std::fs::remove_dir_all(&tmp);
    made.map(|root| (v.to_string(), root))
}

/// An installed version whose tag has moved since: said, not acted on.
fn check_tag(p: &Place, v: &str, root: &Path) {
    if mark_line(root, "source ").as_deref() == Some("local") {
        return; // no tag's
    }
    let (Some(now), Some(had)) = (tag_commit(p, v), mark_line(root, "commit ")) else { return };
    if now != had {
        eprintln!("rdil: warning: {v} is installed from {had}, but the tag {v} is now {now}. The install is kept; `rdil-install.ps1 {v} -Force` (or --force) makes it again.");
    }
}

/// The installed versions, "<version> <commit>" each, oldest first.
pub fn list(p: &Place) -> Res<Vec<String>> {
    p.checked_home()?;
    let Ok(rd) = std::fs::read_dir(&p.home) else { return Ok(Vec::new()) };
    let mut dirs: Vec<String> = rd.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    dirs.sort_by(|a, b| match (version::is_version(a), version::is_version(b)) {
        (true, true) => version::compare(a, b).then_with(|| a.len().cmp(&b.len())),
        _ => a.cmp(b),
    });
    Ok(dirs
        .into_iter()
        .map(|d| {
            let root = p.home.join(&d);
            if root.join("installed.txt").is_file() {
                format!("{d} {}", mark_line(&root, "commit ").unwrap_or_default())
            } else {
                format!("{d} (incomplete: installed again when next asked for)")
            }
        })
        .collect())
}

// ---- An app's rdil (dil-use.cmake) ---------------------------------------------------------

/// What an app builds against.
#[derive(Clone, Debug, Default)]
pub struct Use {
    /// "local" or the version resolved
    pub version: String,
    /// what Manifest.json said ("" when nothing)
    pub selector: String,
    /// why it is local when the manifest names a version
    pub why: String,
    /// the rust/ the app builds against
    pub tree: PathBuf,
    /// the app is a member of the working tree's workspace
    pub member: bool,
    /// the app's Cargo.toml
    pub manifest: PathBuf,
    /// the app's package name
    pub package: String,
    /// the cargo target folder (scripts add their flag sets' sub-folders)
    pub target: PathBuf,
    /// the toolchain the tree pins
    pub toolchain: String,
    /// the cargo `--config` file written ("" for a member)
    pub config: Option<PathBuf>,
}

/// What Manifest.json's `"rdil"` says (None: no manifest, or no key).
pub fn manifest_rdil(app: &Path) -> Res<Option<String>> {
    let f = app.join("Manifest.json");
    let Ok(bytes) = std::fs::read(&f) else { return Ok(None) };
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let text = String::from_utf8_lossy(bytes);
    let v = json::parse(&text).map_err(|e| format!("{}: not a JSON object ({e})", slash(&f)))?;
    let json::Value::Object(members) = v else { return Err(format!("{}: not a JSON object", slash(&f))) };
    match members.iter().find(|(k, _)| k == "rdil") {
        None => Ok(None),
        Some((_, json::Value::Str(s))) => Ok(Some(s.clone())),
        Some(_) => Err("Manifest.json: \"rdil\" is a version string, \"1.0.0\" or \"1.0.0.1\", a selector like \"1.*\", or \"local\"".into()),
    }
}

/// The packages of a tree's workspace: (name, folder).
pub fn tree_packages(tree: &Path) -> Res<Vec<(String, PathBuf)>> {
    let ws = toml::parse(&std::fs::read_to_string(tree.join("Cargo.toml")).map_err(|e| format!("{}: {e}", slash(&tree.join("Cargo.toml"))))?)?;
    let mut out = Vec::new();
    for m in ws.table("workspace").and_then(|w| w.get("members")).and_then(toml::Value::as_array).unwrap_or_default() {
        let Some(m) = m.as_str() else { continue };
        let dir = tree.join(m);
        let Ok(text) = std::fs::read_to_string(dir.join("Cargo.toml")) else { continue };
        let Ok(t) = toml::parse(&text) else { continue };
        if let Some(n) = t.table("package").and_then(|p| p.get("name")).and_then(toml::Value::as_str) {
            out.push((n.to_string(), dir));
        }
    }
    Ok(out)
}

/// The package names an app depends on by version (not by path or git), in every kind of
/// dependency table, a renamed one by its package.
pub fn version_deps(app: &toml::Table) -> Vec<String> {
    let mut tables: Vec<&toml::Table> = Vec::new();
    let kinds = ["dependencies", "build-dependencies", "dev-dependencies"];
    for k in kinds {
        if let Some(t) = app.table(k) {
            tables.push(t);
        }
    }
    if let Some(targets) = app.table("target") {
        for (_, t) in &targets.0 {
            for k in kinds {
                if let Some(d) = t.as_table().and_then(|t| t.get(k)).and_then(toml::Value::as_table) {
                    tables.push(d);
                }
            }
        }
    }
    let mut out: Vec<String> = Vec::new();
    for t in tables {
        for (name, spec) in &t.0 {
            let (pkg, by_version) = match spec {
                toml::Value::Str(_) => (name.clone(), true),
                toml::Value::Table(s) => {
                    let pkg = s.get("package").and_then(toml::Value::as_str).unwrap_or(name).to_string();
                    (pkg, s.get("path").is_none() && s.get("git").is_none() && s.get("workspace").is_none())
                }
                _ => continue,
            };
            if by_version && !out.contains(&pkg) {
                out.push(pkg);
            }
        }
    }
    out
}

/// The folders of the path dependencies a Cargo.toml names, relative to `dir`.
fn path_dep_dirs(t: &toml::Table, dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for k in ["dependencies", "build-dependencies"] {
        for (_, spec) in t.table(k).map(|t| t.0.as_slice()).unwrap_or_default() {
            if let Some(p) = spec.as_table().and_then(|s| s.get("path")).and_then(toml::Value::as_str) {
                out.push(dir.join(p));
            }
        }
    }
    out
}

/// What [`version_deps`] gives, for the app and every crate it reaches by path (an app split
/// into crates of its own: an app's deck and deckserver), each once.
pub fn version_deps_deep(app: &toml::Table, dir: &Path) -> Vec<String> {
    let mut out = version_deps(app);
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut todo = path_dep_dirs(app, dir);
    while let Some(d) = todo.pop() {
        let d = std::fs::canonicalize(&d).unwrap_or(d);
        if seen.contains(&d) {
            continue;
        }
        seen.push(d.clone());
        let Ok(t) = std::fs::read_to_string(d.join("Cargo.toml")).map_err(|e| e.to_string()).and_then(|x| toml::parse(&x)) else { continue };
        for v in version_deps(&t) {
            if !out.contains(&v) {
                out.push(v);
            }
        }
        todo.extend(path_dep_dirs(&t, &d));
    }
    out
}

/// The cargo `--config` text that builds `app` against `tree`: a patch per rdil package the
/// app (or a crate it reaches by path) names by version, the tree's own patches, and the
/// tree's profiles.
pub fn config_text(tree: &Path, app: &toml::Table, label: &str) -> Res<String> {
    let ws = toml::parse(&std::fs::read_to_string(tree.join("Cargo.toml")).map_err(|e| e.to_string())?)?;
    let pkgs = tree_packages(tree)?;
    // offline: every crate is patched to a folder, and rdil takes nothing from crates.io (D6)
    let mut o = format!("# Written by rdil-install for {label}: rdil from {}. Rewritten at every build.\n\n[net]\noffline = true\n\n[patch.crates-io]\n", slash(tree));
    let mut patched: Vec<String> = Vec::new();
    for d in version_deps_deep(app, Path::new(label)) {
        // (a crate under crates/ that is a workspace of its own is no member: rdil-host-embedded)
        let dir = pkgs.iter().find(|(n, _)| *n == d).map(|(_, dir)| dir.clone()).or_else(|| {
            let own = tree.join("crates").join(&d);
            own.join("Cargo.toml").is_file().then_some(own)
        });
        if let Some(dir) = dir {
            o.push_str(&format!("{} = {{ path = {} }}\n", toml::key(&d), toml::quote(&slash(&dir))));
            patched.push(d);
        }
    }
    if let Some(p) = ws.table("patch.crates-io") {
        for (name, spec) in &p.0 {
            if patched.contains(name) {
                continue;
            }
            let Some(t) = spec.as_table() else { continue };
            let mut t = t.clone();
            for (k, v) in &mut t.0 {
                if k == "path"
                    && let toml::Value::Str(s) = v
                {
                    *s = slash(&tree.join(&*s));
                }
            }
            o.push_str(&format!("{} = {}\n", toml::key(name), toml::write(&toml::Value::Table(t))));
        }
    }
    if let Some(profiles) = ws.table("profile") {
        for (name, body) in &profiles.0 {
            let Some(body) = body.as_table() else { continue };
            o.push_str(&format!("\n[profile.{}]\n", toml::key(name)));
            for (k, v) in &body.0 {
                o.push_str(&format!("{} = {}\n", toml::key(k), toml::write(v)));
            }
        }
    }
    Ok(o)
}

/// Which rdil `app` (a folder with a Cargo.toml) builds against, the version installed when
/// it is not yet, and the cargo config written to `config_out` (default
/// `<target>/rdil-use/<package>.toml`). `local` is -LocalRdil / RDIL_LOCAL=1.
pub fn use_app(p: &Place, app: &Path, local: bool, config_out: Option<&Path>) -> Res<Use> {
    let app = canon(app);
    let manifest = app.join("Cargo.toml");
    let app_toml = toml::parse(&std::fs::read_to_string(&manifest).map_err(|_| format!("no Cargo.toml in {}", slash(&app)))?).map_err(|e| format!("{}: {e}", slash(&manifest)))?;
    let package = app_toml.table("package").and_then(|t| t.get("name")).and_then(toml::Value::as_str).ok_or_else(|| format!("no package name in {}", slash(&manifest)))?.to_string();
    let asked = manifest_rdil(&app)?;
    let member = tree_packages(&p.tree)?.iter().any(|(_, d)| canon(d) == app);
    let env_local = std::env::var("RDIL_LOCAL").is_ok_and(|v| !v.is_empty() && v != "0");
    let mut u = Use { version: "local".into(), selector: asked.clone().unwrap_or_default(), member, manifest, package, ..Use::default() };
    match asked.as_deref() {
        None | Some("local") => {}
        Some(sel) if member => u.why = format!(" (a member of {}'s workspace; Manifest.json asks for {sel})", slash(&p.tree)),
        Some(sel) if local || env_local => u.why = format!(" ({}; Manifest.json asks for {sel})", if local { "-LocalRdil" } else { "RDIL_LOCAL" }),
        Some(sel) => {
            let v = resolve(p, sel)?;
            if v != sel {
                u.why = format!(" for Manifest.json's \"{sel}\"");
            }
            u.version = v;
        }
    }
    if u.version == "local" {
        u.tree = p.tree.clone();
        u.target = p.tree.join("target");
    } else {
        let root = ensure(p, &u.version, false)?;
        u.tree = root.join("rust");
        u.target = root.join("target");
    }
    u.toolchain = toolchain_of(&u.tree).unwrap_or_default();
    if !u.member {
        let to = match config_out {
            Some(c) => c.to_path_buf(),
            None => u.target.join("rdil-use").join(format!("{}.toml", u.package)),
        };
        let text = config_text(&u.tree, &app_toml, &slash(&app))?;
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("cannot make {}: {e}", slash(d)))?;
        }
        if std::fs::read_to_string(&to).ok().as_deref() != Some(text.as_str()) {
            std::fs::write(&to, text).map_err(|e| format!("cannot write {}: {e}", slash(&to)))?;
        }
        u.config = Some(to);
    }
    Ok(u)
}

/// DIL's styles, what `${DIL_STYLES}` stands for in a variant list (rdilc::build::STYLES).
pub const STYLES: &[&str] = &["material", "simple", "material2", "fluent", "cupertino", "materialyou"];

/// An app's variants, as its `[package.metadata.rdil] variants` lists them (DIL's
/// DIL_APP_VARIANTS, tools/variants.ps1): `"${DIL_STYLES}"` (or `"${RDIL_STYLES}"`) stands for
/// every style. An error when it lists none.
pub fn variants(app: &Path) -> Res<Vec<String>> {
    let manifest = app.join("Cargo.toml");
    let t = toml::parse(&std::fs::read_to_string(&manifest).map_err(|_| format!("no Cargo.toml in {}", slash(app)))?).map_err(|e| format!("{}: {e}", slash(&manifest)))?;
    let Some(list) = t.table("package.metadata.rdil").and_then(|m| m.get("variants")).and_then(toml::Value::as_array) else {
        return Err(format!("{} lists no variants: -Variant all needs `variants = [...]` under [package.metadata.rdil]", slash(&manifest)));
    };
    let mut out: Vec<String> = Vec::new();
    for v in list {
        let Some(s) = v.as_str() else { continue };
        let add: Vec<&str> = if s == "${DIL_STYLES}" || s == "${RDIL_STYLES}" { STYLES.to_vec() } else { vec![s] };
        for a in add {
            if !a.is_empty() && !out.iter().any(|o| o == a) {
                out.push(a.to_string());
            }
        }
    }
    if out.is_empty() {
        return Err(format!("{}: variants is empty", slash(&manifest)));
    }
    Ok(out)
}
