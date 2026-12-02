// Copyright (c) 2026 NeelFrostrain. All rights reserved.

use crate::engine::{clean_canonical, discover_engines, UnrealInstallation};
use crate::ops::default_platform;
use crate::resolver::{match_engine_spec, resolve_context};
use crate::runner::{execute_plan, ExecutionPlan};
use crate::settings::UserConfig;
use console::style;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct PluginModuleDescriptor {
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "Type")]
    pub module_type: String,
    #[serde(default)]
    pub loading_phase: String,
    #[serde(default)]
    pub platform_allow_list: Vec<String>,
    #[serde(default)]
    pub whitelist_platforms: Vec<String>,
    #[serde(default)]
    pub platform_deny_list: Vec<String>,
    #[serde(default)]
    pub blacklist_platforms: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct PluginDescriptor {
    #[serde(default)]
    pub file_version: u32,
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub version_name: String,
    #[serde(default)]
    pub friendly_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub created_by: String,
    #[serde(default, rename = "CreatedByURL")]
    pub created_by_url: String,
    #[serde(default, rename = "DocsURL")]
    pub docs_url: String,
    #[serde(default, rename = "MarketplaceURL")]
    pub marketplace_url: String,
    #[serde(default, rename = "SupportURL")]
    pub support_url: String,
    #[serde(default)]
    pub engine_version: Option<String>,
    #[serde(default)]
    pub can_contain_content: bool,
    #[serde(default)]
    pub installed: Option<bool>,
    #[serde(default)]
    pub modules: Vec<PluginModuleDescriptor>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginInfo {
    pub name: String,
    pub uplugin_path: PathBuf,
    pub dir: PathBuf,
    pub descriptor: PluginDescriptor,
}

pub fn find_uplugins_in_dir(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("uplugin") {
                found.push(p);
            }
        }
    }
    found.sort();
    found
}

/// Resolves a `.uplugin` file from:
/// 1. Explicit `.uplugin` file path
/// 2. Directory containing exactly one `.uplugin`
/// 3. Nearest ancestor of `cwd` containing a `.uplugin`
///
/// Errors if multiple `.uplugin` files exist in the target directory.
pub fn resolve_plugin(input: Option<&Path>) -> Result<PluginInfo, String> {
    let uplugin_path = if let Some(p) = input {
        if p.is_file() {
            if p.extension().and_then(|e| e.to_str()) != Some("uplugin") {
                return Err(format!("Expected a .uplugin file, got '{}'", p.display()));
            }
            clean_canonical(p)
        } else if p.is_dir() {
            let list = find_uplugins_in_dir(p);
            pick_single_uplugin(&list, p)?
        } else {
            return Err(format!("Plugin path not found: '{}'", p.display()));
        }
    } else {
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        let mut cursor: Option<&Path> = Some(cwd.as_path());
        let mut found: Option<(PathBuf, Vec<PathBuf>)> = None;
        while let Some(dir) = cursor {
            let list = find_uplugins_in_dir(dir);
            if !list.is_empty() {
                found = Some((dir.to_path_buf(), list));
                break;
            }
            cursor = dir.parent();
        }
        match found {
            Some((dir, list)) => pick_single_uplugin(&list, &dir)?,
            None => {
                return Err(
                    "No .uplugin found in current directory or any parent directory. Pass a plugin directory or .uplugin path."
                        .into(),
                );
            }
        }
    };

    load_plugin_info(&uplugin_path)
}

fn pick_single_uplugin(list: &[PathBuf], dir: &Path) -> Result<PathBuf, String> {
    match list.len() {
        0 => Err(format!("No .uplugin found in '{}'", dir.display())),
        1 => Ok(clean_canonical(&list[0])),
        _ => {
            let names: Vec<String> = list
                .iter()
                .map(|p| format!("  - {}", p.display()))
                .collect();
            Err(format!(
                "Multiple .uplugin descriptors found in '{}'. Specify one explicitly:\n{}",
                dir.display(),
                names.join("\n")
            ))
        }
    }
}

pub fn load_plugin_info(uplugin_path: &Path) -> Result<PluginInfo, String> {
    let raw = fs::read_to_string(uplugin_path)
        .map_err(|e| format!("Failed to read '{}': {e}", uplugin_path.display()))?;
    let descriptor: PluginDescriptor = serde_json::from_str(&raw)
        .map_err(|e| format!("Malformed .uplugin JSON '{}': {e}", uplugin_path.display()))?;
    let dir = uplugin_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let name = uplugin_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "UnknownPlugin".into());
    Ok(PluginInfo {
        name,
        uplugin_path: uplugin_path.to_path_buf(),
        dir,
        descriptor,
    })
}

/// Resolves target engine(s) for a standalone or project-nested plugin.
/// Precedence when `requested` is empty:
/// 1. Enclosing `.uproject` / `.ucli.toml` engine (if inside a project)
/// 2. Unambiguous `EngineVersion` in `.uplugin`
/// 3. Actionable error explaining how to pass `--engine`
pub fn resolve_plugin_engines(
    requested: &[String],
    plugin: &PluginInfo,
    user_cfg: &UserConfig,
    interactive: bool,
) -> Result<Vec<UnrealInstallation>, String> {
    let discovered = discover_engines(user_cfg);

    if !requested.is_empty() {
        let mut out = Vec::with_capacity(requested.len());
        for spec in requested {
            let eng = match_engine_spec(spec, &discovered, interactive).map_err(|e| {
                format!(
                    "Requested engine '{spec}' is missing or unavailable: {e}\n\
                     Run `ucli engines list` to see available installations."
                )
            })?;
            out.push(eng);
        }
        return Ok(out);
    }

    // 1. Try enclosing project context (walk up from plugin dir for a .uproject)
    if let Some(proj_dir) = find_enclosing_uproject_dir(&plugin.dir) {
        if let Ok(ctx) = resolve_context(
            Some(&proj_dir.display().to_string()),
            None,
            user_cfg,
            interactive,
        ) {
            return Ok(vec![ctx.engine]);
        }
    }

    // 2. Try unambiguous EngineVersion from .uplugin (e.g. "5.8.0" -> "5.8")
    if let Some(ref ev) = plugin.descriptor.engine_version {
        let trimmed = ev.trim();
        if !trimmed.is_empty() {
            let major_minor = normalize_major_minor(trimmed);
            if let Ok(eng) = match_engine_spec(&major_minor, &discovered, interactive) {
                return Ok(vec![eng]);
            }
            if let Ok(eng) = match_engine_spec(trimmed, &discovered, interactive) {
                return Ok(vec![eng]);
            }
            return Err(format!(
                "Plugin '{}' declares EngineVersion '{}', which is not installed.\n\
                 Pass `--engine <version|path>` or run `ucli engines list`.",
                plugin.name, trimmed
            ));
        }
    }

    Err(format!(
        "Could not infer an Unreal Engine version for plugin '{}'.\n\
         Pass `--engine <version|path>` (e.g. `ucli plugin compile --engine 5.8`), or run `ucli engines list`.",
        plugin.name
    ))
}

fn find_enclosing_uproject_dir(start: &Path) -> Option<PathBuf> {
    let mut cursor = start.parent();
    while let Some(dir) = cursor {
        if let Ok(entries) = fs::read_dir(dir) {
            for e in entries.flatten() {
                if e.path().extension().and_then(|s| s.to_str()) == Some("uproject") {
                    return Some(dir.to_path_buf());
                }
            }
        }
        cursor = dir.parent();
    }
    None
}

pub fn normalize_major_minor(ver: &str) -> String {
    let parts: Vec<&str> = ver.trim().split('.').collect();
    if parts.len() >= 2 {
        format!("{}.{}", parts[0], parts[1])
    } else {
        ver.trim().to_string()
    }
}

pub fn format_engine_version_for_uplugin(ver: &str) -> String {
    let clean = ver.trim();
    let parts: Vec<&str> = clean.split('.').collect();
    match parts.len() {
        1 => format!("{clean}.0.0"),
        2 => format!("{clean}.0"),
        _ => clean.to_string(),
    }
}

/// Checks if the staged `.uplugin` needs metadata adjusted for `target_engine_version`
/// (e.g. `EngineVersion` injection or `Installed: false`) so we never mutate the original `.uplugin`.
pub fn needs_staged_descriptor(descriptor: &PluginDescriptor, target_engine_version: &str) -> bool {
    let target_fmt = format_engine_version_for_uplugin(target_engine_version);
    let current_matches = descriptor
        .engine_version
        .as_deref()
        .map(|v| format_engine_version_for_uplugin(v) == target_fmt)
        .unwrap_or(false);
    !current_matches || descriptor.installed == Some(true)
}

pub fn update_uplugin_json_text(
    original: &str,
    target_engine_version: &str,
) -> Result<String, String> {
    let mut val: serde_json::Value = serde_json::from_str(original)
        .map_err(|e| format!("Failed to parse .uplugin JSON: {e}"))?;
    let obj = val
        .as_object_mut()
        .ok_or_else(|| ".uplugin root must be a JSON object".to_string())?;
    obj.insert(
        "EngineVersion".into(),
        serde_json::Value::String(format_engine_version_for_uplugin(target_engine_version)),
    );
    if obj.get("Installed").and_then(|v| v.as_bool()) == Some(true) {
        obj.insert("Installed".into(), serde_json::Value::Bool(false));
    }
    serde_json::to_string_pretty(&val).map_err(|e| e.to_string())
}

/// Stages clean plugin source files into `staging_dir/<PluginName>` without touching the original `.uplugin`.
fn stage_clean_plugin(
    plugin: &PluginInfo,
    staging_plugin_dir: &Path,
    target_engine_version: &str,
) -> Result<PathBuf, String> {
    if staging_plugin_dir.exists() {
        fs::remove_dir_all(staging_plugin_dir).map_err(|e| {
            format!(
                "Failed to clean staging dir '{}': {e}",
                staging_plugin_dir.display()
            )
        })?;
    }
    fs::create_dir_all(staging_plugin_dir).map_err(|e| {
        format!(
            "Failed to create staging dir '{}': {e}",
            staging_plugin_dir.display()
        )
    })?;

    for folder in ["Source", "Config", "Resources", "Content", "Shaders"] {
        let src = plugin.dir.join(folder);
        if src.is_dir() {
            copy_dir_filtered(&src, &staging_plugin_dir.join(folder))?;
        }
    }

    let original_raw = fs::read_to_string(&plugin.uplugin_path)
        .map_err(|e| format!("Failed to read '{}': {e}", plugin.uplugin_path.display()))?;
    let updated = update_uplugin_json_text(&original_raw, target_engine_version)?;
    let staged_uplugin = staging_plugin_dir.join(format!("{}.uplugin", plugin.name));
    fs::write(&staged_uplugin, updated)
        .map_err(|e| format!("Failed to write '{}': {e}", staged_uplugin.display()))?;
    Ok(staged_uplugin)
}

fn copy_dir_filtered(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst)
        .map_err(|e| format!("Failed to create dir '{}': {e}", dst.display()))?;
    let entries =
        fs::read_dir(src).map_err(|e| format!("Failed to read dir '{}': {e}", src.display()))?;
    for entry in entries.flatten() {
        let p = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if matches!(
            name_str.as_ref(),
            "Intermediate" | "Binaries" | "Saved" | ".git" | ".vs" | ".idea" | "HostProject"
        ) {
            continue;
        }
        let target = dst.join(&name);
        if p.is_dir() {
            copy_dir_filtered(&p, &target)?;
        } else if p.is_file() {
            fs::copy(&p, &target).map_err(|e| {
                format!(
                    "Failed to copy '{}' -> '{}': {e}",
                    p.display(),
                    target.display()
                )
            })?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginBuildResult {
    pub plugin_name: String,
    pub engine_version: String,
    pub engine_path: PathBuf,
    pub output_dir: PathBuf,
    pub staged: bool,
    pub exit_code: i32,
    pub duration_ms: u128,
    pub success: bool,
}

#[derive(Debug, Clone)]
pub struct PluginBuildOptions {
    pub target_platforms: String,
    pub output_dir: Option<PathBuf>,
    pub package_mode: bool,
    pub dry_run: bool,
    pub json_mode: bool,
}

impl Default for PluginBuildOptions {
    fn default() -> Self {
        Self {
            target_platforms: default_platform().into(),
            output_dir: None,
            package_mode: false,
            dry_run: false,
            json_mode: false,
        }
    }
}

pub fn build_plugin_for_engines(
    plugin: &PluginInfo,
    engines: &[UnrealInstallation],
    opts: &PluginBuildOptions,
) -> Result<Vec<PluginBuildResult>, String> {
    let mut results = Vec::with_capacity(engines.len());

    for eng in engines {
        let uat = eng.capabilities.run_uat_bat.as_ref().ok_or_else(|| {
            format!(
                "Engine '{}' at '{}' does not have RunUAT (can_package = false).",
                eng.version,
                eng.path.display()
            )
        })?;

        let out_dir = match &opts.output_dir {
            Some(base) if engines.len() > 1 => {
                base.join(format!("{}_UE{}", plugin.name, eng.version))
            }
            Some(base) => base.clone(),
            None if opts.package_mode => plugin
                .dir
                .join("Packaged")
                .join(format!("{}_UE{}", plugin.name, eng.version)),
            None => std::env::temp_dir().join("ucli-plugin-build").join(format!(
                "{}_UE{}_{}",
                plugin.name,
                eng.version,
                std::process::id()
            )),
        };

        let use_staging = needs_staged_descriptor(&plugin.descriptor, &eng.version);
        let staging_root = std::env::temp_dir().join("ucli-plugin-stage").join(format!(
            "{}_UE{}_{}",
            plugin.name,
            eng.version,
            std::process::id()
        ));
        let staging_plugin_dir = staging_root.join(&plugin.name);

        let effective_uplugin = if use_staging && !opts.dry_run {
            stage_clean_plugin(plugin, &staging_plugin_dir, &eng.version)?
        } else if use_staging {
            staging_plugin_dir.join(format!("{}.uplugin", plugin.name))
        } else {
            plugin.uplugin_path.clone()
        };

        let mut args = vec![
            "BuildPlugin".to_string(),
            format!("-Plugin={}", effective_uplugin.display()),
            format!("-Package={}", out_dir.display()),
            "-Rocket".to_string(),
            format!("-TargetPlatforms={}", opts.target_platforms),
        ];

        // UE 4.27 toolchain compatibility (from PackagePlugin.ps1)
        if eng.version.starts_with("4.27") {
            args.push("-VS2019".into());
        }

        let action = if opts.package_mode {
            format!("plugin package {} (UE {})", plugin.name, eng.version)
        } else {
            format!("plugin compile {} (UE {})", plugin.name, eng.version)
        };

        let plan = ExecutionPlan {
            action,
            project: plugin.uplugin_path.clone(),
            engine_version: eng.version.clone(),
            engine_path: eng.path.clone(),
            engine_reason: if eng.sources.is_empty() {
                "Selected engine".into()
            } else {
                eng.sources.join(", ")
            },
            executable: uat.clone(),
            args,
            working_dir: plugin.dir.clone(),
            output_paths: vec![out_dir.clone()],
            is_batch: cfg!(target_os = "windows"),
        };

        let exec_res = execute_plan(plan, opts.dry_run, opts.json_mode, true, None);

        // Clean up isolated staging directory (and temp compile output if compile-only)
        if !opts.dry_run && use_staging && staging_root.exists() {
            let _ = fs::remove_dir_all(&staging_root);
        }
        if !opts.dry_run && !opts.package_mode && opts.output_dir.is_none() && out_dir.exists() {
            let _ = fs::remove_dir_all(&out_dir);
        }

        let res = exec_res?;
        results.push(PluginBuildResult {
            plugin_name: plugin.name.clone(),
            engine_version: eng.version.clone(),
            engine_path: eng.path.clone(),
            output_dir: out_dir,
            staged: use_staging,
            exit_code: res.exit_code,
            duration_ms: res.duration_ms,
            success: res.exit_code == 0 && !res.timed_out,
        });
    }

    Ok(results)
}

pub fn print_plugin_build_summary(results: &[PluginBuildResult], to_stderr: bool) {
    let write_line = |s: &str| {
        if to_stderr {
            eprintln!("{s}");
        } else {
            println!("{s}");
        }
    };
    write_line(&format!(
        "\n{} {}",
        style("▸").cyan().bold(),
        style("Plugin Build Summary").bold()
    ));
    for r in results {
        let badge = if r.success {
            style("PASS").green().bold().to_string()
        } else {
            style("FAIL").red().bold().to_string()
        };
        write_line(&format!(
            "  {}  {}  UE {:<6}  ({} ms)  {}",
            badge,
            r.plugin_name,
            r.engine_version,
            r.duration_ms,
            style(r.output_dir.display()).dim()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_engine_version_strings() {
        assert_eq!(format_engine_version_for_uplugin("5.8"), "5.8.0");
        assert_eq!(format_engine_version_for_uplugin("4.27"), "4.27.0");
        assert_eq!(format_engine_version_for_uplugin("5.8.4"), "5.8.4");
    }

    #[test]
    fn ambiguous_uplugin_directory_errors_with_list() {
        let tmp = std::env::temp_dir().join(format!("ucli_ambig_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        fs::write(tmp.join("Alpha.uplugin"), "{}").unwrap();
        fs::write(tmp.join("Beta.uplugin"), "{}").unwrap();

        let err = resolve_plugin(Some(&tmp)).unwrap_err();
        assert!(err.contains("Multiple .uplugin descriptors"));
        assert!(err.contains("Alpha.uplugin"));
        assert!(err.contains("Beta.uplugin"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn malformed_uplugin_descriptor_reports_error() {
        let tmp = std::env::temp_dir().join(format!("ucli_malformed_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let bad = tmp.join("Broken.uplugin");
        fs::write(&bad, "{ not valid json").unwrap();

        let err = resolve_plugin(Some(&bad)).unwrap_err();
        assert!(err.contains("Malformed .uplugin JSON"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn isolated_staging_preserves_original_uplugin_byte_for_byte() {
        let tmp = std::env::temp_dir().join(format!("ucli_stage_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let plug_dir = tmp.join("MyPlugin");
        fs::create_dir_all(plug_dir.join("Source/MyPlugin")).unwrap();
        let orig_bytes = b"{\n\t\"FileVersion\": 3,\n\t\"FriendlyName\": \"MyPlugin\",\n\t\"Installed\": true\n}";
        let orig_path = plug_dir.join("MyPlugin.uplugin");
        fs::write(&orig_path, orig_bytes).unwrap();
        fs::write(
            plug_dir.join("Source/MyPlugin/MyPlugin.Build.cs"),
            "// build",
        )
        .unwrap();

        let info = load_plugin_info(&orig_path).unwrap();
        let stage_dir = tmp.join("stage/MyPlugin");
        let staged_uplugin = stage_clean_plugin(&info, &stage_dir, "5.8").unwrap();

        // Original must be untouched byte-for-byte
        assert_eq!(fs::read(&orig_path).unwrap(), orig_bytes);

        // Staged must have EngineVersion 5.8.0 and Installed: false
        let staged_text = fs::read_to_string(&staged_uplugin).unwrap();
        assert!(staged_text.contains(r#""EngineVersion": "5.8.0""#));
        assert!(staged_text.contains(r#""Installed": false"#));

        let _ = fs::remove_dir_all(&tmp);
    }
}
