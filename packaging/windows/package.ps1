param(
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$Binary,
    [Parameter(Mandatory = $true)][string]$Arch,
    [Parameter(Mandatory = $true)][string]$OutDir
)

# Package the Windows build into a versioned zip.
#   arch: x86_64 | aarch64
$ErrorActionPreference = 'Stop'

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$stage = Join-Path ([System.IO.Path]::GetTempPath()) "dufs-desktop-$([guid]::NewGuid())"
New-Item -ItemType Directory -Force -Path $stage | Out-Null

try {
    Copy-Item $Binary (Join-Path $stage 'dufs-desktop.exe')
    Copy-Item 'README.md' (Join-Path $stage 'README.md')
    Copy-Item 'LICENSE' (Join-Path $stage 'LICENSE')

    $zip = Join-Path $OutDir "dufs-desktop-$Version-windows-$Arch.zip"
    if (Test-Path $zip) { Remove-Item $zip }
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip

    Write-Host "packaged: $zip ($([math]::Round((Get-Item $zip).Length / 1MB, 1)) MB)"
}
finally {
    Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
}
