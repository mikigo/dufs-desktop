@echo off
REM Build with the envxx Rust toolchain.
REM
REM The GNU target's dlltool needs a short path as its temp prefix; the
REM target-dir in .cargo/config.toml keeps it short (see that file).
REM
REM The envxx bundle ships a link-only x86_64-w64-mingw32-gcc and a dlltool
REM that shells out to `as`, but no `as.exe`. Cargo needs dlltool to build
REM the raw-dylib import libraries for windows-sys, so a machine without
REM binutils fails with "dlltool ... CreateProcess". If your envxx install
REM has the same gap, put a MinGW binutils (as.exe + dlltool.exe + the zlib
REM runtime they load) on PATH before running this script.
setlocal
set RUST_DIR=%USERPROFILE%\.envxx\runtime\rust\1.100.1
if not exist "%RUST_DIR%\bin\cargo.exe" (
  echo Rust 1.100.1 not found under %RUST_DIR%
  echo Run: envxx sync
  exit /b 1
)
set PATH=%RUST_DIR%\bin;%RUST_DIR%\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained;%PATH%
cargo %*
