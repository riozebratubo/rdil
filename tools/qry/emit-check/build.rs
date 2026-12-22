//! One module a generated file of $RDIL_QRY_GEN, each under a module of its own with an
//! empty `app` beside it (a native type a case names is then a compile error to read).

fn main() {
    println!("cargo:rerun-if-env-changed=RDIL_QRY_GEN");
    println!("cargo:rerun-if-env-changed=RDIL_QRY_SKIP_NATIVE");
    let dir = std::env::var("RDIL_QRY_GEN").expect("RDIL_QRY_GEN: the folder of qry_*.rs");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let mut glue = String::new();
    let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "rs")).collect();
    names.sort();
    for p in names {
        let m = p.file_stem().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&p).unwrap();
        // RDIL_QRY_SKIP_NATIVE: leave out a case that names the app's types (crate::...),
        // whose resolution errors would stop the type check of every other case
        if std::env::var_os("RDIL_QRY_SKIP_NATIVE").is_some() && text.contains("crate::") {
            continue;
        }
        std::fs::write(out.join(format!("{m}.rs")), &text).unwrap();
        glue.push_str(&format!("#[allow(warnings, clippy::all, non_snake_case, non_camel_case_types)]\npub mod {m} {{\n    pub mod case {{\n        include!(concat!(env!(\"OUT_DIR\"), \"/{m}.rs\"));\n    }}\n}}\n"));
    }
    std::fs::write(out.join("all.rs"), glue).unwrap();
}
