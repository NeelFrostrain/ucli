<#
.SYNOPSIS
    Uninstalls ucli.exe and ue.exe, removes InstallDir from User PATH, and cleans PowerShell completions.
#>
[CmdletBinding()]
param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "ucli\bin"),
    [switch]$PurgeConfig
)

$ErrorActionPreference = "Stop"

foreach ($Exe in @("ucli.exe", "ue.exe")) {
    $Target = Join-Path $InstallDir $Exe
    if (Test-Path $Target) {
        Remove-Item -Path $Target -Force
        Write-Host "Removed $Target" -ForegroundColor Yellow
    }
}

if ((Test-Path $InstallDir) -and ((Get-ChildItem -Path $InstallDir -Force | Measure-Object).Count -eq 0)) {
    Remove-Item -Path $InstallDir -Force
}

$NormalizedTarget = $InstallDir.TrimEnd("\")
$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($UserPath) {
    $Filtered = ($UserPath -split ";") | Where-Object {
        -not [string]::IsNullOrWhiteSpace($_) -and
        -not $_.TrimEnd("\").Equals($NormalizedTarget, [System.StringComparison]::OrdinalIgnoreCase)
    }
    [Environment]::SetEnvironmentVariable("Path", ($Filtered -join ";"), "User")
    Write-Host "Removed $NormalizedTarget from User PATH." -ForegroundColor Green
}

if (Test-Path $PROFILE) {
    $StartMarker = "# >>> ucli completions >>>"
    $EndMarker = "# <<< ucli completions <<<"
    $ProfileText = Get-Content -Path $PROFILE -Raw -ErrorAction SilentlyContinue
    if ($ProfileText) {
        $Pattern = "(?s)\r?\n?" + [Regex]::Escape($StartMarker) + ".*?" + [Regex]::Escape($EndMarker) + "\r?\n?"
        $Cleaned = [Regex]::Replace($ProfileText, $Pattern, "")
        Set-Content -Path $PROFILE -Value $Cleaned -Encoding UTF8
        Write-Host "Removed completion block from $PROFILE" -ForegroundColor Green
    }
}

if ($PurgeConfig) {
    $CfgDir = Join-Path $env:APPDATA "ucli"
    if (Test-Path $CfgDir) {
        Remove-Item -Path $CfgDir -Recurse -Force
        Write-Host "Removed config & state directory $CfgDir" -ForegroundColor Yellow
    }
}

Write-Host "Uninstall complete." -ForegroundColor Green
