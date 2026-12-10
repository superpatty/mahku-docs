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

#[test]
fn version_prints_name_and_version() {
    let output = mahku(&["--version"]);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("mahku {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn bad_arguments_exit_with_usage_error() {
    let output = mahku(&["--bogus"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.starts_with("mahku: unknown option '--bogus'"));
}
