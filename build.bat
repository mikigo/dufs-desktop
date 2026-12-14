@echo off
REM Build with the envxx Rust toolchain.
REM
REM The GNU target's dlltool needs a short path as its temp prefix; the
REM target-dir in .cargo/config.toml keeps it short (see that file).
REM
REM rust-mingw (what both rustup and envxx unpack for x86_64-pc-windows-gnu)
REM ships dlltool.exe but no as.exe, and cargo builds raw-dylib import
REM libraries through dlltool for every windows-sys crate. Without an
REM assembler on PATH the build stops at
REM     error: error calling dlltool 'dlltool.exe': program not found
REM scripts/setup-toolchain.ps1 downloads a MinGW binutils into
REM .envxx/toolchains/binutils; this script puts it on PATH when present.
setlocal
set RUST_DIR=%USERPROFILE%\.envxx\runtime\rust\1.100.1
if not exist "%RUST_DIR%\bin\cargo.exe" (
  echo Rust 1.100.1 not found under %RUST_DIR%
  echo Run: envxx sync
  exit /b 1
)
if not exist "%CD%\.envxx\toolchains\binutils\as.exe" (
  echo binutils missing; fetching it once with scripts\setup-toolchain.ps1
  powershell -NoProfile -ExecutionPolicy Bypass -File "%CD%\scripts\setup-toolchain.ps1"
  if not exist "%CD%\.envxx\toolchains\binutils\as.exe" (
    echo could not install binutils; set BINUTILS_DIR to a MinGW bin directory
    exit /b 1
  )
)
set PATH=%CD%\.envxx\toolchains\binutils;%RUST_DIR%\bin;%RUST_DIR%\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained;%PATH%
cargo %*
