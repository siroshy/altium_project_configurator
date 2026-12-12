@echo off
setlocal

pushd "%~dp0.." || exit /b 1

where cargo.exe >nul 2>&1
if errorlevel 1 (
    >&2 echo Cargo was not found. Install Rust with rustup.
    popd
    exit /b 1
)
cargo.exe tauri --version >nul 2>&1
if errorlevel 1 (
    >&2 echo Tauri CLI was not found. Run cargo install tauri-cli --version 2 --locked.
    popd
    exit /b 1
)

cargo.exe tauri build --bundles nsis -- --locked
set "build_status=%errorlevel%"
popd
exit /b %build_status%
