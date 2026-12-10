//! Checks of the Linux desktop entry, `assets/linux/mahku-docs.desktop`.

use std::collections::HashMap;

const DESKTOP_ENTRY: &str = include_str!("../assets/linux/mahku-docs.desktop");

/// The keys of the `[Desktop Entry]` group, without comments or blank lines.
/// Panics on a key that appears twice, which `desktop-file-validate` rejects.
fn desktop_entry_keys(text: &str) -> HashMap<&str, &str> {
    let mut keys = HashMap::new();
    let mut in_group = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_group = line == "[Desktop Entry]";
            continue;
        }
        if !in_group {
            continue;
        }
        let (key, value) = line.split_once('=').expect("a key=value line");
        let previous = keys.insert(key.trim(), value.trim());
        assert!(previous.is_none(), "duplicate key {key}");
    }
    keys
}

#[test]
fn parser_reads_only_the_desktop_entry_group() {
    let keys = desktop_entry_keys(
        "# comment\n[Desktop Entry]\nName=A\n\n# StartupNotify=true\n[Other]\nName=B\n",
    );
    assert_eq!(keys.get("Name"), Some(&"A"));
    assert_eq!(keys.get("StartupNotify"), None);
    assert_eq!(keys.len(), 1);
}

/// The app cannot complete a startup sequence (iced 0.14 does not pass the
/// launcher's activation token to the window), and on GNOME a pending sequence
/// leaves the busy cursor over the window. See CONTRIBUTING.md.
#[test]
fn startup_notify_is_off() {
    let keys = desktop_entry_keys(DESKTOP_ENTRY);
    assert_eq!(keys.get("StartupNotify"), Some(&"false"));
}

#[test]
fn window_class_matches_the_app_id() {
    let keys = desktop_entry_keys(DESKTOP_ENTRY);
    assert_eq!(keys.get("StartupWMClass"), Some(&mahku_docs::APP_ID));
    assert_eq!(keys.get("Icon"), Some(&mahku_docs::APP_ID));
}

#[test]
fn launches_the_mahku_binary() {
    let keys = desktop_entry_keys(DESKTOP_ENTRY);
    // scripts/install-linux.sh rewrites these two lines to the installed path.
    assert_eq!(keys.get("Exec"), Some(&"mahku %f"));
    assert_eq!(keys.get("TryExec"), Some(&"mahku"));
}
