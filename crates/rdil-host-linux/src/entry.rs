//! The launcher entry (DIL's dil_app_linux.cpp desktop_entry), only on request:
//! `--install-desktop` writes `<id>.desktop` under $XDG_DATA_HOME/applications, its Exec
//! pointing at the AppImage ($APPIMAGE) or at this binary, with the hicolor icons;
//! `--uninstall-desktop` takes them away. An app never does this on its own.

use std::path::{Path, PathBuf};

const SIZES: [u32; 12] = [16, 22, 24, 32, 48, 64, 96, 128, 192, 256, 384, 512];

fn icon(root: &Path, size: u32, id: &str) -> PathBuf {
    root.join(format!("icons/hicolor/{size}x{size}/apps/{id}.png"))
}

/// The entry's text with Exec (and TryExec) naming `target`.
fn rewritten(text: &str, target: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Exec=") {
            let args = rest.find(' ').map_or("", |i| &rest[i..]);
            out.push_str(&format!("Exec=\"{target}\"{args}"));
        } else if line.starts_with("TryExec=") {
            out.push_str(&format!("TryExec={target}"));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// The process's exit code.
pub fn run(id: &str, install: bool) -> u8 {
    let data = PathBuf::from(crate::platform::xdg_dir("XDG_DATA_HOME", ".local/share"));
    let entry = data.join(format!("applications/{id}.desktop"));
    if !install {
        let _ = std::fs::remove_file(&entry);
        for n in SIZES {
            let _ = std::fs::remove_file(icon(&data, n, id));
        }
        println!("removed {}", entry.display());
        return 0;
    }
    let Ok(exe) = std::env::current_exe() else { return 1 };
    let Some(dir) = exe.parent() else { return 1 };
    // beside the binary (the folder), under usr/share (the AppImage), or in the build
    // script's <program>.linux folder
    let built = exe.file_name().map(|n| dir.join(format!("{}.linux", n.to_string_lossy())));
    let places: Vec<PathBuf> = [Some(dir.to_path_buf()), Some(dir.join("../share")), built].into_iter().flatten().collect();
    let name = format!("{id}.desktop");
    let source = places.iter().flat_map(|p| [p.join(&name), p.join("applications").join(&name)]).find_map(|p| std::fs::read_to_string(p).ok());
    let Some(text) = source else {
        eprintln!("no {name} beside the program");
        return 1;
    };
    let target = std::env::var("APPIMAGE").ok().filter(|a| !a.is_empty()).unwrap_or_else(|| exe.to_string_lossy().into_owned());
    let wrote = std::fs::create_dir_all(data.join("applications")).and_then(|()| std::fs::write(&entry, rewritten(&text, &target)));
    if wrote.is_err() {
        eprintln!("cannot write {}", entry.display());
        return 1;
    }
    let mut icons = 0;
    for n in SIZES {
        let Some(from) = places.iter().map(|p| icon(p, n, id)).find(|p| p.is_file()) else { continue };
        let to = icon(&data, n, id);
        if to.parent().is_some_and(|p| std::fs::create_dir_all(p).is_ok()) && std::fs::copy(from, to).is_ok() {
            icons += 1;
        }
    }
    println!("installed {} ({icons} icon sizes); Exec={target}", entry.display());
    0
}

#[cfg(test)]
mod tests {
    #[test]
    fn exec_names_the_program() {
        assert_eq!(super::rewritten("[Desktop Entry]\nExec=org.x %F\nTryExec=org.x\n", "/a b/x"), "[Desktop Entry]\nExec=\"/a b/x\" %F\nTryExec=/a b/x\n");
    }
}
