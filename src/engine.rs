// Copyright (c) 2026 NeelFrostrain. All rights reserved.

use crate::settings::UserConfig;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct BuildVersionFile {
    #[serde(default)]
    pub major_version: u32,
    #[serde(default)]
    pub minor_version: u32,
    #[serde(default)]
    pub patch_version: u32,
    #[serde(default)]
    pub changelist: u32,
    #[serde(default)]
    pub is_licensee_version: u32,
    #[serde(default)]
    pub branch_name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EngineCapabilities {
    pub can_launch: bool,
    pub can_compile: bool,
    pub can_package: bool,
    pub editor_exe: Option<PathBuf>,
    pub editor_cmd_exe: Option<PathBuf>,
    pub build_bat: Option<PathBuf>,
    pub run_uat_bat: Option<PathBuf>,
    pub generate_project_files_bat: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnrealInstallation {
    pub version: String,
    pub patch_version: Option<u32>,
    pub changelist: Option<u32>,
    pub branch_name: Option<String>,
    pub path: PathBuf,
    pub aliases: Vec<String>,
    pub launcher_id: Option<String>,
    pub guids: Vec<String>,
    pub sources: Vec<String>,
    pub capabilities: EngineCapabilities,
    pub is_stale: bool,
}

pub fn probe_capabilities(engine_dir: &Path) -> EngineCapabilities {
    let editor_candidates: &[&str] = if cfg!(target_os = "windows") {
        &[
            "Engine/Binaries/Win64/UnrealEditor.exe",
            "Engine/Binaries/Win64/UE4Editor.exe",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "Engine/Binaries/Mac/UnrealEditor.app/Contents/MacOS/UnrealEditor",
            "Engine/Binaries/Mac/UE4Editor.app/Contents/MacOS/UE4Editor",
        ]
    } else {
        &[
            "Engine/Binaries/Linux/UnrealEditor",
            "Engine/Binaries/Linux/UE4Editor",
        ]
    };

    let cmd_candidates: &[&str] = if cfg!(target_os = "windows") {
        &[
            "Engine/Binaries/Win64/UnrealEditor-Cmd.exe",
            "Engine/Binaries/Win64/UE4Editor-Cmd.exe",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "Engine/Binaries/Mac/UnrealEditor-Cmd",
            "Engine/Binaries/Mac/UE4Editor-Cmd",
        ]
    } else {
        &[
            "Engine/Binaries/Linux/UnrealEditor-Cmd",
            "Engine/Binaries/Linux/UE4Editor-Cmd",
        ]
    };

    let build_rel = if cfg!(target_os = "windows") {
        "Engine/Build/BatchFiles/Build.bat"
    } else if cfg!(target_os = "macos") {
        "Engine/Build/BatchFiles/Mac/Build.sh"
    } else {
        "Engine/Build/BatchFiles/Linux/Build.sh"
    };

    let uat_rel = if cfg!(target_os = "windows") {
        "Engine/Build/BatchFiles/RunUAT.bat"
    } else {
        "Engine/Build/BatchFiles/RunUAT.sh"
    };

    let gpf_rel = if cfg!(target_os = "windows") {
        "Engine/Build/BatchFiles/GenerateProjectFiles.bat"
    } else if cfg!(target_os = "macos") {
        "Engine/Build/BatchFiles/Mac/GenerateProjectFiles.sh"
    } else {
        "Engine/Build/BatchFiles/Linux/GenerateProjectFiles.sh"
    };

    let first_file = |rels: &[&str]| -> Option<PathBuf> {
        rels.iter()
            .map(|r| engine_dir.join(r))
            .find(|p| p.is_file())
    };

    let editor_exe = first_file(editor_candidates);
    let editor_cmd_exe = first_file(cmd_candidates);
    let build_bat = Some(engine_dir.join(build_rel)).filter(|p| p.is_file());
    let run_uat_bat = Some(engine_dir.join(uat_rel)).filter(|p| p.is_file());
    let generate_project_files_bat = Some(engine_dir.join(gpf_rel)).filter(|p| p.is_file());

    EngineCapabilities {
        can_launch: editor_exe.is_some(),
        can_compile: build_bat.is_some(),
        can_package: run_uat_bat.is_some(),
        editor_exe,
        editor_cmd_exe,
        build_bat,
        run_uat_bat,
        generate_project_files_bat,
    }
}

pub fn read_build_version(engine_dir: &Path) -> Option<BuildVersionFile> {
    let p = engine_dir.join("Engine/Build/Build.version");
    let raw = fs::read_to_string(p).ok()?;
    serde_json::from_str(&raw).ok()
}

fn is_guid_like(s: &str) -> bool {
    let trimmed = s.trim().trim_matches(|c| c == '{' || c == '}');
    trimmed.len() == 36 && trimmed.chars().filter(|&c| c == '-').count() == 4
}

pub fn clean_canonical(p: &Path) -> PathBuf {
    let c = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    #[cfg(target_os = "windows")]
    {
        let s = c.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(stripped);
        }
    }
    c
}

fn normalize_path_key(p: &Path) -> PathBuf {
    let c = clean_canonical(p);
    if cfg!(target_os = "windows") {
        PathBuf::from(c.to_string_lossy().to_ascii_lowercase())
    } else {
        c
    }
}

/// Discovers installed Unreal Engine versions, merging duplicate paths without losing
/// aliases, Launcher IDs, or custom GUIDs.
pub fn discover_engines(user_cfg: &UserConfig) -> Vec<UnrealInstallation> {
    let mut map: BTreeMap<PathBuf, UnrealInstallation> = BTreeMap::new();

    let mut register = |hint_version: Option<String>,
                        path: PathBuf,
                        alias: Option<String>,
                        launcher_id: Option<String>,
                        guid: Option<String>,
                        source: &str| {
        let key = normalize_path_key(&path);
        let build_ver = read_build_version(&path);
        let caps = probe_capabilities(&path);
        let exists = path.is_dir() && (build_ver.is_some() || caps.can_launch || caps.can_compile);

        let entry = map.entry(key).or_insert_with(|| {
            let version = build_ver
                .as_ref()
                .map(|b| format!("{}.{}", b.major_version, b.minor_version))
                .or(hint_version.clone())
                .unwrap_or_else(|| {
                    path.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "unknown".into())
                });

            UnrealInstallation {
                version,
                patch_version: build_ver.as_ref().map(|b| b.patch_version),
                changelist: build_ver.as_ref().map(|b| b.changelist),
                branch_name: build_ver
                    .as_ref()
                    .map(|b| b.branch_name.clone())
                    .filter(|s| !s.is_empty()),
                path: clean_canonical(&path),
                aliases: Vec::new(),
                launcher_id: None,
                guids: Vec::new(),
                sources: Vec::new(),
                capabilities: caps,
                is_stale: !exists,
            }
        });

        if let Some(a) = alias {
            if !entry.aliases.iter().any(|x| x.eq_ignore_ascii_case(&a)) {
                entry.aliases.push(a);
            }
        }
        if let Some(lid) = launcher_id {
            if entry.launcher_id.is_none() {
                entry.launcher_id = Some(lid);
            }
        }
        if let Some(g) = guid {
            if !entry.guids.iter().any(|x| x.eq_ignore_ascii_case(&g)) {
                entry.guids.push(g);
            }
        }
        if !entry.sources.iter().any(|s| s == source) {
            entry.sources.push(source.to_string());
        }
    };

    #[cfg(target_os = "windows")]
    {
        use winreg::enums::*;
        use winreg::RegKey;

        // 1. HKCU\SOFTWARE\Epic Games\Unreal Engine\Builds
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(builds) = hkcu.open_subkey(r"SOFTWARE\Epic Games\Unreal Engine\Builds") {
            for (name, val) in builds.enum_values().flatten() {
                let p = PathBuf::from(val.to_string().trim());
                if is_guid_like(&name) {
                    register(None, p, None, None, Some(name), "Registry (HKCU)");
                } else {
                    register(Some(name.clone()), p, None, None, None, "Registry (HKCU)");
                }
            }
        }

        // 2. HKLM\SOFTWARE\EpicGames\Unreal Engine\<version>\InstalledDirectory
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        if let Ok(ue_key) = hklm.open_subkey(r"SOFTWARE\EpicGames\Unreal Engine") {
            for sub_name in ue_key.enum_keys().flatten() {
                if let Ok(sub) = ue_key.open_subkey(&sub_name) {
                    if let Ok(dir) = sub.get_value::<String, _>("InstalledDirectory") {
                        register(
                            Some(sub_name),
                            PathBuf::from(dir.trim()),
                            None,
                            None,
                            None,
                            "Registry (HKLM)",
                        );
                    }
                }
            }
        }

        // 3. Epic Games Launcher LauncherInstalled.dat
        let launcher_dat =
            PathBuf::from(r"C:\ProgramData\Epic\UnrealEngineLauncher\LauncherInstalled.dat");
        if let Ok(content) = fs::read_to_string(&launcher_dat) {
            if let Ok(parsed) = serde_json::from_str::<LauncherInstalled>(&content) {
                for item in parsed.installation_list {
                    if let Some(ver) = item.app_name.strip_prefix("UE_") {
                        register(
                            Some(ver.to_string()),
                            PathBuf::from(item.install_location),
                            None,
                            Some(item.app_name),
                            None,
                            "LauncherInstalled.dat",
                        );
                    }
                }
            }
        }
    }

    // 4. Configurable search roots from user config
    for root in &user_cfg.search_roots {
        if root.join("Engine/Build/Build.version").is_file() {
            register(None, root.clone(), None, None, None, "Search Root");
        } else if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir()
                    && (p.join("Engine/Build/Build.version").is_file()
                        || probe_capabilities(&p).can_launch)
                {
                    let hint = p
                        .file_name()
                        .map(|n| n.to_string_lossy().trim_start_matches("UE_").to_string());
                    register(hint, p, None, None, None, "Search Root");
                }
            }
        }
    }

    // 5. Explicit user-added engines (`ucli engines add <alias> <path>`)
    for (alias, path) in &user_cfg.engines {
        register(
            None,
            path.clone(),
            Some(alias.clone()),
            None,
            None,
            "User Config",
        );
    }

    let mut list: Vec<UnrealInstallation> = map.into_values().collect();
    // Sort descending by version tuple, non-stale first
    list.sort_by(|a, b| {
        a.is_stale
            .cmp(&b.is_stale)
            .then_with(|| parse_ver_tuple(&b.version).cmp(&parse_ver_tuple(&a.version)))
            .then_with(|| a.path.cmp(&b.path))
    });
    list
}

fn parse_ver_tuple(v: &str) -> (u32, u32, u32, String) {
    let mut parts = v.split('.');
    let major = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    (major, minor, patch, v.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct LauncherInstalled {
    #[serde(default)]
    installation_list: Vec<LauncherInstallItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct LauncherInstallItem {
    app_name: String,
    install_location: String,
}
