//! End-to-end checks of the `mahku` launcher for paths that exit before a
//! window opens, so they run without a display server.

use std::process::{Command, Output};

fn mahku(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mahku"))
        .args(args)
        .output()
        .expect("run mahku")
}

#[test]
fn help_prints_usage_and_succeeds() {
    let output = mahku(&["--help"]);
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Usage: mahku [OPTIONS] [PATH]"));
    assert!(stdout.contains("Ctrl+Shift+O"));
    assert!(stdout.contains("--fullscreen"));
}

/// Whether `stamp` is ` (<hex>[-dirty][ YYYY-MM-DD])`: the commit part of
/// the version. The hash and date are not checked, they change with every
/// commit.
fn is_commit_stamp(stamp: &str) -> bool {
    let Some(inner) = stamp.strip_prefix(" (").and_then(|s| s.strip_suffix(')')) else {
        return false;
    };
    let (commit, date) = inner.split_once(' ').unwrap_or((inner, ""));
    let hash = commit.strip_suffix("-dirty").unwrap_or(commit);
    let date_ok = date.is_empty()
        || (date.len() == 10
            && date.bytes().enumerate().all(|(i, b)| {
                if i == 4 || i == 7 {
                    b == b'-'
                } else {
                    b.is_ascii_digit()
                }
            }));
    hash.len() >= 7 && hash.bytes().all(|b| b.is_ascii_hexdigit()) && date_ok
}

#[test]
fn version_prints_name_version_and_commit() {
    let output = mahku(&["--version"]);
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout, format!("{}\n", mahku_docs::cli::version()));
    let line = stdout.trim_end();
    let rest = line
        .strip_prefix(&format!("mahku {}", env!("CARGO_PKG_VERSION")))
        .unwrap_or_else(|| panic!("{line:?}"));
    // Plain without git (a source tarball); otherwise stamped.
    assert!(rest.is_empty() || is_commit_stamp(rest), "{line:?}");
}

#[test]
fn commit_stamp_format() {
    for good in [
        " (a38949d)",
        " (a38949d 2026-12-10)",
        " (a38949d-dirty 2026-12-10)",
    ] {
        assert!(is_commit_stamp(good), "{good:?}");
    }
    for bad in [
        "",
        " a38949d",
        " (a38949d",
        " (a389)",
        " (a38949g 2026-12-10)",
        " (a38949d 2026-12)",
        " (a38949d 2026/12/10)",
    ] {
        assert!(!is_commit_stamp(bad), "{bad:?}");
    }
}

#[test]
fn bad_arguments_exit_with_usage_error() {
    let output = mahku(&["--bogus"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.starts_with("mahku: unknown option '--bogus'"));
}
