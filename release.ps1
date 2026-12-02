<#
.SYNOPSIS
    Builds release binaries and creates ucli-windows-x86_64.zip for GitHub Releases / ucli update.
#>
[CmdletBinding()]
param(
    [string]$OutputDir = (Join-Path $PSScriptRoot "dist")
)

$ErrorActionPreference = "Stop"

$Manifest = Join-Path $PSScriptRoot "Cargo.toml"
& cargo build --release --manifest-path $Manifest --bins
if ($LASTEXITCODE -ne 0) {
    throw "cargo build --release failed with exit code $LASTEXITCODE"
}

New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null
$ZipPath = Join-Path $OutputDir "ucli-windows-x86_64.zip"
if (Test-Path $ZipPath) {
    Remove-Item -Path $ZipPath -Force
}

$TargetDir = Join-Path $PSScriptRoot "target\release"
$UcliExe = Join-Path $TargetDir "ucli.exe"
$UeExe = Join-Path $TargetDir "ue.exe"
Compress-Archive -Path $UcliExe, $UeExe -DestinationPath $ZipPath -Force

Write-Host "Created release archive: $ZipPath" -ForegroundColor Green
