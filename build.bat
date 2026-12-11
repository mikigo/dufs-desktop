@echo off
REM Build with the envxx Rust toolchain.
REM
REM The GNU target's dlltool needs a short path as its temp prefix; the
REM target-dir in .cargo/config.toml keeps it short (see that file).
setlocal
set RUST_DIR=%USERPROFILE%\.envxx\runtime\rust\1.100.1
if not exist "%RUST_DIR%\bin\cargo.exe" (
  echo Rust 1.100.1 not found under %RUST_DIR%
  echo Run: envxx sync
  exit /b 1
)
set PATH=%RUST_DIR%\bin;%RUST_DIR%\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained;%PATH%
cargo %*
