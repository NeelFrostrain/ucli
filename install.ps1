<#
.SYNOPSIS
    Installs ucli.exe and ue.exe on Windows, configures User PATH, and sets up PowerShell completions.
.PARAMETER InstallDir
    Destination folder for ucli.exe and ue.exe. Defaults to "$env:LOCALAPPDATA\ucli\bin".
.PARAMETER Repo
    Optional GitHub repository ("owner/repo") to download the latest release ZIP instead of building locally.
.PARAMETER NoCompletions
    Skip adding PowerShell tab-completions to $PROFILE.
#>
[CmdletBinding()]
param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "ucli\bin"),
    [string]$Repo = "",
    [switch]$NoCompletions
)

$ErrorActionPreference = "Stop"

Write-Host "==> Installing ucli & ue to $InstallDir" -ForegroundColor Cyan
New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null

$Manifest = Join-Path $PSScriptRoot "Cargo.toml"

if (-not [string]::IsNullOrWhiteSpace($Repo)) {
    $ApiUrl = "https://api.github.com/repos/$Repo/releases/latest"
    Write-Host "Fetching latest release from $ApiUrl..." -ForegroundColor DarkGray
    $Release = Invoke-RestMethod -Uri $ApiUrl -Headers @{ "User-Agent" = "ucli-installer" }
    $Asset = $Release.assets | Where-Object { $_.name -match "windows" -and $_.name -match "\.zip$" } | Select-Object -First 1
    if (-not $Asset) {
        throw "No Windows .zip asset found in release $($Release.tag_name)."
    }

    $TmpZip = Join-Path $env:TEMP ("ucli_install_" + [Guid]::NewGuid().ToString("N") + ".zip")
    $TmpExtract = Join-Path $env:TEMP ("ucli_extract_" + [Guid]::NewGuid().ToString("N"))
    try {
        Write-Host "Downloading $($Asset.name)..." -ForegroundColor Cyan
        Invoke-WebRequest -Uri $Asset.browser_download_url -OutFile $TmpZip -UseBasicParsing
        Expand-Archive -Path $TmpZip -DestinationPath $TmpExtract -Force
        Get-ChildItem -Path $TmpExtract -Recurse -Include "ucli.exe","ue.exe" | ForEach-Object {
            Copy-Item -Path $_.FullName -Destination (Join-Path $InstallDir $_.Name) -Force
        }
    } finally {
        Remove-Item -Path $TmpZip -Force -ErrorAction SilentlyContinue
        Remove-Item -Path $TmpExtract -Recurse -Force -ErrorAction SilentlyContinue
    }
} elseif (Test-Path $Manifest) {
    Write-Host "Building release binaries from local Cargo manifest..." -ForegroundColor Cyan
    & cargo build --release --manifest-path $Manifest --bins
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build --release failed with exit code $LASTEXITCODE"
    }
    $TargetDir = Join-Path $PSScriptRoot "target\release"
    foreach ($Exe in @("ucli.exe", "ue.exe")) {
        $Src = Join-Path $TargetDir $Exe
        if (-not (Test-Path $Src)) {
            throw "Expected built binary not found: $Src"
        }
        Copy-Item -Path $Src -Destination (Join-Path $InstallDir $Exe) -Force
    }
} else {
    throw "Neither -Repo was specified nor local Cargo.toml found at $Manifest."
}

# Add InstallDir to User PATH idempotently
$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
$Segments = @()
if ($UserPath) {
    $Segments = $UserPath -split ";" | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
}
$NormalizedTarget = $InstallDir.TrimEnd("\")
$AlreadyInPath = $Segments | Where-Object { $_.TrimEnd("\").Equals($NormalizedTarget, [System.StringComparison]::OrdinalIgnoreCase) }
if (-not $AlreadyInPath) {
    $NewUserPath = (@($Segments) + @($NormalizedTarget)) -join ";"
    [Environment]::SetEnvironmentVariable("Path", $NewUserPath, "User")
    Write-Host "Added $NormalizedTarget to User PATH." -ForegroundColor Green
} else {
    Write-Host "$NormalizedTarget is already in User PATH." -ForegroundColor DarkGray
}

# Update current session PATH
if (-not (($env:Path -split ";") | Where-Object { $_.TrimEnd("\").Equals($NormalizedTarget, [System.StringComparison]::OrdinalIgnoreCase) })) {
    $env:Path = "$NormalizedTarget;$env:Path"
}

# Install PowerShell completions into $PROFILE
if (-not $NoCompletions) {
    $ProfileDir = Split-Path -Parent $PROFILE
    if (-not (Test-Path $ProfileDir)) {
        New-Item -ItemType Directory -Path $ProfileDir -Force | Out-Null
    }
    if (-not (Test-Path $PROFILE)) {
        New-Item -ItemType File -Path $PROFILE -Force | Out-Null
    }
    $StartMarker = "# >>> ucli completions >>>"
    $EndMarker = "# <<< ucli completions <<<"
    $ProfileText = Get-Content -Path $PROFILE -Raw -ErrorAction SilentlyContinue
    if (-not $ProfileText) { $ProfileText = "" }
    $Block = @"
$StartMarker
if (Get-Command ucli -ErrorAction SilentlyContinue) {
    ucli completions powershell | Out-String | Invoke-Expression
}
$EndMarker
"@
    $Pattern = "(?s)" + [Regex]::Escape($StartMarker) + ".*?" + [Regex]::Escape($EndMarker)
    if ($ProfileText -match $Pattern) {
        $Updated = [Regex]::Replace($ProfileText, $Pattern, $Block)
    } else {
        $Sep = if ($ProfileText.Length -gt 0 -and -not $ProfileText.EndsWith("`n")) { "`r`n" } else { "" }
        $Updated = $ProfileText + $Sep + $Block + "`r`n"
    }
    Set-Content -Path $PROFILE -Value $Updated -Encoding UTF8
    Write-Host "Installed PowerShell completions in $PROFILE" -ForegroundColor Green
}

$InstalledUcli = Join-Path $InstallDir "ucli.exe"
$Ver = & $InstalledUcli --version
Write-Host ""
Write-Host "Installed $Ver successfully!" -ForegroundColor Green
Write-Host "  Binaries: $InstallDir\ucli.exe, $InstallDir\ue.exe" -ForegroundColor DarkGray
Write-Host "  Update  : ucli update --from-source `"$PSScriptRoot`"  (or --repo <owner/repo>)" -ForegroundColor DarkGray
