<#
.SYNOPSIS
    Automates ucli releases: checks previous version/tag, runs fmt/clippy/test, builds release binaries,
    updates CHANGELOG.md, commits & tags v<version>, and optionally pushes & publishes a GitHub Release.
.PARAMETER Bump
    Semver bump kind: patch, minor, or major. Ignored if -Version is provided.
.PARAMETER Version
    Explicit target semver (e.g. 0.3.0).
.PARAMETER OutputDir
    Output directory for release ZIP and SHA256. Defaults to "<repo>\dist".
.PARAMETER Push
    Push the release commit and tag to origin.
.PARAMETER Publish
    Create a GitHub Release and upload assets via `gh release create` (implies -Push).
.PARAMETER DryRun
    Validate checks, preview version bump and changelog, and build without modifying git/files.
.EXAMPLE
    .\release.ps1 -Bump patch -DryRun
.EXAMPLE
    .\release.ps1 -Bump minor -Push
.EXAMPLE
    .\release.ps1 -Version 0.3.0 -Publish
#>
[CmdletBinding()]
param(
    [ValidateSet("patch", "minor", "major")]
    [string]$Bump = "patch",

    [string]$Version = "",

    [string]$OutputDir = (Join-Path $PSScriptRoot "dist"),

    [switch]$Push,
    [switch]$Publish,
    [switch]$DryRun
)

$ErrorActionPreference = "Stop"
if ($Publish) { $Push = $true }

Push-Location $PSScriptRoot
try {
    $Manifest = Join-Path $PSScriptRoot "Cargo.toml"
    $CargoText = Get-Content -Path $Manifest -Raw

    if ($CargoText -notmatch '(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"') {
        throw "Could not parse semver version from $Manifest"
    }
    $OldMajor = [int]$Matches[1]
    $OldMinor = [int]$Matches[2]
    $OldPatch = [int]$Matches[3]
    $OldVersion = "$OldMajor.$OldMinor.$OldPatch"

    # Compute new version
    if (-not [string]::IsNullOrWhiteSpace($Version)) {
        $NewVersion = $Version.Trim().TrimStart("v")
        if ($NewVersion -notmatch '^\d+\.\d+\.\d+$') {
            throw "Invalid explicit -Version '$Version' (expected X.Y.Z)"
        }
    } else {
        switch ($Bump) {
            "major" { $NewVersion = "$($OldMajor + 1).0.0" }
            "minor" { $NewVersion = "$OldMajor.$($OldMinor + 1).0" }
            "patch" { $NewVersion = "$OldMajor.$OldMinor.$($OldPatch + 1)" }
        }
    }

    $Tag = "v$NewVersion"

    # Check previous tag in git (only call git describe if tags exist)
    $AllTags = @(& git tag -l)
    if ($AllTags.Count -gt 0) {
        $PrevTag = (& git describe --tags --abbrev=0).Trim()
        $CommitRange = "$PrevTag..HEAD"
    } else {
        $PrevTag = ""
        $CommitRange = "HEAD"
    }

    $ExistingTag = (& git tag -l $Tag)
    if (-not [string]::IsNullOrWhiteSpace($ExistingTag)) {
        throw "Git tag '$Tag' already exists."
    }

    if (-not $DryRun) {
        $Dirty = (& git status --porcelain)
        if (-not [string]::IsNullOrWhiteSpace($Dirty)) {
            throw "Working tree is not clean. Commit or stash changes before releasing.`n$Dirty"
        }
    }

    Write-Host "==> Release Plan" -ForegroundColor Cyan
    Write-Host "  Current version : $OldVersion"
    Write-Host "  Previous tag    : $(if ($PrevTag) { $PrevTag } else { '(none)' })"
    Write-Host "  New version     : $NewVersion ($Tag)"

    # Gather changelog commits
    $Commits = @(& git log $CommitRange --pretty=format:"- %s (%h)" --no-merges)
    if (-not $Commits -or $Commits.Count -eq 0) {
        $Commits = @("- Maintenance release $Tag")
    }
    $DateStr = (Get-Date).ToString("yyyy-MM-dd")
    $ChangelogSection = "## [$Tag] - $DateStr`r`n`r`n" + ($Commits -join "`r`n") + "`r`n"

    Write-Host ""
    Write-Host "==> Generated Changelog Entry:" -ForegroundColor Cyan
    Write-Host $ChangelogSection

    # Quality gates: fmt, clippy, test
    Write-Host "==> Running fmt, clippy, and tests..." -ForegroundColor Cyan
    & cargo fmt --manifest-path $Manifest -- --check
    if ($LASTEXITCODE -ne 0) { throw "cargo fmt --check failed" }

    & cargo clippy --manifest-path $Manifest --all-targets -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw "cargo clippy failed" }

    & cargo test --manifest-path $Manifest
    if ($LASTEXITCODE -ne 0) { throw "cargo test failed" }

    if ($DryRun) {
        Write-Host ""
        Write-Host "[DryRun] Skipping Cargo.toml bump, CHANGELOG.md update, build archive, and git tag." -ForegroundColor Yellow
        return
    }

    # Update Cargo.toml version
    $UpdatedCargo = [Regex]::Replace($CargoText, '(?m)^(version\s*=\s*")\d+\.\d+\.\d+(")', "`${1}$NewVersion`${2}", 1)
    Set-Content -Path $Manifest -Value $UpdatedCargo -Encoding UTF8 -NoNewline

    # Prepend to CHANGELOG.md
    $ChangelogPath = Join-Path $PSScriptRoot "CHANGELOG.md"
    if (Test-Path $ChangelogPath) {
        $ExistingChangelog = Get-Content -Path $ChangelogPath -Raw
        if ($ExistingChangelog -match '(?s)^(# Changelog\r?\n\r?\n)(.*)$') {
            $NewChangelog = $Matches[1] + $ChangelogSection + "`r`n" + $Matches[2]
        } else {
            $NewChangelog = "# Changelog`r`n`r`n" + $ChangelogSection + "`r`n" + $ExistingChangelog
        }
    } else {
        $NewChangelog = "# Changelog`r`n`r`n" + $ChangelogSection
    }
    Set-Content -Path $ChangelogPath -Value $NewChangelog -Encoding UTF8 -NoNewline

    # Build release binaries (also updates Cargo.lock)
    Write-Host "==> Building release binaries..." -ForegroundColor Cyan
    & cargo build --release --manifest-path $Manifest --bins
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }

    # Package ZIP + SHA256
    New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null
    $ZipPath = Join-Path $OutputDir "ucli-windows-x86_64.zip"
    $ShaPath = "$ZipPath.sha256"
    if (Test-Path $ZipPath) { Remove-Item -Path $ZipPath -Force }
    if (Test-Path $ShaPath) { Remove-Item -Path $ShaPath -Force }

    $TargetDir = Join-Path $PSScriptRoot "target\release"
    $UcliExe = Join-Path $TargetDir "ucli.exe"
    $UeExe = Join-Path $TargetDir "ue.exe"
    Compress-Archive -Path $UcliExe, $UeExe -DestinationPath $ZipPath -Force

    $Hash = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    Set-Content -Path $ShaPath -Value "$Hash  ucli-windows-x86_64.zip" -Encoding ASCII -NoNewline

    Write-Host "  Archive : $ZipPath" -ForegroundColor Green
    Write-Host "  SHA256  : $Hash" -ForegroundColor DarkGray

    # Commit and tag
    & git add Cargo.toml Cargo.lock CHANGELOG.md
    & git commit -m "Release $Tag"
    if ($LASTEXITCODE -ne 0) { throw "git commit failed" }

    & git tag -a $Tag -m "Release $Tag"
    if ($LASTEXITCODE -ne 0) { throw "git tag failed" }
    Write-Host "Created git commit and tag $Tag." -ForegroundColor Green

    if ($Push) {
        & git push origin HEAD
        if ($LASTEXITCODE -ne 0) { throw "git push HEAD failed" }
        & git push origin $Tag
        if ($LASTEXITCODE -ne 0) { throw "git push $Tag failed" }
        Write-Host "Pushed commit and tag $Tag to origin." -ForegroundColor Green
    }

    if ($Publish) {
        if (-not (Get-Command gh -ErrorAction SilentlyContinue)) {
            Write-Warning "GitHub CLI (gh) not found; tag $Tag was pushed so GitHub Actions release.yml can publish the release."
        } else {
            & gh release create $Tag $ZipPath $ShaPath --title $Tag --notes $ChangelogSection
            if ($LASTEXITCODE -ne 0) { throw "gh release create failed" }
            Write-Host "Published GitHub Release $Tag!" -ForegroundColor Green
        }
    }
}
finally {
    Pop-Location
}
