#!/usr/bin/env pwsh
# Ensure a MinGW assembler is available for Windows GNU builds.
#
# Why this exists
# ---------------
# rust-mingw (shipped by both rustup and envxx for x86_64-pc-windows-gnu)
# contains dlltool.exe but not as.exe. Every windows-sys crate uses
# `#[link(kind = "raw-dylib")]`, and rustc builds the import library by
# invoking dlltool, which in turn spawns `as` by name. With no assembler on
# PATH the build stops at:
#
#   error: error calling dlltool 'dlltool.exe': program not found
#
# This script downloads the MSYS2 ucrt64 binutils package into
# .envxx/toolchains/binutils and prints the directory to put on PATH.
#
# Usage:
#   ./scripts/setup-toolchain.ps1              # download if missing
#   ./scripts/setup-toolchain.ps1 -Force       # re-download
#   $env:PATH = "$(./scripts/setup-toolchain.ps1);$env:PATH"
param(
    [switch]$Force
)

$ErrorActionPreference = 'Stop'

$repo = Split-Path -Parent $PSScriptRoot
$dest = Join-Path $repo '.envxx/toolchains/binutils'
$marker = Join-Path $dest 'as.exe'

if ((Test-Path $marker) -and -not $Force) {
    Write-Output (Resolve-Path $dest).Path
    exit 0
}

if ($env:OS -ne 'Windows_NT') {
    # On Linux/macOS the host linker is used and no assembler shim is needed.
    exit 0
}

$base = 'https://repo.msys2.org/mingw/ucrt64'

# Package names change with every release, so read the directory listing
# rather than hard-coding a version that will 404 in a week. Names look like
#   mingw-w64-ucrt-x86_64-binutils-2.47-5-any.pkg.tar.zst
# and the version is the segment after the last '-' that precedes '-any'.
function Get-Latest([string]$name) {
    $html = (Invoke-WebRequest -UseBasicParsing "$base/").Content
    $versions = [regex]::Matches($html, "mingw-w64-ucrt-x86_64-$name-([0-9][^-]*(?:-[0-9]+)*)-any\.pkg\.tar\.zst") |
        ForEach-Object { $_.Groups[1].Value } |
        Sort-Object -Unique
    if (-not $versions) { throw "no package for $name in $base" }
    # Compare dotted numeric parts; MSYS2 orders by release number, and the
    # last dash-separated number is the package revision.
    $latest = $versions | Sort-Object {
        [version](($_.Split('-') | Select-Object -First 2) -join '.')
    } | Select-Object -Last 1
    "mingw-w64-ucrt-x86_64-$name-$latest-any.pkg.tar.zst"
}

# binutils links against the UCRT and zlib at runtime; the DLLs live in
# separate packages, so fetch both and merge them into one bin directory.
$packages = @(
    (Get-Latest 'binutils'),
    (Get-Latest 'zlib')
)

$work = Join-Path ([System.IO.Path]::GetTempPath()) "dufs-binutils-$([guid]::NewGuid())"
New-Item -ItemType Directory -Force -Path $work | Out-Null

try {
    $sevenZip = Get-Command 7z -ErrorAction SilentlyContinue
    if (-not $sevenZip) {
        $sevenZip = Get-Command "$env:ProgramFiles\7-Zip\7z.exe" -ErrorAction SilentlyContinue
    }
    if (-not $sevenZip) {
        throw "7-Zip is required to unpack .tar.zst (install 7-Zip or add 7z to PATH)"
    }

    foreach ($package in $packages) {
        $archive = Join-Path $work $package
        Write-Host "downloading $package"
        Invoke-WebRequest -UseBasicParsing "$base/$package" -OutFile $archive

        # 7-Zip unpacks the outer zstd layer, writing `<name>.pkg.tar`
        # (any.pkg.tar.zst minus the final .zst), then unpacks that tar.
        & $sevenZip.Source x -y "-o$work" $archive | Out-Null
        $inner = Join-Path $work ([System.IO.Path]::GetFileNameWithoutExtension($archive))
        & $sevenZip.Source x -y "-o$work" $inner | Out-Null
    }

    Remove-Item -Recurse -Force $dest -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force -Path $dest | Out-Null

    # Keep only the executables and the DLLs they load; headers and
    # libraries are of no use here.
    Copy-Item (Join-Path $work 'ucrt64/bin/*.exe') $dest
    Copy-Item (Join-Path $work 'ucrt64/bin/*.dll') $dest
}
finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}

if (-not (Test-Path $marker)) {
    throw "as.exe did not end up in $dest"
}
Write-Output (Resolve-Path $dest).Path
