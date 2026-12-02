// Copyright (c) 2026 NeelFrostrain. All rights reserved.

use crate::config::{LaunchConfig, Rhi};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Per-user configuration stored at `%APPDATA%\ucli\config.toml` (or XDG config dir).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UserConfig {
    #[serde(default)]
    pub default_engine: Option<String>,
    #[serde(default)]
    pub update_repo: Option<String>,
    #[serde(default)]
    pub search_roots: Vec<PathBuf>,
    #[serde(default)]
    pub engines: BTreeMap<String, PathBuf>,
    #[serde(default)]
    pub projects: BTreeMap<String, PathBuf>,
}

impl UserConfig {
    pub fn config_path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("ucli").join("config.toml"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::default();
        };
        toml::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) -> Result<PathBuf, String> {
        let path = Self::config_path()
            .ok_or_else(|| "Could not determine user config directory".to_string())?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create config dir '{}': {e}", parent.display()))?;
        }
        let content = toml::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize user config: {e}"))?;
        fs::write(&path, content)
            .map_err(|e| format!("Failed to write config '{}': {e}", path.display()))?;
        Ok(path)
    }
}

/// Project-local configuration stored at `<ProjectDir>\.ucli.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectConfig {
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub default_preset: Option<String>,
    #[serde(default)]
    pub profiles: BTreeMap<String, LaunchConfig>,
    #[serde(default)]
    pub workflows: BTreeMap<String, WorkflowDef>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkflowDef {
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub steps: Vec<WorkflowStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum WorkflowStep {
    Compile {
        #[serde(default)]
        target: Option<String>,
        #[serde(default)]
        config: Option<String>,
        #[serde(default)]
        platform: Option<String>,
        #[serde(default)]
        warnings_as_errors: bool,
    },
    Test {
        filter: String,
        #[serde(default)]
        timeout_secs: Option<u64>,
    },
    Cook {
        #[serde(default)]
        platform: Option<String>,
        #[serde(default)]
        config: Option<String>,
    },
    Package {
        #[serde(default)]
        platform: Option<String>,
        #[serde(default)]
        config: Option<String>,
        #[serde(default)]
        output: Option<PathBuf>,
    },
    PluginPackage {
        path: PathBuf,
        #[serde(default)]
        output: Option<PathBuf>,
    },
    Commandlet {
        name: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        timeout_secs: Option<u64>,
    },
}

impl ProjectConfig {
    pub fn load_for_project(project_dir: &Path) -> Result<(Option<PathBuf>, Self), String> {
        let path = project_dir.join(".ucli.toml");
        if !path.is_file() {
            return Ok((None, Self::default()));
        }
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("Failed to read '{}': {e}", path.display()))?;
        let parsed: Self = toml::from_str(&raw)
            .map_err(|e| format!("Failed to parse '{}': {e}", path.display()))?;
        Ok((Some(path), parsed))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastLaunchChoice {
    pub preset: String,
    #[serde(default)]
    pub build: bool,
    #[serde(default)]
    pub clean: bool,
    #[serde(default)]
    pub rhi: Rhi,
}

impl LastLaunchChoice {
    pub fn summary(&self) -> String {
        let mode = if self.clean {
            "Clean Build & Open"
        } else if self.build {
            "Build & Open"
        } else {
            "Open"
        };
        if self.rhi != Rhi::Default {
            format!("{mode} · {} · rhi={}", self.preset, self.rhi)
        } else {
            format!("{mode} · {}", self.preset)
        }
    }
}

/// Persisted per-project last launch choices stored at `%APPDATA%\ucli\state.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LaunchHistory {
    #[serde(default)]
    pub projects: BTreeMap<String, LastLaunchChoice>,
}

impl LaunchHistory {
    pub fn state_path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("ucli").join("state.toml"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::state_path() else {
            return Self::default();
        };
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::default();
        };
        toml::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(path) = Self::state_path() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create state dir '{}': {e}", parent.display()))?;
        }
        let content = toml::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize launch history: {e}"))?;
        fs::write(&path, content)
            .map_err(|e| format!("Failed to write state '{}': {e}", path.display()))?;
        Ok(())
    }

    pub fn get(&self, project_path: &Path) -> Option<&LastLaunchChoice> {
        let key = project_key(project_path);
        self.projects.get(&key)
    }

    pub fn set(&mut self, project_path: &Path, choice: LastLaunchChoice) {
        let key = project_key(project_path);
        self.projects.insert(key, choice);
    }
}

fn project_key(project_path: &Path) -> String {
    if cfg!(target_os = "windows") {
        project_path.to_string_lossy().to_ascii_lowercase()
    } else {
        project_path.to_string_lossy().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_launch_choice_roundtrip_and_summary() {
        let mut hist = LaunchHistory::default();
        let p = Path::new(r"C:\Proj\MyGame.uproject");
        hist.set(
            p,
            LastLaunchChoice {
                preset: "low".into(),
                build: false,
                clean: true,
                rhi: Rhi::Dx12,
            },
        );
        let toml_str = toml::to_string_pretty(&hist).unwrap();
        let parsed: LaunchHistory = toml::from_str(&toml_str).unwrap();
        let got = parsed.get(p).unwrap();
        assert_eq!(got.preset, "low");
        assert!(got.clean);
        assert_eq!(got.rhi, Rhi::Dx12);
        assert_eq!(got.summary(), "Clean Build & Open · low · rhi=dx12");
    }
}
