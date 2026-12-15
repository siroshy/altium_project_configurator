#!/usr/bin/env bash
set -euo pipefail

fail() {
    printf '%s\n' "$1" >&2
    exit 1
}

[[ $(uname -s) == Linux && $(uname -m) == x86_64 ]] || fail 'Run this script on x86-64 Linux or WSL.'

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."

app_name=altium-project-configurator
manifest_path=src-tauri/Cargo.toml
target_dir=src-tauri/target
linux_target=x86_64-unknown-linux-gnu
windows_target=x86_64-pc-windows-msvc
output_dir="$PWD/dist"

# WSL can start Bash without loading the interactive profile that adds rustup to PATH.
if ! command -v cargo >/dev/null 2>&1 && [[ -f ~/.cargo/env ]]; then
    source ~/.cargo/env
fi
command -v cargo >/dev/null 2>&1 || fail 'Cargo was not found. Install Rust in Linux or WSL with rustup.'

# The dev profile keeps debug information. custom-protocol embeds the local UI in each binary.
build_options=(--manifest-path "$manifest_path" --target-dir "$target_dir"
    --locked --profile dev --bin "$app_name" --features custom-protocol)

if [[ $# == 0 ]]; then
    cargo xwin --version >/dev/null 2>&1 || fail 'Install cargo-xwin with: cargo install --locked cargo-xwin'
    windows_binary="$target_dir/$windows_target/debug/$app_name.exe"
    build_windows=true
elif [[ $# == 2 && $1 == --windows-exe ]]; then
    # build-windows.cmd supplies its native MSVC output and lets WSL build the Linux binary.
    windows_binary=$2
    [[ -f $windows_binary ]] || fail "Windows executable not found: $windows_binary"
    build_windows=false
else
    fail 'Run build-linux.sh without arguments to build both executables.'
fi

printf '%s\n' 'Building the Linux debug executable...'
cargo build "${build_options[@]}" --target "$linux_target"
if [[ $build_windows == true ]]; then
    printf '%s\n' 'Building the Windows debug executable...'
    XWIN_CACHE_DIR="${XWIN_CACHE_DIR:-$PWD/$target_dir/xwin}" XWIN_ARCH="${XWIN_ARCH:-x86_64}" \
        cargo xwin build "${build_options[@]}" --target "$windows_target"
fi

# Stage both copies after the builds succeed so a compiler or copy error leaves the previous pair in place.
mkdir -p -- "$output_dir"
staging_dir=$(mktemp -d -- "$output_dir/.build.XXXXXXXX")
trap 'rm -rf -- "$staging_dir"' EXIT
install -m 755 -- "$target_dir/$linux_target/debug/$app_name" "$staging_dir/$app_name"
install -m 644 -- "$windows_binary" "$staging_dir/$app_name.exe"
mv -fT -- "$staging_dir/$app_name.exe" "$output_dir/$app_name.exe"
mv -fT -- "$staging_dir/$app_name" "$output_dir/$app_name"

printf 'Debug executables:\n  %s\n  %s\n' "$output_dir/$app_name" "$output_dir/$app_name.exe"
