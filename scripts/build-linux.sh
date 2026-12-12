#!/usr/bin/env bash
set -euo pipefail

if [[ $(uname -s) != Linux ]]; then
    printf '%s\n' 'Run this script on Linux to build the Debian package.' >&2
    exit 1
fi

project_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd -- "$project_root"

if ! command -v cargo >/dev/null 2>&1; then
    printf '%s\n' 'Cargo was not found. Install Rust with rustup.' >&2
    exit 1
fi
if ! cargo tauri --version >/dev/null 2>&1; then
    printf '%s\n' 'Tauri CLI was not found. Run cargo install tauri-cli --version 2 --locked.' >&2
    exit 1
fi

exec cargo tauri build --bundles deb -- --locked
