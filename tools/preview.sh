#!/usr/bin/env bash
# Builds rdil's desktop preview for an app and runs it, on Linux and the Mac (preview.ps1 is
# the Windows one and says more).
#
#   tools/preview.sh (--app DIR | --files "A.dil B.dil") [--style S] [--modules "nav audio"]
#                    [--requests "a.req ..."] [--queries "a.qry ..."] [--routes "a.nav ..."] [--sqlite-system]
#                    [--accessibility] [--release] [--no-build] [--build-only] [--no-font] [--] [preview options...]
#
# The preview is two binaries (DECISIONS D68, D72): rdil-preview, the shell (the window,
# the file watcher, the rebuild), and librdil_preview_world.so, the world (the runtime, the
# app's screens, the panel), built again whenever one of the app's .dil files is saved.
# Which app: --app names a folder; the files its build.rs gives rdilc::build::app are
# compiled in, with the requests, queries, routes, modules, style and accessibility it names
# (or every .dil in the folder, or in its ui folder, without one), or --files names them. The
# folder is a path, relative to the current folder or full; there is no default. Anything said here wins over build.rs. They reach the world's
# build script through the environment, which the shell passes on to every rebuild.
# --sqlite-system: the app runs on Android's own SQLite, so its .qry files are checked against
# SQLite 3.22.
#
# Anything not recognised goes to the preview: --device, --zoom, --shot, --tap, --set,
# --renderer gl|vulkan, --backend wayland|x11, --list, --help.
#
# The device's face (Roboto-Regular.ttf) is pulled from an attached phone into
# build/preview/ the first time (--no-font: do not); without a phone the preview draws
# with the system's faces and says the metrics differ.
set -euo pipefail
rust="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
args_given=("$@") rdil_root_arg=''

app="" files="" style="" modules="" requests="" queries="" routes="" a11y="" sqlite_system=""
release="" build=1 run=1 font=1 args=()
need() { [ $# -ge 2 ] || { echo "preview.sh: $1 wants a value" >&2; exit 2; }; }
while [ $# -gt 0 ]; do
    case "$1" in
        --app | --project) need "$@"; app="$2"; shift 2 ;;
        --rdil-root)       need "$@"; rdil_root_arg="$2"; shift 2 ;;
        --files)           need "$@"; files="$2"; shift 2 ;;
        --style)           need "$@"; style="$2"; shift 2 ;;
        --modules)         need "$@"; modules="$2"; shift 2 ;;
        --requests)        need "$@"; requests="$2"; shift 2 ;;
        --queries)         need "$@"; queries="$2"; shift 2 ;;
        --routes)          need "$@"; routes="$2"; shift 2 ;;
        --sqlite-system)   sqlite_system=1; shift ;;
        --accessibility)   a11y=1; shift ;;
        --release)         release=1; shift ;;
        --no-build)        build=0; shift ;;
        --build-only)      run=0; shift ;;
        --no-font)         font=0; shift ;;
        --)                shift; args+=("$@"); break ;;
        *)                 args+=("$1"); shift ;;
    esac
done
[ -n "$app" ] || [ -n "$files" ] || { echo "preview.sh: name the app: --app DIR (relative to the current folder or full: samples/blank), or --files" >&2; exit 2; }
# Which rdil checkout (RDIL_VERSIONS.md, "Which rdil checkout builds an app"): another one's own
# preview.sh takes over.
. "$rust/tools/rdil-root.sh"
rdil_root_found="$(resolve_rdil_root "$rdil_root_arg" "$app" "$rust")" || exit 1
if [ "$rdil_root_found" != "$rust" ]; then
    echo "rdil        $rdil_root_found (its tools/preview.sh shows this)"
    rest=()
    while IFS= read -r -d '' a; do rest+=("$a"); done < <(without_rdil_root ${args_given[@]+"${args_given[@]}"})
    RDIL_ROOT="$rdil_root_found" exec "$rdil_root_found/tools/preview.sh" ${rest[@]+"${rest[@]}"}
fi

# What the app gives the world, as preview.ps1 reads it: KEY=a|b|c lines.
read_app='
import os, re, sys
app, files, style, modules, requests, queries, routes, a11y = sys.argv[1:9]
out = {}
def ab(p, base):
    p = os.path.join(base, p) if not os.path.isabs(p) else p
    if not os.path.exists(p):
        sys.exit("preview.sh: no " + p)
    return os.path.realpath(p)
cwd = os.getcwd()
listed = lambda s: [x for x in s.split() if x]
if files:
    dil = [ab(f, cwd) for f in listed(files)]
    req = [ab(f, cwd) for f in listed(requests)]
    qry = [ab(f, cwd) for f in listed(queries)]
    nav = [ab(f, cwd) for f in listed(routes)]
    mods = listed(modules.replace(",", " "))
    rust_mods, app_dir = [], ""
else:
    d = os.path.realpath(app)
    b = ""
    if os.path.isfile(os.path.join(d, "build.rs")):
        b = open(os.path.join(d, "build.rs"), encoding="utf-8").read()
    strings = lambda t: re.findall(r"\"([^\"]+)\"", t)
    field = lambda name: (lambda m: strings(m.group(1)) if m else [])(re.search(name + r"\s*:\s*vec!\[([^\]]*)\]", b))
    m = re.search(r"rdilc::build::app\(\s*&\[([^\]]*)\]", b) or re.search(r"vec!\[([^\]]*\.dil\"[^\]]*)\]", b)
    dil = [ab(s, d) for s in strings(m.group(1)) if s.endswith(".dil")] if m else []
    ls = lambda sub, ext: sorted(os.path.join(sub, f) for f in os.listdir(sub) if f.endswith(ext) and os.path.isfile(os.path.join(sub, f)))
    if not dil:
        dil = ls(d, ".dil")
    if not dil and os.path.isdir(os.path.join(d, "ui")):
        dil = ls(os.path.join(d, "ui"), ".dil")
    if not dil:
        sys.exit("preview.sh: no .dil files in " + d + " (nor in its ui folder)")
    req = [ab(f, cwd) for f in listed(requests)] or [ab(f, d) for f in field("requests")] or ls(d, ".req")
    qry = [ab(f, cwd) for f in listed(queries)] or [ab(f, d) for f in field("queries")] or ls(d, ".qry")
    nav = [ab(f, cwd) for f in listed(routes)] or [ab(f, d) for f in field("routes")]
    mods = listed(modules.replace(",", " ")) or field("modules")
    if not style:
        st = re.search(r"style\s*:\s*\"([^\"]+)\"", b)
        style = st.group(1) if st else ""
    if not a11y and re.search(r"accessibility\s*:\s*true", b):
        a11y = "1"
    # the Rust modules of the app: what its main.rs declares (`mod x;`, with a #[path] if it
    # gives one), which the native bodies call as crate::x
    rust_mods, path_attr = [], ""
    main_rs = os.path.join(d, "main.rs")
    if os.path.isfile(main_rs):
        for line in open(main_rs, encoding="utf-8"):
            p = re.match(r"^\s*#\[path\s*=\s*\"([^\"]+)\"\]", line)
            if p:
                path_attr = p.group(1)
                continue
            mm = re.match(r"^\s*(pub\s+)?mod\s+(\w+)\s*;", line)
            if mm:
                name = mm.group(2)
                f = os.path.join(d, path_attr) if path_attr else (os.path.join(d, name + ".rs") if os.path.exists(os.path.join(d, name + ".rs")) else os.path.join(d, name, "mod.rs"))
                if os.path.exists(f):
                    rust_mods.append(name + "=" + os.path.realpath(f))
            if line.strip() and not line.strip().startswith("#"):
                path_attr = ""
    app_dir = d
out["FILES"], out["REQUESTS"], out["QUERIES"], out["ROUTES"] = dil, req, qry, nav
out["MODULES"], out["RUST"] = mods, rust_mods
out["STYLE"], out["ACCESSIBILITY"], out["APP_DIR"] = [style], [a11y], [app_dir]
for k, v in out.items():
    print(k + "=" + "|".join(v))
'
given="$(python3 -I -c "$read_app" "$app" "$files" "$style" "$modules" "$requests" "$queries" "$routes" "$a11y")"
while IFS='=' read -r k v; do
    case "$k" in
        FILES) export RDIL_PREVIEW_FILES="$v" ;;
        REQUESTS) export RDIL_PREVIEW_REQUESTS="$v" ;;
        QUERIES) export RDIL_PREVIEW_QUERIES="$v" ;;
        ROUTES) export RDIL_PREVIEW_ROUTES="$v" ;;
        MODULES) export RDIL_PREVIEW_MODULES="$v" ;;
        RUST) export RDIL_PREVIEW_RUST="$v" ;;
        STYLE) export RDIL_PREVIEW_STYLE="$v" ;;
        ACCESSIBILITY) export RDIL_PREVIEW_ACCESSIBILITY="$v" ;;
        # the app's [package.metadata.rdil] (icons, assets, fonts), read by rdilc's build as
        # the app's own build reads it
        APP_DIR) export RDIL_APP_DIR="$v" ;;
    esac
done <<< "$given"
export RDIL_PREVIEW_SQLITE_SYSTEM="$sqlite_system"
export RDIL_PREVIEW_FONT_DIR="${RDIL_PREVIEW_FONT_DIR:-$rust/build/preview}"

if [ "$font" = 0 ]; then
    args+=(--no-font-pull)
fi

profile=debug
[ -n "$release" ] && profile=release
if [ "$build" = 1 ]; then
    (cd "$rust" && cargo build -p rdil-preview -p rdil-preview-world ${release:+--release})
fi
[ "$run" = 1 ] || exit 0
exe="${CARGO_TARGET_DIR:-$rust/target}/$profile/rdil-preview"
[ -x "$exe" ] || { echo "preview.sh: $exe is not built yet; run without --no-build" >&2; exit 1; }
exec "$exe" ${args[@]+"${args[@]}"}
