//! The AppImage's own entry in the app menu (#1589): an AppImage has none, so kwant shows with no
//! icon in the launcher and the task bar. At start, only when run as an AppImage (`$APPIMAGE`), kwant
//! writes `kwant.desktop` and its icon into the person's own data folder, and writes them again when
//! the AppImage moved. A system-wide entry (a .deb's) is never touched, and neither is a
//! `kwant.desktop` the person wrote themselves.

use std::io;
use std::path::{Path, PathBuf};

const ICON: &[u8] = include_bytes!("../icons/icon.png");

/// In every entry kwant writes: one without it the person wrote, and it stays as they made it.
const MARK: &str = "X-kwant-AppImage=true";

/// The menu entry for the AppImage at `appimage`.
fn desktop_entry(appimage: &Path) -> String {
    // The Desktop Entry spec quotes an Exec argument with double quotes, escaping \ " ` $ inside, and
    // unescapes the value as a string first: so "\\$" for a dollar and four backslashes for one
    let quoted: String = appimage.to_string_lossy().chars().flat_map(|c| match c {
        '\\' => vec!['\\'; 4],
        '"' | '`' | '$' => vec!['\\', '\\', c],
        // A % in Exec starts a field code
        '%' => vec!['%', '%'],
        c => vec![c],
    }).collect();
    format!(
        "[Desktop Entry]\nType=Application\nName=kwant\nComment=Your team of bots\nExec=\"{quoted}\" %U\n\
         Icon=kwant\nTerminal=false\nCategories=Utility;\nStartupWMClass=kwant\n{MARK}\n"
    )
}

/// Writes `path` only when it holds something else, so a start that changes nothing writes nothing.
fn write_if_changed(path: &Path, bytes: &[u8]) -> io::Result<bool> {
    if std::fs::read(path).is_ok_and(|have| have == bytes) {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Through a file beside it, so a menu never reads half an entry
    let part = path.with_extension("part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, path)?;
    Ok(true)
}

/// Writes the entry and icon under `data_home` (`~/.local/share`). Whether anything changed.
fn add_to_menu(appimage: &Path, data_home: &Path) -> io::Result<bool> {
    let desktop = data_home.join("applications/kwant.desktop");
    if std::fs::read_to_string(&desktop).is_ok_and(|have| !have.contains(MARK)) {
        return Ok(false);
    }
    let icon = write_if_changed(&data_home.join("icons/hicolor/512x512/apps/kwant.png"), ICON)?;
    let entry = write_if_changed(&desktop, desktop_entry(appimage).as_bytes())?;
    Ok(icon || entry)
}

/// `$XDG_DATA_HOME`, else `~/.local/share`.
fn data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
}

/// At start: the menu entry for this AppImage. Nothing outside an AppImage.
pub fn ensure() {
    let Some(appimage) = std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|p| p.is_absolute()) else { return };
    let Some(home) = data_home() else { return };
    match add_to_menu(&appimage, &home) {
        Ok(true) => tracing::info!(appimage = %appimage.display(), "added kwant to the app menu"),
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e, "couldn't add kwant to the app menu"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_is_written_once_and_again_when_the_appimage_moves() {
        let home = std::env::temp_dir().join(format!("kwant-menu-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let entry = home.join("applications/kwant.desktop");

        assert!(add_to_menu(Path::new("/opt/kwant_x86_64.AppImage"), &home).unwrap());
        let text = std::fs::read_to_string(&entry).unwrap();
        assert!(text.contains("Exec=\"/opt/kwant_x86_64.AppImage\" %U\n") && text.contains("StartupWMClass=kwant\n"), "{text}");
        assert_eq!(std::fs::read(home.join("icons/hicolor/512x512/apps/kwant.png")).unwrap(), ICON);

        assert!(!add_to_menu(Path::new("/opt/kwant_x86_64.AppImage"), &home).unwrap(), "nothing changed");
        assert!(add_to_menu(Path::new("/home/a b/$x%.AppImage"), &home).unwrap(), "it moved");
        let text = std::fs::read_to_string(&entry).unwrap();
        assert!(text.contains(r#"Exec="/home/a b/\\$x%%.AppImage" %U"#), "{text}");
        assert!(!home.join("applications/kwant.part").exists());

        // An entry the person wrote stays theirs
        std::fs::write(&entry, "[Desktop Entry]\nExec=/home/me/kwant\n").unwrap();
        assert!(!add_to_menu(Path::new("/opt/kwant_x86_64.AppImage"), &home).unwrap());
        assert_eq!(std::fs::read_to_string(&entry).unwrap(), "[Desktop Entry]\nExec=/home/me/kwant\n");
        let _ = std::fs::remove_dir_all(&home);
    }
}
