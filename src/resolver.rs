// Copyright (c) 2026 NeelFrostrain. All rights reserved.

use crate::engine::{
    clean_canonical, discover_engines, probe_capabilities, read_build_version, UnrealInstallation,
};
use crate::settings::{ProjectConfig, UserConfig};
use dialoguer::Select;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetKind {
    Editor,
    Game,
    Client,
    Server,
    Program,
    Unknown,
}

impl std::fmt::Display for TargetKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TargetKind::Editor => write!(f, "Editor"),
            TargetKind::Game => write!(f, "Game"),
            TargetKind::Client => write!(f, "Client"),
            TargetKind::Server => write!(f, "Server"),
            TargetKind::Program => write!(f, "Program"),
            TargetKind::Unknown => write!(f, "Unknown"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectTarget {
    pub name: String,
    pub kind: TargetKind,
    pub file: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UProjectInfo {
    pub name: String,
    pub path: PathBuf,
    pub dir: PathBuf,
    pub engine_association: Option<String>,
    pub has_cpp_modules: bool,
    pub enabled_plugins: Vec<String>,
    pub targets: Vec<ProjectTarget>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedContext {
    pub project: UProjectInfo,
    pub project_config_path: Option<PathBuf>,
    #[serde(skip)]
    pub project_config: ProjectConfig,
    pub engine: UnrealInstallation,
    pub engine_reason: String,
}

pub fn find_uprojects_in_dir(dir: &Path) -> Vec<PathBuf> {
    let mut results = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("uproject") {
                results.push(p);
            }
        }
    }
    results.sort();
    results
}

/// Resolves a project from:
/// 1. Named alias in `user_cfg.projects`
/// 2. Explicit `.uproject` file or directory
/// 3. Nearest ancestor directory of `cwd` containing a `.uproject`
pub fn resolve_project(
    input: Option<&str>,
    user_cfg: &UserConfig,
    interactive: bool,
) -> Result<UProjectInfo, String> {
    let uproject_path = if let Some(spec) = input {
        // Check named project alias first
        if let Some(aliased) = user_cfg.projects.get(spec) {
            resolve_uproject_from_path(aliased, interactive)?
        } else {
            resolve_uproject_from_path(Path::new(spec), interactive)?
        }
    } else {
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        let mut cursor: Option<&Path> = Some(cwd.as_path());
        let mut found_dir: Option<Vec<PathBuf>> = None;
        while let Some(dir) = cursor {
            let list = find_uprojects_in_dir(dir);
            if !list.is_empty() {
                found_dir = Some(list);
                break;
            }
            cursor = dir.parent();
        }
        match found_dir {
            Some(list) => pick_from_candidates(&list, interactive)?,
            None => {
                return Err(
                    "No .uproject found in current directory or any parent directory. Pass a .uproject path or register an alias."
                        .into(),
                );
            }
        }
    };

    load_uproject_info(&uproject_path)
}

fn resolve_uproject_from_path(p: &Path, interactive: bool) -> Result<PathBuf, String> {
    if p.is_dir() {
        let list = find_uprojects_in_dir(p);
        if list.is_empty() {
            return Err(format!("No .uproject found in directory '{}'", p.display()));
        }
        return pick_from_candidates(&list, interactive);
    }
    if p.is_file() {
        return Ok(clean_canonical(p));
    }
    Err(format!(
        "Project file or alias not found: '{}'",
        p.display()
    ))
}

fn pick_from_candidates(list: &[PathBuf], interactive: bool) -> Result<PathBuf, String> {
    if list.len() == 1 {
        let p = &list[0];
        return Ok(clean_canonical(p));
    }
    if interactive && std::io::stdin().is_terminal() {
        let labels: Vec<String> = list.iter().map(|p| p.display().to_string()).collect();
        let idx = Select::new()
            .with_prompt("Multiple .uproject files found; select one")
            .items(&labels)
            .default(0)
            .interact()
            .map_err(|e| e.to_string())?;
        let p = &list[idx];
        return Ok(clean_canonical(p));
    }
    let names: Vec<String> = list
        .iter()
        .map(|p| format!("  - {}", p.display()))
        .collect();
    Err(format!(
        "Multiple .uproject files found; specify one explicitly:\n{}",
        names.join("\n")
    ))
}

pub fn load_uproject_info(uproject_path: &Path) -> Result<UProjectInfo, String> {
    let raw = fs::read_to_string(uproject_path)
        .map_err(|e| format!("Failed to read '{}': {e}", uproject_path.display()))?;
    let json: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| format!("Invalid .uproject JSON '{}': {e}", uproject_path.display()))?;

    let dir = uproject_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let name = uproject_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "UnknownProject".into());

    let engine_association = json
        .get("EngineAssociation")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let has_cpp_modules = json
        .get("Modules")
        .and_then(|v| v.as_array())
        .map(|a| !a.is_empty())
        .unwrap_or(false);

    let enabled_plugins = json
        .get("Plugins")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter(|p| p.get("Enabled").and_then(|e| e.as_bool()).unwrap_or(false))
                .filter_map(|p| p.get("Name").and_then(|n| n.as_str()).map(String::from))
                .collect()
        })
        .unwrap_or_default();

    let targets = discover_targets(&dir);

    Ok(UProjectInfo {
        name,
        path: uproject_path.to_path_buf(),
        dir,
        engine_association,
        has_cpp_modules,
        enabled_plugins,
        targets,
    })
}

pub fn discover_targets(project_dir: &Path) -> Vec<ProjectTarget> {
    let source_dir = project_dir.join("Source");
    let mut targets = Vec::new();
    let Ok(entries) = fs::read_dir(&source_dir) else {
        return targets;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some(target_name) = fname.strip_suffix(".Target.cs") {
            let kind = parse_target_kind(&p, target_name);
            targets.push(ProjectTarget {
                name: target_name.to_string(),
                kind,
                file: p,
            });
        }
    }
    targets.sort_by(|a, b| a.name.cmp(&b.name));
    targets
}

fn parse_target_kind(path: &Path, target_name: &str) -> TargetKind {
    if let Ok(content) = fs::read_to_string(path) {
        if content.contains("TargetType.Editor") {
            return TargetKind::Editor;
        }
        if content.contains("TargetType.Game") {
            return TargetKind::Game;
        }
        if content.contains("TargetType.Client") {
            return TargetKind::Client;
        }
        if content.contains("TargetType.Server") {
            return TargetKind::Server;
        }
        if content.contains("TargetType.Program") {
            return TargetKind::Program;
        }
    }
    if target_name.ends_with("Editor") {
        TargetKind::Editor
    } else if target_name.ends_with("Server") {
        TargetKind::Server
    } else if target_name.ends_with("Client") {
        TargetKind::Client
    } else {
        TargetKind::Unknown
    }
}

/// Resolves both project and engine using the canonical precedence:
/// 1. Explicit `--engine`
/// 2. Project-local pin (`.ucli.toml` `engine`)
/// 3. `.uproject` `EngineAssociation` (errors/prompts if set but missing — never silently falls back!)
/// 4. If `EngineAssociation` is empty: enclosing source tree, then `user_cfg.default_engine`
pub fn resolve_context(
    project_arg: Option<&str>,
    engine_arg: Option<&str>,
    user_cfg: &UserConfig,
    interactive: bool,
) -> Result<ResolvedContext, String> {
    let project = resolve_project(project_arg, user_cfg, interactive)?;
    let (project_config_path, project_config) = ProjectConfig::load_for_project(&project.dir)?;
    let engines = discover_engines(user_cfg);

    let (engine, engine_reason) = if let Some(spec) = engine_arg {
        let eng = match_engine_spec(spec, &engines, interactive)?;
        (eng, format!("Explicit --engine '{spec}'"))
    } else if let Some(ref pin) = project_config.engine {
        let eng = match_engine_spec(pin, &engines, interactive)?;
        (eng, format!("Project-local pin in .ucli.toml ('{pin}')"))
    } else if let Some(ref assoc) = project.engine_association {
        match match_engine_spec(assoc, &engines, interactive) {
            Ok(eng) => (eng, format!(".uproject EngineAssociation ('{assoc}')")),
            Err(err) => {
                // Association is set but missing — report and offer explicit choice if interactive
                if interactive && std::io::stdin().is_terminal() && !engines.is_empty() {
                    eprintln!("Warning: Project EngineAssociation '{assoc}' could not be resolved ({err}).");
                    let labels: Vec<String> = engines.iter().map(format_engine_choice).collect();
                    let idx = Select::new()
                        .with_prompt(format!(
                            "Select an engine to use instead of missing '{assoc}'"
                        ))
                        .items(&labels)
                        .default(0)
                        .interact()
                        .map_err(|e| e.to_string())?;
                    (
                        engines[idx].clone(),
                        format!("Explicit user selection (project association '{assoc}' missing)"),
                    )
                } else {
                    return Err(format!(
                        "Project '{}' requires EngineAssociation '{assoc}', which is not installed or registered.\n\
                         Run `ucli engines list` to see available engines, `ucli engines add <alias> <path>` to register one, or pass `--engine <version|path>`.",
                        project.name
                    ));
                }
            }
        }
    } else if let Some(tree_eng) = find_enclosing_engine(&project.dir, &engines) {
        (
            tree_eng,
            "Empty EngineAssociation; project resides inside discovered UE source tree".into(),
        )
    } else if let Some(ref def) = user_cfg.default_engine {
        let eng = match_engine_spec(def, &engines, interactive)?;
        (
            eng,
            format!("Empty EngineAssociation; user default_engine ('{def}')"),
        )
    } else {
        return Err(format!(
            "Project '{}' has no EngineAssociation, no .ucli.toml pin, and no default_engine configured.\n\
             Pass `--engine <version|path>` or set `default_engine` in user config.",
            project.name
        ));
    };

    Ok(ResolvedContext {
        project,
        project_config_path,
        project_config,
        engine,
        engine_reason,
    })
}

fn find_enclosing_engine(
    project_dir: &Path,
    engines: &[UnrealInstallation],
) -> Option<UnrealInstallation> {
    let norm_proj = clean_canonical(project_dir);
    engines
        .iter()
        .find(|e| !e.is_stale && norm_proj.starts_with(&e.path))
        .cloned()
}

pub fn match_engine_spec(
    spec: &str,
    engines: &[UnrealInstallation],
    interactive: bool,
) -> Result<UnrealInstallation, String> {
    let trimmed = spec.trim();
    let stripped = trimmed.strip_prefix("UE_").unwrap_or(trimmed);

    // 1. Exact alias or GUID or Launcher ID match (unambiguous)
    let exact_id_matches: Vec<&UnrealInstallation> = engines
        .iter()
        .filter(|e| {
            e.aliases.iter().any(|a| a.eq_ignore_ascii_case(trimmed))
                || e.guids.iter().any(|g| g.eq_ignore_ascii_case(trimmed))
                || e.launcher_id
                    .as_deref()
                    .map(|l| l.eq_ignore_ascii_case(trimmed))
                    .unwrap_or(false)
        })
        .collect();
    if exact_id_matches.len() == 1 {
        return Ok(exact_id_matches[0].clone());
    }

    // 2. Version match (e.g. "5.8" or "UE_5.8")
    let ver_matches: Vec<&UnrealInstallation> = engines
        .iter()
        .filter(|e| {
            !e.is_stale
                && (e.version.eq_ignore_ascii_case(trimmed)
                    || e.version.eq_ignore_ascii_case(stripped))
        })
        .collect();

    if ver_matches.len() == 1 {
        return Ok(ver_matches[0].clone());
    }
    if ver_matches.len() > 1 {
        if interactive && std::io::stdin().is_terminal() {
            let labels: Vec<String> = ver_matches
                .iter()
                .map(|e| format_engine_choice(e))
                .collect();
            let idx = Select::new()
                .with_prompt(format!(
                    "Multiple builds match '{spec}'; select which build to use"
                ))
                .items(&labels)
                .default(0)
                .interact()
                .map_err(|e| e.to_string())?;
            return Ok(ver_matches[idx].clone());
        }
        let choices: Vec<String> = ver_matches
            .iter()
            .map(|e| format!("  - {}", format_engine_choice(e)))
            .collect();
        return Err(format!(
            "Multiple builds match '{spec}'. Specify a path, alias, or GUID:\n{}",
            choices.join("\n")
        ));
    }

    // 3. Filesystem path to engine root
    let path = PathBuf::from(trimmed);
    if path.is_dir() {
        let caps = probe_capabilities(&path);
        let build_ver = read_build_version(&path);
        if build_ver.is_some() || caps.can_launch || caps.can_compile {
            let version = build_ver
                .as_ref()
                .map(|b| format!("{}.{}", b.major_version, b.minor_version))
                .unwrap_or_else(|| "Custom".into());
            return Ok(UnrealInstallation {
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
                sources: vec!["Custom Path".into()],
                capabilities: caps,
                is_stale: false,
            });
        }
        return Err(format!(
            "Directory '{}' does not look like an Unreal Engine installation",
            path.display()
        ));
    }

    Err(format!("No Unreal Engine installation matches '{spec}'"))
}

pub fn format_engine_choice(e: &UnrealInstallation) -> String {
    let mut tags = Vec::new();
    if !e.aliases.is_empty() {
        tags.push(format!("alias: {}", e.aliases.join(", ")));
    }
    if let Some(ref lid) = e.launcher_id {
        tags.push(lid.clone());
    }
    if !e.guids.is_empty() {
        tags.push(format!("guid: {}", e.guids[0]));
    }
    let tag_str = if tags.is_empty() {
        String::new()
    } else {
        format!(" [{}]", tags.join(", "))
    };
    format!("UE {}{} — {}", e.version, tag_str, e.path.display())
}
