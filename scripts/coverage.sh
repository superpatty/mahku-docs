#!/usr/bin/env bash
# Line-coverage gate: fails if library line coverage drops below 95%.
#
# The only file excluded from the report is src/main.rs, the thin launcher
# that parses arguments and starts the event loop (it needs a display).
# Requires cargo-llvm-cov: `cargo install cargo-llvm-cov` and
# `rustup component add llvm-tools-preview`.
#
# Extra arguments are passed to `cargo llvm-cov`, e.g. `--html` or `--open`.
set -euo pipefail

cd "$(dirname "$0")/.."

MIN_LINES="${MIN_LINES:-95}"

cargo llvm-cov \
    --all-targets \
    --ignore-filename-regex '(^|[/\\])src[/\\]main\.rs$' \
    --fail-under-lines "$MIN_LINES" \
    "$@"
