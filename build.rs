//! Build script: stamps `mahku --version` with the git commit it is built
//! from.
//!
//! It passes three values to the crate, always set, empty when unknown:
//!
//! - `MAHKU_STAMP_COMMIT`: the short commit hash;
//! - `MAHKU_STAMP_DATE`: the commit date, as Unix seconds (from git) or as
//!   given in `MAHKU_BUILD_DATE`;
//! - `MAHKU_STAMP_DIRTY`: `1` if tracked files differ from the commit.
//!
//! `src/version.rs` turns them into the version string. Packagers and CI can
//! set `MAHKU_BUILD_COMMIT` (and optionally `MAHKU_BUILD_DATE`, `YYYY-MM-DD`)
//! to skip git; an empty `MAHKU_BUILD_COMMIT` gives the plain version. Without
//! git, or outside this repository's own checkout (a source tarball, even one
//! unpacked inside another git repository), the values are empty and the
//! version is plain.
//!
//! # When this script runs again
//!
//! - `HEAD` moves to another branch or commit: it watches `HEAD` (the
//!   worktree's own, for a linked worktree), the branch's loose ref, or the
//!   nearest existing folder above it if the branch is only in
//!   `packed-refs`, `packed-refs` itself and a `reftable/` folder.
//! - A tracked file changes, which can flip the dirty flag: it watches every
//!   tracked file that exists (`git ls-files`, without `.beads/`). Not
//!   noticed until the next run for another reason: a newly staged file, and
//!   a deleted tracked file coming back. Changing a tracked file that the
//!   build does not use (the README, say) still rebuilds this crate, not its
//!   dependencies.
//! - `MAHKU_BUILD_COMMIT` or `MAHKU_BUILD_DATE` changes, or this file does.
//!
//! `.beads/` (the issue tracker's data, which `bd` rewrites on reads) does not
//! count toward the dirty state.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

const COMMIT_ENV: &str = "MAHKU_BUILD_COMMIT";
const DATE_ENV: &str = "MAHKU_BUILD_DATE";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed={COMMIT_ENV}");
    println!("cargo:rerun-if-env-changed={DATE_ENV}");

    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let (commit, date, dirty) = match env::var_os(COMMIT_ENV) {
        Some(commit) => (
            commit.to_string_lossy().into_owned(),
            env::var(DATE_ENV).unwrap_or_default(),
            false,
        ),
        None => git_stamp(&root).unwrap_or_default(),
    };
    for (name, value) in [
        ("COMMIT", commit.as_str()),
        ("DATE", date.as_str()),
        ("DIRTY", if dirty { "1" } else { "" }),
    ] {
        // One line only: a newline would end the cargo directive.
        let value = value.lines().next().unwrap_or_default().trim();
        println!("cargo:rustc-env=MAHKU_STAMP_{name}={value}");
    }
}

/// Commit, commit time and dirty flag from git, if `root` is the top of a
/// git checkout with at least one commit.
fn git_stamp(root: &Path) -> Option<(String, String, bool)> {
    let top = PathBuf::from(git(root, &["rev-parse", "--show-toplevel"])?);
    if top.canonicalize().ok()? != root.canonicalize().ok()? {
        return None;
    }
    let git_dir = root.join(git(root, &["rev-parse", "--git-dir"])?);
    let common_dir = root.join(git(root, &["rev-parse", "--git-common-dir"])?);

    // Watch before reading HEAD, so the first commit of a new repository is
    // picked up too.
    watch(&git_dir.join("HEAD"));
    if let Some(name) = git(root, &["symbolic-ref", "-q", "HEAD"]) {
        let mut path = common_dir.join(name);
        while !path.exists() && path.pop() && path.starts_with(&common_dir) {}
        if path.starts_with(&common_dir) {
            watch(&path);
        }
    }
    for path in [common_dir.join("packed-refs"), common_dir.join("reftable")] {
        if path.exists() {
            watch(&path);
        }
    }
    // Tracked files that exist: a missing watched path would make cargo run
    // this script on every build.
    let tracked = ["ls-files", "-z", "--", ".", ":(exclude).beads"];
    let tracked = git(root, &tracked).unwrap_or_default();
    for file in tracked.split('\0').filter(|file| !file.is_empty()) {
        let path = root.join(file);
        if path.is_file() {
            watch(&path);
        }
    }

    let commit = git(root, &["rev-parse", "--short", "HEAD"])?;
    let time = git(root, &["show", "-s", "--format=%ct", "HEAD"]).unwrap_or_default();
    let status = [
        "--no-optional-locks",
        "status",
        "--porcelain",
        "--untracked-files=no",
        "--",
        ".",
        ":(exclude).beads",
    ];
    let dirty = git(root, &status).is_some_and(|changes| !changes.is_empty());
    Some((commit, time, dirty))
}

/// Runs git in `dir`; its trimmed output if it succeeded.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8(output.stdout).ok()?.trim().to_owned())
}

fn watch(path: &Path) {
    println!("cargo:rerun-if-changed={}", path.display());
}
