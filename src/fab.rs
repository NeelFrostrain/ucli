// Copyright (c) 2026 NeelFrostrain. All rights reserved.

use crate::engine::discover_engines;
use crate::ops::default_platform;
use crate::plugin::{
    build_plugin_for_engines, resolve_plugin, PluginBuildOptions, PluginBuildResult,
    PluginDescriptor, PluginInfo,
};
use crate::resolver::match_engine_spec;
use crate::settings::UserConfig;
use console::style;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use zip::ZipArchive;

pub const FAB_RULESET_VERSION: &str = "fab-ue-code-plugin-2026.12";
pub const FAB_REVIEW_DATE: &str = "2026-12-02";
pub const FAB_SOURCES: &[&str] = &[
    "https://www.fab.com/o/technical-requirements",
    "https://dev.epicgames.com/documentation/en-us/fab/asset-file-format-and-structure-requirements-in-fab",
    "https://dev.epicgames.com/documentation/en-us/fab/publishing-assets-for-sale-or-free-download-in-fab",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Blocking,
    Warning,
    Info,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabFinding {
    pub rule_id: String,
    pub severity: Severity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub message: String,
    pub fix: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManualCheckItem {
    pub id: String,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabCheckReport {
    pub ruleset_version: String,
    pub reviewed_at: String,
    pub sources: Vec<String>,
    pub target: PathBuf,
    pub target_kind: String,
    pub plugin_name: Option<String>,
    pub engine_version: Option<String>,
    pub platforms: Vec<String>,
    pub findings: Vec<FabFinding>,
    pub build_results: Vec<PluginBuildResult>,
    pub manual_checks: Vec<ManualCheckItem>,
    pub blocking_count: usize,
    pub warning_count: usize,
    pub info_count: usize,
    pub passed: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FabCheckOptions {
    pub target: Option<PathBuf>,
    pub build: bool,
    pub engines: Vec<String>,
    pub strict: bool,
    pub json_mode: bool,
}

pub fn run_fab_check(
    opts: &FabCheckOptions,
    user_cfg: &UserConfig,
    interactive: bool,
) -> Result<FabCheckReport, String> {
    let mut findings = Vec::new();
    let mut build_results = Vec::new();

    let (resolved_target, target_kind, plugin_for_build, plugin_name, engine_version, platforms): (
        PathBuf,
        String,
        Option<PluginInfo>,
        Option<String>,
        Option<String>,
        Vec<String>,
    ) = if let Some(ref p) = opts.target {
        if !p.exists() {
            return Err(format!("Fab check target not found: '{}'", p.display()));
        }
        if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("zip") {
            if opts.build {
                findings.push(FabFinding {
                    rule_id: "FAB-BUILD-001".into(),
                    severity: Severity::Warning,
                    path: Some(p.display().to_string()),
                    message:
                        "--build is only supported on a plugin source folder, not a .zip archive."
                            .into(),
                    fix: "Run `ucli fab check <plugin-folder> --build --engine <ver>` on the source folder."
                        .into(),
                });
            }
            let meta = inspect_zip_archive(p, &mut findings)?;
            (
                p.clone(),
                "zip".into(),
                None,
                meta.plugin_name,
                meta.engine_version,
                meta.platforms,
            )
        } else {
            let info = resolve_plugin(Some(p))?;
            inspect_source_folder(&info, &mut findings);
            let pname = Some(info.name.clone());
            let ev = info.descriptor.engine_version.clone();
            let plats = collect_declared_platforms(&info.descriptor);
            (
                info.dir.clone(),
                "folder".into(),
                Some(info),
                pname,
                ev,
                plats,
            )
        }
    } else {
        let info = resolve_plugin(None)?;
        inspect_source_folder(&info, &mut findings);
        let pname = Some(info.name.clone());
        let ev = info.descriptor.engine_version.clone();
        let plats = collect_declared_platforms(&info.descriptor);
        (
            info.dir.clone(),
            "folder".into(),
            Some(info),
            pname,
            ev,
            plats,
        )
    };

    // Engine compatibility summary
    findings.push(FabFinding {
        rule_id: "FAB-ENG-001".into(),
        severity: Severity::Info,
        path: None,
        message: format!(
            "Descriptor EngineVersion: {}; Declared module platforms: {}. (Fab performs its own builds for versions selected on your listing.)",
            engine_version.as_deref().unwrap_or("(unset — multi-version)"),
            if platforms.is_empty() {
                "(none specified — all platforms)".into()
            } else {
                platforms.join(", ")
            }
        ),
        fix: "Verify your Fab listing's supported engine versions and platforms match your tested targets.".into(),
    });

    // Optional --build compilation across requested engines
    if opts.build {
        if let Some(ref pinfo) = plugin_for_build {
            run_fab_builds(
                pinfo,
                &opts.engines,
                user_cfg,
                interactive,
                opts.json_mode,
                &mut findings,
                &mut build_results,
            );
        }
    }

    let blocking_count = findings
        .iter()
        .filter(|f| f.severity == Severity::Blocking)
        .count();
    let warning_count = findings
        .iter()
        .filter(|f| f.severity == Severity::Warning)
        .count();
    let info_count = findings
        .iter()
        .filter(|f| f.severity == Severity::Info)
        .count();

    let passed = blocking_count == 0 && (!opts.strict || warning_count == 0);

    Ok(FabCheckReport {
        ruleset_version: FAB_RULESET_VERSION.into(),
        reviewed_at: FAB_REVIEW_DATE.into(),
        sources: FAB_SOURCES.iter().map(|s| (*s).into()).collect(),
        target: resolved_target,
        target_kind,
        plugin_name,
        engine_version,
        platforms,
        findings,
        build_results,
        manual_checks: default_manual_checks(),
        blocking_count,
        warning_count,
        info_count,
        passed,
    })
}

fn default_manual_checks() -> Vec<ManualCheckItem> {
    vec![
        ManualCheckItem {
            id: "FAB-MAN-001".into(),
            title: "Listing accuracy".into(),
            detail: "Confirm title, description, screenshots/videos, and selected UE versions/platforms on Fab match the submitted plugin.".into(),
        },
        ManualCheckItem {
            id: "FAB-MAN-002".into(),
            title: "Documentation quality".into(),
            detail: "Verify DocsURL / README includes setup steps, public API overview, and troubleshooting notes.".into(),
        },
        ManualCheckItem {
            id: "FAB-MAN-003".into(),
            title: "Third-party rights & disclosures".into(),
            detail: "Ensure any third-party libraries, shaders, or assets are properly licensed, attributed, and disclosed.".into(),
        },
        ManualCheckItem {
            id: "FAB-MAN-004".into(),
            title: "Download & support links".into(),
            detail: "Test DocsURL, SupportURL, and any external distribution/example project links.".into(),
        },
    ]
}

fn collect_declared_platforms(desc: &PluginDescriptor) -> Vec<String> {
    let mut set = BTreeSet::new();
    for m in &desc.modules {
        for p in &m.platform_allow_list {
            set.insert(p.clone());
        }
        for p in &m.whitelist_platforms {
            set.insert(p.clone());
        }
    }
    set.into_iter().collect()
}

fn validate_descriptor_common(
    desc: &PluginDescriptor,
    uplugin_rel: &str,
    has_source_dir: bool,
    has_content_dir: bool,
    has_icon: bool,
    has_config_dir: bool,
    findings: &mut Vec<FabFinding>,
) {
    if desc.modules.is_empty() {
        if !has_source_dir && has_content_dir {
            findings.push(FabFinding {
                rule_id: "FAB-SCOPE-001".into(),
                severity: Severity::Warning,
                path: Some(uplugin_rel.into()),
                message: "Plugin declares no C++ Modules and has no Source/ directory; content-only / non-code Fab products are outside this code-plugin checker's scope.".into(),
                fix: "If this is a code plugin, add at least one module under Modules and Source/.".into(),
            });
        } else {
            findings.push(FabFinding {
                rule_id: "FAB-DESC-002".into(),
                severity: Severity::Blocking,
                path: Some(uplugin_rel.into()),
                message: "Code plugin .uplugin must declare at least one entry in Modules.".into(),
                fix: "Add your runtime/editor module(s) to the `Modules` array in .uplugin.".into(),
            });
        }
    }

    if desc.friendly_name.trim().is_empty()
        || desc.version_name.trim().is_empty()
        || desc.description.trim().is_empty()
        || desc.category.trim().is_empty()
        || desc.created_by.trim().is_empty()
    {
        findings.push(FabFinding {
            rule_id: "FAB-DESC-003".into(),
            severity: Severity::Warning,
            path: Some(uplugin_rel.into()),
            message: "One or more recommended .uplugin metadata fields are empty (FriendlyName, VersionName, Description, Category, CreatedBy).".into(),
            fix: "Populate all metadata fields in .uplugin for clean Fab review and Editor Plugin Browser display.".into(),
        });
    }

    if desc.installed == Some(true) {
        findings.push(FabFinding {
            rule_id: "FAB-DESC-004".into(),
            severity: Severity::Blocking,
            path: Some(uplugin_rel.into()),
            message: "`.uplugin` has `\"Installed\": true`, which should be `false` (or omitted) in Fab source submissions.".into(),
            fix: "Set `\"Installed\": false` in the submitted .uplugin.".into(),
        });
    }

    if !has_source_dir {
        findings.push(FabFinding {
            rule_id: "FAB-STRUCT-001".into(),
            severity: Severity::Blocking,
            path: Some("Source/".into()),
            message:
                "Missing `Source/` directory (required for Unreal Engine code plugins on Fab)."
                    .into(),
            fix: "Include the complete C++ `Source/` directory with `<Module>.Build.cs`.".into(),
        });
    }

    if has_content_dir && !desc.can_contain_content {
        findings.push(FabFinding {
            rule_id: "FAB-STRUCT-003".into(),
            severity: Severity::Blocking,
            path: Some(uplugin_rel.into()),
            message: "`Content/` directory is present, but `CanContainContent` is false in .uplugin.".into(),
            fix: "Set `\"CanContainContent\": true` in .uplugin or remove the unused Content/ directory.".into(),
        });
    } else if !has_content_dir && desc.can_contain_content {
        findings.push(FabFinding {
            rule_id: "FAB-STRUCT-003".into(),
            severity: Severity::Warning,
            path: Some(uplugin_rel.into()),
            message:
                "`CanContainContent` is true in .uplugin, but no `Content/` directory was found."
                    .into(),
            fix: "Add your plugin Content/ assets or set `\"CanContainContent\": false`.".into(),
        });
    }

    if !has_icon {
        findings.push(FabFinding {
            rule_id: "FAB-STRUCT-004".into(),
            severity: Severity::Warning,
            path: Some("Resources/Icon128.png".into()),
            message: "Recommended `Resources/Icon128.png` not found.".into(),
            fix: "Add a 128x128 PNG icon at `Resources/Icon128.png`.".into(),
        });
    }

    if has_config_dir {
        findings.push(FabFinding {
            rule_id: "FAB-STRUCT-005".into(),
            severity: Severity::Info,
            path: Some("Config/".into()),
            message: "`Config/` directory present; ensure it contains only plugin-scoped .ini settings.".into(),
            fix: "Review Config/*.ini to confirm no machine-specific paths or project overrides leaked.".into(),
        });
    }
}

fn inspect_source_folder(info: &PluginInfo, findings: &mut Vec<FabFinding>) {
    let source_dir = info.dir.join("Source");
    let content_dir = info.dir.join("Content");
    let config_dir = info.dir.join("Config");
    let icon_path = info.dir.join("Resources").join("Icon128.png");

    let uplugin_name = info
        .uplugin_path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| format!("{}.uplugin", info.name));

    validate_descriptor_common(
        &info.descriptor,
        &uplugin_name,
        source_dir.is_dir(),
        content_dir.is_dir(),
        icon_path.is_file(),
        config_dir.is_dir(),
        findings,
    );

    if source_dir.is_dir() {
        for m in &info.descriptor.modules {
            let expected_build_cs = format!("{}.Build.cs", m.name);
            if !find_file_recursive(&source_dir, &expected_build_cs) {
                findings.push(FabFinding {
                    rule_id: "FAB-STRUCT-002".into(),
                    severity: Severity::Blocking,
                    path: Some(format!("Source/{}/{expected_build_cs}", m.name)),
                    message: format!(
                        "Declared module '{}' is missing its build rules file '{expected_build_cs}' under Source/.",
                        m.name
                    ),
                    fix: format!("Ensure `Source/<ModuleDir>/{expected_build_cs}` exists and matches the module name."),
                });
            }
        }
    }

    // Working checkouts legitimately contain Binaries/, Intermediate/, Packaged/, .git/
    let generated_present: Vec<&str> = [
        "Binaries",
        "Intermediate",
        "Saved",
        "Packaged",
        ".git",
        ".vs",
    ]
    .into_iter()
    .filter(|d| info.dir.join(d).exists())
    .collect();
    if !generated_present.is_empty() {
        findings.push(FabFinding {
            rule_id: "FAB-DIR-001".into(),
            severity: Severity::Info,
            path: None,
            message: format!(
                "Working folder contains local/generated directories ({}) — acceptable in a checkout, but exclude them from the Fab submission ZIP.",
                generated_present.join(", ")
            ),
            fix: "Package a clean submission ZIP (e.g. `ucli plugin package` or `PackagePlugin.ps1`) and run `ucli fab check <file.zip>`.".into(),
        });
    }
}

fn find_file_recursive(dir: &Path, filename: &str) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() {
            if p.file_name().and_then(|n| n.to_str()) == Some(filename) {
                return true;
            }
        } else if p.is_dir() && find_file_recursive(&p, filename) {
            return true;
        }
    }
    false
}

struct ZipPluginMeta {
    plugin_name: Option<String>,
    engine_version: Option<String>,
    platforms: Vec<String>,
}

fn inspect_zip_archive(
    zip_path: &Path,
    findings: &mut Vec<FabFinding>,
) -> Result<ZipPluginMeta, String> {
    let file = File::open(zip_path)
        .map_err(|e| format!("Failed to open ZIP '{}': {e}", zip_path.display()))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| format!("Failed to read ZIP archive '{}': {e}", zip_path.display()))?;

    let mut seen_names = HashSet::new();
    let mut uplugin_entries: Vec<(usize, String)> = Vec::new();
    let mut all_names: Vec<String> = Vec::with_capacity(archive.len());

    for i in 0..archive.len() {
        let entry = archive.by_index_raw(i).map_err(|e| {
            format!(
                "Failed to read ZIP entry #{i} in '{}': {e}",
                zip_path.display()
            )
        })?;
        let name = entry.name().to_string();

        if entry.encrypted() {
            findings.push(FabFinding {
                rule_id: "FAB-ZIP-002".into(),
                severity: Severity::Blocking,
                path: Some(name.clone()),
                message: "ZIP archive contains encrypted entry; Fab requires unencrypted archives."
                    .into(),
                fix: "Recreate the ZIP archive without encryption/password protection.".into(),
            });
        }

        if name.contains("..")
            || name.starts_with('/')
            || name.starts_with('\\')
            || name.contains('\\')
        {
            findings.push(FabFinding {
                rule_id: "FAB-ZIP-004".into(),
                severity: Severity::Blocking,
                path: Some(name.clone()),
                message:
                    "ZIP entry has invalid path (path traversal, leading slash, or backslash)."
                        .into(),
                fix: "Use clean forward-slash relative paths in the ZIP archive.".into(),
            });
        }

        let norm = name.trim_end_matches('/').to_ascii_lowercase();
        if !seen_names.insert(norm) {
            findings.push(FabFinding {
                rule_id: "FAB-ZIP-005".into(),
                severity: Severity::Blocking,
                path: Some(name.clone()),
                message: "Duplicate entry detected in ZIP archive.".into(),
                fix: "Rebuild the ZIP archive cleanly without duplicate entries.".into(),
            });
        }

        if is_forbidden_zip_artifact(&name) {
            findings.push(FabFinding {
                rule_id: "FAB-ZIP-006".into(),
                severity: Severity::Blocking,
                path: Some(name.clone()),
                message: "Submission ZIP contains repository, IDE, or temporary build artifact.".into(),
                fix: "Remove Binaries/, Intermediate/, Saved/, .git/, .vs/, Packaged/, *.pdb, *.obj, *.sln from the ZIP.".into(),
            });
        }

        if !entry.is_dir() && name.ends_with(".uplugin") {
            uplugin_entries.push((i, name.clone()));
        }
        all_names.push(name);
    }

    if uplugin_entries.is_empty() {
        findings.push(FabFinding {
            rule_id: "FAB-ZIP-003".into(),
            severity: Severity::Blocking,
            path: None,
            message: "No `.uplugin` descriptor found in ZIP archive.".into(),
            fix: "Ensure `<PluginName>.uplugin` is at the archive root (or `<PluginName>/<PluginName>.uplugin`).".into(),
        });
        return Ok(ZipPluginMeta {
            plugin_name: None,
            engine_version: None,
            platforms: vec![],
        });
    }

    if uplugin_entries.len() > 1 {
        findings.push(FabFinding {
            rule_id: "FAB-ZIP-003".into(),
            severity: Severity::Blocking,
            path: None,
            message: format!(
                "ZIP archive contains {} `.uplugin` files; expected exactly one plugin.",
                uplugin_entries.len()
            ),
            fix: "Package exactly one plugin per Fab submission ZIP.".into(),
        });
        return Ok(ZipPluginMeta {
            plugin_name: None,
            engine_version: None,
            platforms: vec![],
        });
    }

    let (uplugin_idx, uplugin_rel) = uplugin_entries.into_iter().next().unwrap();
    let depth = uplugin_rel.split('/').count() - 1;
    let prefix = if depth == 0 {
        String::new()
    } else if depth == 1 {
        let top = uplugin_rel.split('/').next().unwrap();
        format!("{top}/")
    } else {
        findings.push(FabFinding {
            rule_id: "FAB-ZIP-003".into(),
            severity: Severity::Blocking,
            path: Some(uplugin_rel.clone()),
            message: "`.uplugin` is nested too deeply inside the ZIP archive.".into(),
            fix: "Place `.uplugin` and `Source/` at the ZIP root (or one top-level `<PluginName>/` folder).".into(),
        });
        let idx = uplugin_rel.rfind('/').map(|i| i + 1).unwrap_or(0);
        uplugin_rel[..idx].to_string()
    };

    let mut raw = String::new();
    {
        let mut entry = archive
            .by_index(uplugin_idx)
            .map_err(|e| format!("Failed to read '{uplugin_rel}' from ZIP: {e}"))?;
        entry
            .read_to_string(&mut raw)
            .map_err(|e| format!("Failed to decode '{uplugin_rel}' as UTF-8: {e}"))?;
    }

    let desc: PluginDescriptor = match serde_json::from_str(&raw) {
        Ok(d) => d,
        Err(e) => {
            findings.push(FabFinding {
                rule_id: "FAB-DESC-001".into(),
                severity: Severity::Blocking,
                path: Some(uplugin_rel),
                message: format!("Malformed .uplugin JSON: {e}"),
                fix: "Fix JSON syntax errors in the .uplugin descriptor.".into(),
            });
            return Ok(ZipPluginMeta {
                plugin_name: None,
                engine_version: None,
                platforms: vec![],
            });
        }
    };

    let plugin_name = Path::new(&uplugin_rel)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string());

    let has_prefix_entry = |sub: &str| {
        let target = format!("{prefix}{sub}").to_ascii_lowercase();
        all_names
            .iter()
            .any(|n| n.to_ascii_lowercase().starts_with(&target))
    };

    let has_source = has_prefix_entry("Source/");
    let has_content = has_prefix_entry("Content/");
    let has_config = has_prefix_entry("Config/");
    let has_icon = all_names
        .iter()
        .any(|n| n.eq_ignore_ascii_case(&format!("{prefix}Resources/Icon128.png")));

    validate_descriptor_common(
        &desc,
        &uplugin_rel,
        has_source,
        has_content,
        has_icon,
        has_config,
        findings,
    );

    if has_source {
        for m in &desc.modules {
            let expected = format!("{}.Build.cs", m.name).to_ascii_lowercase();
            let src_prefix = format!("{prefix}Source/").to_ascii_lowercase();
            let found = all_names.iter().any(|n| {
                let nl = n.to_ascii_lowercase();
                nl.starts_with(&src_prefix) && nl.ends_with(&format!("/{expected}"))
            });
            if !found {
                findings.push(FabFinding {
                    rule_id: "FAB-STRUCT-002".into(),
                    severity: Severity::Blocking,
                    path: Some(format!("{prefix}Source/{}/{}.Build.cs", m.name, m.name)),
                    message: format!(
                        "Declared module '{}' is missing its `.Build.cs` file inside ZIP.",
                        m.name
                    ),
                    fix: format!(
                        "Include `Source/<ModuleDir>/{}.Build.cs` in the ZIP.",
                        m.name
                    ),
                });
            }
        }
    }

    let platforms = collect_declared_platforms(&desc);
    Ok(ZipPluginMeta {
        plugin_name,
        engine_version: desc.engine_version,
        platforms,
    })
}

fn is_forbidden_zip_artifact(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    for seg in lower.split('/') {
        if matches!(
            seg,
            "binaries"
                | "intermediate"
                | "saved"
                | ".git"
                | ".vs"
                | ".idea"
                | "hostproject"
                | "packaged"
        ) {
            return true;
        }
    }
    lower.ends_with(".pdb") || lower.ends_with(".obj") || lower.ends_with(".sln")
}

fn run_fab_builds(
    plugin: &PluginInfo,
    requested_engines: &[String],
    user_cfg: &UserConfig,
    interactive: bool,
    json_mode: bool,
    findings: &mut Vec<FabFinding>,
    build_results: &mut Vec<PluginBuildResult>,
) {
    let discovered = discover_engines(user_cfg);
    let specs: Vec<String> = if requested_engines.is_empty() {
        if let Some(ref ev) = plugin.descriptor.engine_version {
            vec![ev.clone()]
        } else {
            findings.push(FabFinding {
                rule_id: "FAB-ENG-002".into(),
                severity: Severity::Blocking,
                path: None,
                message: "`--build` requested, but no `--engine` was specified and `.uplugin` has no `EngineVersion`.".into(),
                fix: "Pass `--engine <version>` (e.g. `--build --engine 5.8`).".into(),
            });
            return;
        }
    } else {
        requested_engines.to_vec()
    };

    let mut resolved_engines = Vec::new();
    for spec in &specs {
        match match_engine_spec(spec, &discovered, interactive) {
            Ok(eng) => resolved_engines.push(eng),
            Err(err) => {
                findings.push(FabFinding {
                    rule_id: "FAB-ENG-002".into(),
                    severity: Severity::Blocking,
                    path: None,
                    message: format!("Requested engine '{spec}' is missing or unavailable: {err}"),
                    fix: "Install/register the engine or run `ucli engines list`.".into(),
                });
            }
        }
    }

    if resolved_engines.is_empty() {
        return;
    }

    let opts = PluginBuildOptions {
        target_platforms: default_platform().into(),
        output_dir: None,
        package_mode: false,
        dry_run: false,
        json_mode,
    };

    match build_plugin_for_engines(plugin, &resolved_engines, &opts) {
        Ok(results) => {
            for r in results {
                if !r.success {
                    findings.push(FabFinding {
                        rule_id: "FAB-ENG-003".into(),
                        severity: Severity::Blocking,
                        path: Some(plugin.uplugin_path.display().to_string()),
                        message: format!(
                            "RunUAT BuildPlugin compilation failed on UE {} (exit code {}).",
                            r.engine_version, r.exit_code
                        ),
                        fix: "Fix the compiler/UAT errors shown above and re-run `ucli fab check --build`.".into(),
                    });
                }
                build_results.push(r);
            }
        }
        Err(err) => {
            findings.push(FabFinding {
                rule_id: "FAB-ENG-003".into(),
                severity: Severity::Blocking,
                path: Some(plugin.uplugin_path.display().to_string()),
                message: format!("Failed to invoke plugin build: {err}"),
                fix: "Verify RunUAT.bat exists and the engine installation is complete.".into(),
            });
        }
    }
}

pub fn print_fab_report(report: &FabCheckReport) {
    println!(
        "{} {}  {}",
        style("▸").cyan().bold(),
        style("Fab Code Plugin Preflight").bold(),
        style(format!(
            "({}, reviewed {})",
            report.ruleset_version, report.reviewed_at
        ))
        .dim()
    );
    println!(
        "  {} {} ({})",
        style("Target :").dim(),
        report.target.display(),
        report.target_kind
    );
    if let Some(ref name) = report.plugin_name {
        println!("  {} {}", style("Plugin :").dim(), style(name).bold());
    }

    println!("\n{}", style("Findings:").cyan().bold());
    for f in &report.findings {
        let badge = match f.severity {
            Severity::Blocking => style("BLOCK").red().bold().to_string(),
            Severity::Warning => style("WARN ").yellow().bold().to_string(),
            Severity::Info => style("INFO ").cyan().to_string(),
        };
        let path_str = f
            .path
            .as_deref()
            .map(|p| format!(" [{}]", p))
            .unwrap_or_default();
        println!(
            "  {} {}{} — {}",
            badge,
            style(&f.rule_id).bold(),
            style(path_str).dim(),
            f.message
        );
        if f.severity != Severity::Info {
            println!("        {} {}", style("Fix:").dim(), f.fix);
        }
    }

    if !report.build_results.is_empty() {
        println!("\n{}", style("Build Verification:").cyan().bold());
        for r in &report.build_results {
            let badge = if r.success {
                style("PASS").green().bold().to_string()
            } else {
                style("FAIL").red().bold().to_string()
            };
            println!("  {} UE {} ({} ms)", badge, r.engine_version, r.duration_ms);
        }
    }

    println!(
        "\n{}",
        style("Manual Publisher Review Checklist:").cyan().bold()
    );
    for m in &report.manual_checks {
        println!(
            "  {} {} — {}",
            style("☐").dim(),
            style(&m.title).bold(),
            m.detail
        );
    }

    let summary_badge = if report.passed {
        style("PASSED").green().bold()
    } else {
        style("FAILED").red().bold()
    };
    println!(
        "\nResult: {} ({} blocking, {} warning, {} info)",
        summary_badge, report.blocking_count, report.warning_count, report.info_count
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let f = File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        for (name, data) in entries {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
    }

    #[test]
    fn valid_zip_passes_preflight() {
        let tmp = std::env::temp_dir().join(format!("ucli_fab_valid_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let zip_path = tmp.join("ValidPlugin_UE5.8.zip");
        let uplugin = br#"{
            "FileVersion": 3,
            "Version": 1,
            "VersionName": "1.0",
            "FriendlyName": "ValidPlugin",
            "Description": "Test plugin",
            "Category": "Gameplay",
            "CreatedBy": "Test",
            "CanContainContent": false,
            "Installed": false,
            "Modules": [{ "Name": "ValidPlugin", "Type": "Runtime", "LoadingPhase": "Default" }]
        }"#;
        make_zip(
            &zip_path,
            &[
                ("ValidPlugin/ValidPlugin.uplugin", uplugin),
                (
                    "ValidPlugin/Source/ValidPlugin/ValidPlugin.Build.cs",
                    b"// rules",
                ),
                ("ValidPlugin/Resources/Icon128.png", b"png"),
            ],
        );

        let report = run_fab_check(
            &FabCheckOptions {
                target: Some(zip_path),
                ..Default::default()
            },
            &UserConfig::default(),
            false,
        )
        .unwrap();

        assert!(
            report.passed,
            "Expected valid ZIP to pass, findings: {:?}",
            report.findings
        );
        assert_eq!(report.blocking_count, 0);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn invalid_zip_with_binaries_and_missing_build_cs_fails() {
        let tmp = std::env::temp_dir().join(format!("ucli_fab_invalid_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let zip_path = tmp.join("BadPlugin.zip");
        let uplugin = br#"{
            "FileVersion": 3,
            "Installed": true,
            "Modules": [{ "Name": "MissingMod", "Type": "Runtime", "LoadingPhase": "Default" }]
        }"#;
        make_zip(
            &zip_path,
            &[
                ("BadPlugin/BadPlugin.uplugin", uplugin),
                ("BadPlugin/Source/Other/Other.cpp", b"// cpp"),
                ("BadPlugin/Binaries/Win64/test.dll", b"dll"),
            ],
        );

        let report = run_fab_check(
            &FabCheckOptions {
                target: Some(zip_path),
                ..Default::default()
            },
            &UserConfig::default(),
            false,
        )
        .unwrap();

        assert!(!report.passed);
        assert!(report.findings.iter().any(|f| f.rule_id == "FAB-ZIP-006"));
        assert!(report
            .findings
            .iter()
            .any(|f| f.rule_id == "FAB-STRUCT-002"));
        assert!(report.findings.iter().any(|f| f.rule_id == "FAB-DESC-004"));
        let _ = fs::remove_dir_all(&tmp);
    }
}
