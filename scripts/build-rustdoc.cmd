@echo off
setlocal

rem Собирает документацию RustDoc с приватными элементами бинарного крейта.
pushd "%~dp0.." || exit /b 1

where.exe cargo.exe >nul 2>&1 || (
    >&2 echo Cargo was not found. Install Rust for Windows with rustup.
    goto :failed
)

set "open_docs="
if "%~1"=="" goto :build
if /i "%~1"=="--open" (
    set "open_docs=1"
    goto :build
)
>&2 echo Run build-rustdoc.cmd without arguments or with --open to open the documentation.
goto :failed

:build
set "manifest_path=src-tauri\Cargo.toml"
set "target_dir=src-tauri\target"
rem Cargo всегда пишет документацию в target-dir\doc. Собираем её в
rem стандартный target, а затем публикуем в отдельную папку docs в корне.
cargo.exe doc --locked --no-deps --document-private-items --manifest-path "%manifest_path%" --target-dir "%target_dir%"
if errorlevel 1 goto :failed

if exist "docs.new" rmdir /s /q "docs.new"
mkdir "docs.new"
xcopy "%target_dir%\doc\*" "docs.new\" /e /i /q /y >nul
if errorlevel 1 goto :failed
if exist "docs" rmdir /s /q "docs"
move "docs.new" "docs" >nul
if errorlevel 1 goto :failed

if defined open_docs start "" "docs\altium_project_configurator\index.html"
echo RustDoc: %CD%\docs\altium_project_configurator\index.html
popd
exit /b 0

:failed
if exist "docs.new" rmdir /s /q "docs.new"
popd
exit /b 1
