@echo off
setlocal DisableDelayedExpansion

pushd "%~dp0.." || exit /b 1

where.exe cargo.exe >nul 2>&1 || (
    >&2 echo Cargo was not found. Install Rust for Windows with rustup.
    goto :failed
)
wsl.exe --exec true >nul 2>&1 || (
    >&2 echo WSL is unavailable. Install an x86-64 Linux distribution with wsl --install.
    goto :failed
)

set "app_name=altium-project-configurator"
set "windows_target=x86_64-pc-windows-msvc"
set "windows_target_dir=src-tauri/target/windows-native"

rem Keep native MSVC build files separate from the Linux-hosted Cargo cache used in WSL.
echo Building the Windows debug executable...
cargo.exe build --manifest-path src-tauri/Cargo.toml --target-dir "%windows_target_dir%" ^
    --locked --profile dev --bin "%app_name%" --features custom-protocol --target "%windows_target%"
if errorlevel 1 goto :failed

rem WSL inherits the repository working directory. The Linux script publishes both executables together.
wsl.exe --exec bash ./scripts/build-linux.sh --windows-exe "%windows_target_dir%/%windows_target%/debug/%app_name%.exe"
if errorlevel 1 goto :failed

popd
exit /b 0

:failed
popd
exit /b 1
