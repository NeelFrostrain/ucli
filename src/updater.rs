// Copyright (c) 2026 NeelFrostrain. All rights reserved.

use crate::settings::UserConfig;
use console::style;
use dialoguer::Confirm;
use semver::Version;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use zip::ZipArchive;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone)]
pub struct UpdateOptions {
    pub check_only: bool,
    pub repo: Option<String>,
    pub save_repo: bool,
    pub from_source: Option<PathBuf>,
    pub yes: bool,
    pub json_mode: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateOutcome {
    pub current_version: String,
    pub latest_version: String,
    pub updated: bool,
    pub source: String,
    pub install_dir: PathBuf,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct UpdateCache {
    last_checked_unix: u64,
    latest_version: Option<String>,
}

impl UpdateCache {
    fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("ucli").join("update-check.toml"))
    }

    fn save(&self) {
        if let Some(p) = Self::path() {
            if let Some(parent) = p.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(raw) = toml::to_string_pretty(self) {
                let _ = fs::write(p, raw);
            }
        }
    }
}

pub fn is_newer_version(current: &str, candidate_tag: &str) -> Result<bool, String> {
    let cur = Version::parse(current.trim().trim_start_matches('v'))
        .map_err(|e| format!("Invalid current semver '{current}': {e}"))?;
    let cand_str = candidate_tag.trim().trim_start_matches('v');
    let cand = Version::parse(cand_str)
        .map_err(|e| format!("Invalid release tag semver '{candidate_tag}': {e}"))?;
    Ok(cand > cur)
}

pub fn run_update(
    opts: &UpdateOptions,
    user_cfg: &mut UserConfig,
) -> Result<UpdateOutcome, String> {
    let current_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let install_dir = current_exe
        .parent()
        .ok_or_else(|| "Could not determine current executable directory".to_string())?
        .to_path_buf();

    if let Some(ref src) = opts.from_source {
        return update_from_source(src, &current_exe, &install_dir, opts.json_mode);
    }

    let repo = opts
        .repo
        .clone()
        .or_else(|| user_cfg.update_repo.clone())
        .ok_or_else(|| {
            "No GitHub repository configured for remote updates.\n\
             Pass `--repo <owner/repo>` (add `--save-repo` to remember it), or pass `--from-source <path>` to rebuild from a local checkout."
                .to_string()
        })?;

    if opts.save_repo {
        user_cfg.update_repo = Some(repo.clone());
        let _ = user_cfg.save();
    }

    if !opts.json_mode {
        println!(
            "{} Checking {} for updates (current: v{})...",
            style("▸").cyan().bold(),
            repo,
            CURRENT_VERSION
        );
    }

    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let release: GithubRelease = ureq::get(&url)
        .set("User-Agent", &format!("ucli/{CURRENT_VERSION}"))
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("Failed to query GitHub Releases ({url}): {e}"))?
        .into_json()
        .map_err(|e| format!("Failed to parse GitHub Release JSON: {e}"))?;

    let latest_clean = release.tag_name.trim().trim_start_matches('v').to_string();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    UpdateCache {
        last_checked_unix: now,
        latest_version: Some(latest_clean.clone()),
    }
    .save();

    let newer = is_newer_version(CURRENT_VERSION, &release.tag_name)?;
    if !newer {
        if !opts.json_mode {
            println!(
                "{} Already up to date (v{}).",
                style("✓").green().bold(),
                CURRENT_VERSION
            );
        }
        return Ok(UpdateOutcome {
            current_version: CURRENT_VERSION.into(),
            latest_version: latest_clean,
            updated: false,
            source: format!("github:{repo}"),
            install_dir,
        });
    }

    if opts.check_only {
        if !opts.json_mode {
            println!(
                "{} Update available: v{} -> v{}\n  Run `ucli update` to install.",
                style("!").yellow().bold(),
                CURRENT_VERSION,
                latest_clean
            );
        }
        return Ok(UpdateOutcome {
            current_version: CURRENT_VERSION.into(),
            latest_version: latest_clean,
            updated: false,
            source: format!("github:{repo}"),
            install_dir,
        });
    }

    if !opts.yes && !opts.json_mode {
        let proceed = Confirm::new()
            .with_prompt(format!(
                "Download and install v{} -> v{} into '{}'?",
                CURRENT_VERSION,
                latest_clean,
                install_dir.display()
            ))
            .default(true)
            .interact()
            .map_err(|e| e.to_string())?;
        if !proceed {
            return Ok(UpdateOutcome {
                current_version: CURRENT_VERSION.into(),
                latest_version: latest_clean,
                updated: false,
                source: format!("github:{repo}"),
                install_dir,
            });
        }
    }

    let asset = pick_platform_asset(&release.assets).ok_or_else(|| {
        format!(
            "No matching archive asset found in release '{}' for this platform.",
            release.tag_name
        )
    })?;

    if !opts.json_mode {
        println!("  {} Downloading {}...", style("↓").cyan(), asset.name);
    }

    let tmp_dir = std::env::temp_dir().join(format!("ucli-update-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;

    let zip_path = tmp_dir.join(&asset.name);
    {
        let resp = ureq::get(&asset.browser_download_url)
            .set("User-Agent", &format!("ucli/{CURRENT_VERSION}"))
            .call()
            .map_err(|e| format!("Failed to download '{}': {e}", asset.browser_download_url))?;
        let mut reader = resp.into_reader();
        let mut out_file = File::create(&zip_path).map_err(|e| e.to_string())?;
        io::copy(&mut reader, &mut out_file).map_err(|e| e.to_string())?;
    }

    extract_and_replace_binaries(&zip_path, &tmp_dir, &current_exe, &install_dir)?;
    let _ = fs::remove_dir_all(&tmp_dir);

    if !opts.json_mode {
        println!(
            "{} Updated ucli & ue to v{} in {}",
            style("✓").green().bold(),
            latest_clean,
            install_dir.display()
        );
    }

    Ok(UpdateOutcome {
        current_version: CURRENT_VERSION.into(),
        latest_version: latest_clean,
        updated: true,
        source: format!("github:{repo}"),
        install_dir,
    })
}

fn pick_platform_asset(assets: &[GithubAsset]) -> Option<&GithubAsset> {
    let target_os = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    assets.iter().find(|a| {
        let nl = a.name.to_ascii_lowercase();
        nl.ends_with(".zip") && nl.contains(target_os)
    })
}

fn extract_and_replace_binaries(
    zip_path: &Path,
    tmp_dir: &Path,
    current_exe: &Path,
    install_dir: &Path,
) -> Result<(), String> {
    let file = File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|e| e.to_string())?;

    let mut extracted = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let Some(fname) = Path::new(entry.name())
            .file_name()
            .map(|s| s.to_os_string())
        else {
            continue;
        };
        let fname_str = fname.to_string_lossy();
        if matches!(fname_str.as_ref(), "ucli.exe" | "ue.exe" | "ucli" | "ue") {
            let dest = tmp_dir.join(&fname);
            let mut out = File::create(&dest).map_err(|e| e.to_string())?;
            io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            extracted.push((fname_str.to_string(), dest));
        }
    }

    if extracted.is_empty() {
        return Err("Downloaded archive did not contain ucli or ue binaries".into());
    }

    install_binary_pair(&extracted, current_exe, install_dir)
}

fn update_from_source(
    source_dir: &Path,
    current_exe: &Path,
    install_dir: &Path,
    json_mode: bool,
) -> Result<UpdateOutcome, String> {
    let manifest = if source_dir.is_file() {
        source_dir.to_path_buf()
    } else {
        source_dir.join("Cargo.toml")
    };
    if !manifest.is_file() {
        return Err(format!("Cargo.toml not found at '{}'", manifest.display()));
    }

    if !json_mode {
        println!(
            "{} Building release binaries from '{}'...",
            style("▸").cyan().bold(),
            manifest.display()
        );
    }

    let status = Command::new("cargo")
        .arg("build")
        .arg("--release")
        .arg("--manifest-path")
        .arg(&manifest)
        .arg("--bins")
        .status()
        .map_err(|e| format!("Failed to run cargo: {e}"))?;

    if !status.success() {
        return Err(format!("cargo build --release failed with status {status}"));
    }

    let target_release = manifest
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("target")
        .join("release");

    let ext = if cfg!(target_os = "windows") {
        ".exe"
    } else {
        ""
    };
    let ucli_bin = target_release.join(format!("ucli{ext}"));
    let ue_bin = target_release.join(format!("ue{ext}"));
    let pairs = vec![
        (format!("ucli{ext}"), ucli_bin),
        (format!("ue{ext}"), ue_bin),
    ];

    install_binary_pair(&pairs, current_exe, install_dir)?;

    if !json_mode {
        println!(
            "{} Updated ucli & ue from source into {}",
            style("✓").green().bold(),
            install_dir.display()
        );
    }

    Ok(UpdateOutcome {
        current_version: CURRENT_VERSION.into(),
        latest_version: CURRENT_VERSION.into(),
        updated: true,
        source: format!("source:{}", manifest.display()),
        install_dir: install_dir.to_path_buf(),
    })
}

fn install_binary_pair(
    binaries: &[(String, PathBuf)],
    current_exe: &Path,
    install_dir: &Path,
) -> Result<(), String> {
    let current_name = current_exe
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();

    for (name, new_path) in binaries {
        if !new_path.is_file() {
            continue;
        }
        if name.eq_ignore_ascii_case(&current_name) {
            self_replace::self_replace(new_path)
                .map_err(|e| format!("Failed to self-replace '{name}': {e}"))?;
        } else {
            let dest = install_dir.join(name);
            fs::copy(new_path, &dest)
                .map_err(|e| format!("Failed to update '{}': {e}", dest.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix() {
        assert!(is_newer_version("0.2.0", "v0.3.0").unwrap());
        assert!(is_newer_version("0.2.0", "0.2.1").unwrap());
        assert!(!is_newer_version("0.2.0", "v0.2.0").unwrap());
        assert!(!is_newer_version("0.3.0", "v0.2.9").unwrap());
    }
}
