"""Makes samples/<name> from DIL's samples/<name>: the .dil files and the manifests
copied, and Cargo.toml, build.rs, main.rs and android.rs written from DIL's CMakeLists.txt (its DIL
files, its STYLE) and main.cpp (the screen `app.run<ui::X>()` names). A sample whose
main.cpp does more than run its screen is reported, and its main.rs holds only the run.

    python tools/r9/new_sample.py multiwin [--force]

Adds the crate to Cargo.toml's members.
"""
import os
import pathlib
import re
import shutil
import sys

RUST = pathlib.Path(__file__).resolve().parents[2]
REPO = pathlib.Path(os.environ.get("DIL_ROOT") or RUST.parent / "dil")   # DIL's checkout


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    force = "--force" in sys.argv
    if len(args) != 1:
        print(__doc__)
        return 2
    name = args[0]
    src = REPO / "samples" / name
    dst = RUST / "samples" / name
    if not src.is_dir():
        print(f"no DIL sample {src}")
        return 1
    if dst.exists() and not force:
        print(f"{dst} exists (--force to write it again)")
        return 1
    dst.mkdir(parents=True, exist_ok=True)
    # CMake's comments out first: they name files too ("rename blank.dil")
    cm = re.sub(r"#.*", "", (src / "CMakeLists.txt").read_text(encoding="utf-8"))
    m = re.search(r"\bDIL\s+(.*?)(?:\)|\b[A-Z_]{3,}\s)", cm, re.S)
    dil_files = []
    if m:
        for tok in m.group(1).split():
            tok = tok.replace("${CMAKE_CURRENT_SOURCE_DIR}/", "")
            if tok.endswith(".dil"):
                dil_files.append(tok)
    style = re.search(r"\bSTYLE\s+(\w+)", cm)
    style = style.group(1) if style else ""
    for f in list(src.glob("*.dil")) + [src / "WindowsManifest.json", src / "Manifest.json"]:
        if f.is_file():
            shutil.copy2(f, dst / f.name)
    # an app id of its own: the rdil build is never installed over DIL's
    android = src / "AndroidManifest.xml"
    if android.is_file():
        mf = android.read_text(encoding="utf-8")
        mf = re.sub(r'package="[^"]+"', f'package="com.example.rdil.{re.sub("[^a-z0-9_]", "", name.lower())}"', mf, count=1)
        (dst / "AndroidManifest.xml").write_text(mf, encoding="utf-8")
    for d in ["res", "svgs", "icons", "images", "assets"]:
        if (src / d).is_dir():
            shutil.copytree(src / d, dst / d, dirs_exist_ok=True)
    main_cpp = (src / "main.cpp").read_text(encoding="utf-8") if (src / "main.cpp").is_file() else ""
    run = re.search(r"run<\s*(\w+)::(\w+)\s*>", main_cpp)
    comp = run.group(2) if run else name.capitalize()
    module = pathlib.Path(dil_files[0]).stem.replace("-", "_") if dil_files else name
    plain = re.sub(r"//.*", "", main_cpp)
    if run and ("([" in plain or "add_image_provider" in plain or plain.count(";") > 2):
        print(f"note: {name}'s main.cpp does more than run its screen; main.rs runs the screen only")
    files = ", ".join(f'"{f}"' for f in dil_files) or f'"{name}.dil"'
    style_opt = f'style: "{style}".into(), ' if style else ""
    (dst / "Cargo.toml").write_text(f"""# {name} -- DIL's samples/{name}, on rdil (made by tools/r9/new_sample.py).
[package]
name = "{name}"
version.workspace = true
edition.workspace = true
license.workspace = true
publish.workspace = true
rust-version.workspace = true

[[bin]]
name = "{name}"
path = "main.rs"

# libmain.so on Android, which NativeActivity loads: only build.ps1 compiles it
[[example]]
name = "main"
path = "android.rs"
crate-type = ["cdylib"]
required-features = ["android"]

[features]
android = []
hybrid_crt = ["rdil/hybrid_crt"]
# ACCESSIBILITY: Accessible.* kept and the UI Automation bridge built in
accessibility = ["rdil/accessibility"]
opengl_fallback = ["rdil/opengl_fallback"]

[dependencies]
rdil = {{ path = "../../crates/rdil" }}
rdil-ui = {{ path = "../../crates/rdil-ui" }}
rdil-core = {{ path = "../../crates/rdil-core" }}
rdil-render = {{ path = "../../crates/rdil-render" }}

[build-dependencies]
rdilc = {{ path = "../../rdilc" }}

[lints]
workspace = true

[package.metadata.rdil]
version_name = "1.0"
version_code = 1
""", encoding="utf-8")
    (dst / "build.rs").write_text(f"""// The app's .dil files compiled into OUT_DIR (with every control they reach), and its
// Windows identity from WindowsManifest.json, or what its APK needs (DIL's dil_app()).
fn main() {{
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&[{files}], &rdilc::build::Options {{ {style_opt}..Default::default() }});
    rdilc::build::windows_app();
    rdilc::build::android_app();
}}
""", encoding="utf-8")
    (dst / "main.rs").write_text(f"""// DIL's samples/{name}/main.cpp: the platform up, then the screen run.

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

fn main() -> std::process::ExitCode {{
    dil_start(|app| app.run::<{module}::{comp}>())
}}
""", encoding="utf-8")
    (dst / "android.rs").write_text("""// The app as Android loads it: the same main.rs, whose main() runs on the activity's
// frame thread (dil_host_app.rs exports ANativeActivity_onCreate, which calls it).
include!("main.rs");
""", encoding="utf-8")
    ws = RUST / "Cargo.toml"
    text = ws.read_text(encoding="utf-8")
    entry = f'    "samples/{name}",\n'
    if entry not in text:
        text = text.replace('    "samples/blank",\n', '    "samples/blank",\n' + entry, 1)
        ws.write_text(text, encoding="utf-8")
    print(f"{dst}: {', '.join(dil_files)} -> {module}::{comp}{' (style ' + style + ')' if style else ''}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
