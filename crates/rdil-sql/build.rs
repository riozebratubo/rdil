// DilSql.java as dex for the `system` feature on Android (DIL's dex_to_cpp.cmake for
// dil/sql): java/dil/DilSql.java, by javac and d8, into $OUT_DIR/sql.dex, which src/system.rs
// loads from memory. Empty anywhere else, or without a JDK (RDIL_JAVAC, RDIL_D8,
// RDIL_ANDROID_JAR: build.ps1 sets them); then opening a database says Android's
// SQLite is not reachable.

use std::path::{Path, PathBuf};
use std::process::Command;

fn run(what: &str, c: &mut Command) {
    let out = c.output().unwrap_or_else(|e| panic!("{what} could not be run: {e}"));
    assert!(out.status.success(), "{what} failed:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

fn classes(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("the classes").flatten() {
        if e.path().is_dir() {
            classes(&e.path(), out);
        } else {
            out.push(e.path());
        }
    }
}

fn main() {
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let dex = out.join("sql.dex");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=java");
    let tool = |name: &str| {
        println!("cargo:rerun-if-env-changed={name}");
        std::env::var_os(name).filter(|v| !v.is_empty())
    };
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android") || std::env::var_os("CARGO_FEATURE_SYSTEM").is_none() {
        std::fs::write(&dex, []).expect("sql.dex");
        return;
    }
    let (Some(javac), Some(d8), Some(jar)) = (tool("RDIL_JAVAC"), tool("RDIL_D8"), tool("RDIL_ANDROID_JAR")) else {
        println!("cargo:warning=no JDK (RDIL_JAVAC, RDIL_D8, RDIL_ANDROID_JAR; build.ps1 sets them): SQLITE system has no DilSql, and no database opens");
        std::fs::write(&dex, []).expect("sql.dex");
        return;
    };
    let work = out.join("sql-classes");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("the classes' folder");
    run("javac", Command::new(javac).args(["-source", "8", "-target", "8", "-Xlint:-options", "-nowarn", "-encoding", "UTF-8", "-bootclasspath"]).arg(&jar).arg("-d").arg(&work).arg("java/dil/DilSql.java"));
    let mut files = Vec::new();
    classes(&work, &mut files);
    files.sort();
    let dexed = out.join("sql-dex");
    let _ = std::fs::remove_dir_all(&dexed);
    std::fs::create_dir_all(&dexed).expect("the dex folder");
    run("d8", Command::new(d8).args(["--release", "--min-api", "24", "--lib"]).arg(&jar).arg("--output").arg(&dexed).args(files));
    std::fs::rename(dexed.join("classes.dex"), &dex).expect("d8's classes.dex");
}
