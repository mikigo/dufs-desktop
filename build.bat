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

REM The binutils are MinGW builds: as.exe and dlltool.exe need libintl-8.dll,
REM libzstd.dll and libiconv-2.dll at runtime. Git for Windows ships them, so
REM add that directory too when it is present. Without it the tools fail with
REM 0xc000007b or "CreateProcess" instead of a useful message.
if exist "%ProgramFiles%\Git\ucrt64\bin\libintl-8.dll" set PATH=%ProgramFiles%\Git\ucrt64\bin;%PATH%

REM `build.bat --release` is a shorthand for `cargo build --release`; any
REM other arguments are passed through untouched (e.g. `build.bat test`).
set ARGS=%*
if "%ARGS:~0,1%"=="-" set ARGS=build %ARGS%
cargo %ARGS%
