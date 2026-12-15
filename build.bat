@echo off
REM Build helper.
REM
REM The envxx Rust bundle targets x86_64-pc-windows-gnu and ships dlltool but
REM no assembler. Every windows-sys crate is linked through dlltool, which
REM spawns `as` by name, so a missing assembler stops the build with
REM     error: error calling dlltool 'dlltool.exe': program not found
REM
REM The binutils live inside the toolchain itself (tools\binutils), so they
REM travel with the Rust install instead of being fetched into the project.
REM This script only puts that directory on PATH for the duration of the build;
REM nothing is downloaded and nothing outside the toolchain is touched.
REM
REM `target-dir` is still pinned in .cargo/config.toml to keep dlltool's temp
REM prefix short (see that file).
setlocal

if exist "%USERPROFILE%\.envxx\runtime\rust\1.100.1\tools\binutils\as.exe" goto havebinutils
echo binutils not found in the Rust toolchain (tools\binutils)
echo Install them there, or run cargo directly with an assembler on PATH.
exit /b 1

:havebinutils
set PATH=%USERPROFILE%\.envxx\runtime\rust\1.100.1\tools\binutils;%PATH%

cargo %*
