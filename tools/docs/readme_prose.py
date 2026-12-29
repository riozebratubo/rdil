"""The mechanical half of adapting DIL's prose to rdil (R18), outside code fences only:
DIL's file paths to the rdil files that exist, dil:: namespaces to rdil crates, std:: types
to Rust's, `dilc` to `rdilc`, and "C++" (the app's language) to "Rust". What it cannot map
is left as it was and listed, for a person to finish.

    python tools/docs/readme_prose.py docs/REFERENCE.md [--dry]

Run from . Read the diff: a "C++" that means DIL's own code has to go back by hand.
"""
import os
import re
import sys

RUST = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

# DIL's dil/<dir> -> the rdil crate (or folder) that holds the same thing
DIRS = {
    "runtime": "crates/rdil-ui", "render": "crates/rdil-render", "net": "crates/rdil-net",
    "json": "crates/rdil-json", "sql": "crates/rdil-sql", "zip": "crates/rdil-zip",
    "xml": "crates/rdil-xml", "doc": "crates/rdil-doc", "pdfium": "crates/rdil-pdfium",
    "search": "crates/rdil-search",
    "crypto": "crates/rdil-crypto", "platform": "crates/rdil-ui", "bt": "crates/rdil-bt",
    "audio": "crates/rdil-audio", "notify": "crates/rdil-notify", "work": "crates/rdil-work",
    "alarm": "crates/rdil-alarm", "push": "crates/rdil-push", "dyn": "crates/rdil-dyn",
    "color": "crates/rdil-color", "test": "crates/rdil-test", "process": "crates/rdil-process",
    "media": "crates/rdil-media", "video": "crates/rdil-video", "files": "crates/rdil-files",
    "tray": "crates/rdil-tray", "taskbar": "crates/rdil-ui", "keepalive": "crates/rdil-keepalive",
    "support": "crates/rdil-ui", "app": "crates", "compiler": "rdilc", "preview": "preview",
    "controls": "controls", "autostart": "crates/rdil-autostart", "sysstats": "crates/rdil-sysstats",
    "nowplaying": "crates/rdil-nowplaying", "volume": "crates/rdil-volume", "ocr": "crates/rdil-ocr",
    "secret": "crates/rdil-secret", "regex": "crates/rdil-regex", "fonts": "controls/fonts",
    "debug": "debugger", "debugger": "debugger", "linux": "crates/rdil-host-linux",
}

# dil:: namespaces (longest first) -> rdil paths
NAMESPACES = [
    ("dil::net::", "rdil_net::"), ("dil::net", "rdil_net"), ("dil::json", "rdil_json"),
    ("dil::sql::qry", "rdil_sql::qry"), ("dil::sql", "rdil_sql"), ("dil::zip", "rdil_zip"),
    ("dil::xml", "rdil_xml"), ("dil::doc", "rdil_doc"), ("dil::crypto", "rdil_crypto"),
    ("dil::search", "rdil_search"),
    ("dil::secret", "rdil_secret"), ("dil::bt", "rdil_bt"), ("dil::audio", "rdil_audio"),
    ("dil::notify", "rdil_notify"), ("dil::work", "rdil_work"), ("dil::alarm", "rdil_alarm"),
    ("dil::push", "rdil_push"), ("dil::dyn", "rdil_ui::dynamic"), ("dil::color", "rdil_color"),
    ("dil::test", "rdil_test"), ("dil::process", "rdil_process"), ("dil::media", "rdil_media"),
    ("dil::video", "rdil_video"), ("dil::files", "rdil_files"), ("dil::tray", "rdil_tray"),
    ("dil::taskbar_progress", "rdil_ui::taskbar"), ("dil::keepalive", "rdil_keepalive"),
    ("dil::i18n", "rdil_text::i18n"), ("dil::collate", "rdil_text::collate"),
    ("dil::dyntr", "rdil_text::dyntr"), ("dil::font", "rdil_render::font"),
    ("dil::gpu", "rdil_render::gpu"), ("dil::platform", "rdil_ui::screen::platform"),
    ("dil::toast", "rdil_ui::toast"), ("dil::android", "rdil_host_android"),
    ("dil::desktop", "rdil_ui::desktop"), ("dil::a11y", "rdil_ui::a11y"),
    ("dil::autostart", "rdil_autostart"), ("dil::sysstats", "rdil_sysstats"),
    ("dil::nowplaying", "rdil_nowplaying"), ("dil::volume", "rdil_volume"), ("dil::ocr", "rdil_ocr"),
    ("dil::wav", "rdil_wav"), ("dil::regex", "rdil_regex"), ("dil::settings", "rdil_ui::settings"),
    ("dil::post(", "poster.post("), ("dil::post", "a poster's post()"),
    ("dil::after(", "rdil_core::timer::after("), ("dil::every(", "rdil_core::timer::every("),
    ("dil::TimerHandle", "rdil_core::timer::TimerHandle"),
    ("dil::VecModel", "rdil_ui::model::VecModel"), ("dil::Color", "rdil_ui::Color"),
    ("dil::Rect", "rdil_ui::Rect"), ("dil::Point", "rdil_ui::Vec2"), ("dil::Value", "rdil_ui::Value"),
    ("dil::Signal", "rdil_core::signal::Signal"), ("dil::Popup", "rdil_ui::popup::Popup"),
    ("dil::SerialWorker", "rdil_core::worker::SerialWorker"), ("dil::Coalescer", "rdil_core::worker::Coalescer"),
    ("dil::log_info", "rdil_core::log::info"), ("dil::log_warning", "rdil_core::log::warning"),
    ("dil::log_error", "rdil_core::log::error"),
]

TYPES = [
    (r"std::vector<uint8_t>", "Vec<u8>"), (r"std::vector<", "Vec<"), (r"std::vector", "Vec"),
    (r"std::string_view", "&str"), (r"std::string", "String"), (r"std::optional<", "Option<"),
    (r"std::optional", "Option"), (r"std::map<", "BTreeMap<"), (r"std::map", "BTreeMap"),
    (r"std::unique_ptr<", "Box<"), (r"std::shared_ptr<", "Arc<"), (r"int64_t", "i64"),
]


def find_rs(crate_dir, base):
    """An rdil file standing for DIL's dil_<base>.h/.cpp: <base>.rs, or <base>/mod.rs."""
    root = os.path.join(RUST, crate_dir)
    if not os.path.isdir(root):
        return None
    names = {base + ".rs", base.split("_")[-1] + ".rs"}
    for dirpath, dirs, files in os.walk(root):
        dirs[:] = [d for d in dirs if d not in ("target", "out")]
        for f in files:
            if f in names:
                return os.path.relpath(os.path.join(dirpath, f), RUST).replace("\\", "/")
    return None


def find_any(name):
    for top in ("crates", "rdilc", "preview", "controls", "tools"):
        for dirpath, dirs, files in os.walk(os.path.join(RUST, top)):
            dirs[:] = [d for d in dirs if d not in ("target", "out")]
            if name in files:
                return os.path.relpath(os.path.join(dirpath, name), RUST).replace("\\", "/")
    return None


def map_path(m, left):
    d, rest = m.group(1), m.group(2)
    fname = rest.split("/")[-1]
    if fname.endswith(".java"):
        hit = find_any(fname)
        if hit:
            return hit
        left.append(m.group(0))
        return m.group(0)
    crate = DIRS.get(d)
    if not crate:
        left.append(m.group(0))
        return m.group(0)
    base = re.sub(r"\.(h|cpp|mm|cmake|py)$", "", fname)
    base = re.sub(r"^dil_", "", base)
    for suffix in ("_win32", "_android", "_desktop", "_apple", "_bluez", ""):
        hit = find_rs(crate, base[: -len(suffix)] if suffix and base.endswith(suffix) else base)
        if hit:
            return hit
    return crate + "/"


def prose(t, left):
    t = re.sub(r"\bdil/([a-z_]+)/([A-Za-z0-9_./-]+\.(?:h|cpp|mm|java|cmake|py))\b", lambda m: map_path(m, left), t)
    for a, b in NAMESPACES:
        t = t.replace(a, b)
    for a, b in TYPES:
        t = t.replace(a, b)
    t = re.sub(r"(?<![\w-])dilc\b", "rdilc", t)
    # the app's language; C++20 / libc++ / "C++ keyword" (DIL's names) stay
    t = re.sub(r"(?<![\w+])C\+\+(?!20|17|11|'s keyword| keyword|abi)(?![\w+])", "Rust", t)
    return t


def main():
    path = os.path.join(RUST, sys.argv[1])
    s = open(path, encoding="utf-8").read()
    parts = re.split(r"(```.*?```)", s, flags=re.S)
    left = []
    out = "".join(p if i % 2 else prose(p, left) for i, p in enumerate(parts))
    if "--dry" not in sys.argv:
        open(path, "w", encoding="utf-8", newline="\n").write(out)
    for l in sorted(set(left)):
        print("left:", l)
    print(f"{sys.argv[1]}: {sum(1 for a, b in zip(s.splitlines(), out.splitlines()) if a != b)} lines changed")


if __name__ == "__main__":
    main()
