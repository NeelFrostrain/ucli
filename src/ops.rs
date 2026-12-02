// Copyright (c) 2026 NeelFrostrain. All rights reserved.

use crate::engine::clean_canonical;
use crate::resolver::{ProjectTarget, ResolvedContext, TargetKind};
use crate::runner::{execute_plan, ExecutionPlan, ExecutionResult};
use dialoguer::Select;
use serde::Deserialize;
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct CompileOptions {
    pub target: Option<String>,
    pub config: String,
    pub platform: String,
    pub warnings_as_errors: bool,
    pub clean: bool,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            target: None,
            config: "Development".into(),
            platform: default_platform().into(),
            warnings_as_errors: false,
            clean: false,
        }
    }
}

pub fn default_platform() -> &'static str {
    if cfg!(target_os = "windows") {
        "Win64"
    } else if cfg!(target_os = "macos") {
        "Mac"
    } else {
        "Linux"
    }
}

pub fn select_compile_target<'a>(
    targets: &'a [ProjectTarget],
    requested: Option<&str>,
    has_cpp_modules: bool,
    interactive: bool,
) -> Result<&'a ProjectTarget, String> {
    if targets.is_empty() {
        if !has_cpp_modules {
            return Err(
                "This appears to be a Blueprint-only project (no Source/*.Target.cs and no C++ Modules in .uproject).\n\
                 Blueprint-only projects do not have a project-owned C++ target to compile directly; use `ucli package` or `ucli open`."
                    .into(),
            );
        }
        return Err(
            "No *.Target.cs files found in Source/. Run `ucli targets list` or verify your project's Source/ directory."
                .into(),
        );
    }

    if let Some(req) = requested {
        let lower = req.trim().to_ascii_lowercase();
        // Exact target name match first
        if let Some(t) = targets.iter().find(|t| t.name.eq_ignore_ascii_case(req)) {
            return Ok(t);
        }
        // Kind alias match: game, editor, client, server
        let kind_filter = match lower.as_str() {
            "editor" => Some(TargetKind::Editor),
            "game" => Some(TargetKind::Game),
            "client" => Some(TargetKind::Client),
            "server" => Some(TargetKind::Server),
            _ => None,
        };
        if let Some(kind) = kind_filter {
            let matches: Vec<&ProjectTarget> = targets.iter().filter(|t| t.kind == kind).collect();
            return pick_target_from_matches(&matches, req, interactive);
        }
        let available: Vec<String> = targets.iter().map(|t| t.name.clone()).collect();
        return Err(format!(
            "Target '{req}' not found. Available targets: {}",
            available.join(", ")
        ));
    }

    // Default: project's Editor target
    let editors: Vec<&ProjectTarget> = targets
        .iter()
        .filter(|t| t.kind == TargetKind::Editor)
        .collect();
    if !editors.is_empty() {
        return pick_target_from_matches(&editors, "Editor", interactive);
    }

    let all_refs: Vec<&ProjectTarget> = targets.iter().collect();
    pick_target_from_matches(&all_refs, "default", interactive)
}

fn pick_target_from_matches<'a>(
    matches: &[&'a ProjectTarget],
    label: &str,
    interactive: bool,
) -> Result<&'a ProjectTarget, String> {
    match matches.len() {
        0 => Err(format!("No {label} target found in Source/*.Target.cs")),
        1 => Ok(matches[0]),
        _ => {
            if interactive && std::io::stdin().is_terminal() {
                let items: Vec<String> = matches
                    .iter()
                    .map(|t| format!("{} ({})", t.name, t.kind))
                    .collect();
                let idx = Select::new()
                    .with_prompt(format!("Multiple {label} targets found; select one"))
                    .items(&items)
                    .default(0)
                    .interact()
                    .map_err(|e| e.to_string())?;
                Ok(matches[idx])
            } else {
                let names: Vec<String> = matches.iter().map(|t| t.name.clone()).collect();
                Err(format!(
                    "Multiple {label} targets found ({}); pass `--target <NAME>`.",
                    names.join(", ")
                ))
            }
        }
    }
}

pub fn build_compile_plan(
    ctx: &ResolvedContext,
    opts: &CompileOptions,
    interactive: bool,
) -> Result<ExecutionPlan, String> {
    let build_bat = ctx.engine.capabilities.build_bat.as_ref().ok_or_else(|| {
        format!(
            "Engine '{}' at '{}' does not have Build.bat / Build.sh (cannot compile).",
            ctx.engine.version,
            ctx.engine.path.display()
        )
    })?;

    let target = select_compile_target(
        &ctx.project.targets,
        opts.target.as_deref(),
        ctx.project.has_cpp_modules,
        interactive,
    )?;

    let mut args = vec![
        target.name.clone(),
        opts.platform.clone(),
        opts.config.clone(),
        ctx.project.path.display().to_string(),
        "-WaitMutex".into(),
        "-FromMsBuild".into(),
    ];
    if opts.warnings_as_errors {
        args.push("-WarningsAsErrors".into());
    }
    if opts.clean {
        args.push("-Clean".into());
    }

    Ok(ExecutionPlan {
        action: format!(
            "compile {} ({} {})",
            target.name, opts.platform, opts.config
        ),
        project: ctx.project.path.clone(),
        engine_version: ctx.engine.version.clone(),
        engine_path: ctx.engine.path.clone(),
        engine_reason: ctx.engine_reason.clone(),
        executable: build_bat.clone(),
        args,
        working_dir: ctx.project.dir.clone(),
        output_paths: vec![],
        is_batch: cfg!(target_os = "windows"),
    })
}

pub fn build_generate_plan(ctx: &ResolvedContext) -> Result<ExecutionPlan, String> {
    let gpf = ctx
        .engine
        .capabilities
        .generate_project_files_bat
        .as_ref()
        .ok_or_else(|| {
            format!(
                "GenerateProjectFiles script not found in engine '{}'",
                ctx.engine.path.display()
            )
        })?;

    let args = vec![
        format!("-project={}", ctx.project.path.display()),
        "-game".into(),
        "-engine".into(),
    ];

    Ok(ExecutionPlan {
        action: "generate project files".into(),
        project: ctx.project.path.clone(),
        engine_version: ctx.engine.version.clone(),
        engine_path: ctx.engine.path.clone(),
        engine_reason: ctx.engine_reason.clone(),
        executable: gpf.clone(),
        args,
        working_dir: ctx.project.dir.clone(),
        output_paths: vec![],
        is_batch: cfg!(target_os = "windows"),
    })
}

pub fn build_test_plan(
    ctx: &ResolvedContext,
    filter: &str,
    report_dir: Option<PathBuf>,
) -> Result<(ExecutionPlan, PathBuf), String> {
    let editor_cmd = ctx
        .engine
        .capabilities
        .editor_cmd_exe
        .as_ref()
        .ok_or_else(|| {
            format!(
                "UnrealEditor-Cmd.exe / UE4Editor-Cmd.exe not found in '{}'",
                ctx.engine.path.display()
            )
        })?;

    let out_dir = report_dir.unwrap_or_else(|| ctx.project.dir.join("Saved").join("TestReports"));

    let args = vec![
        ctx.project.path.display().to_string(),
        format!("-ExecCmds=Automation RunTests {filter}; Quit"),
        "-unattended".into(),
        "-nullrhi".into(),
        "-nosplash".into(),
        "-log".into(),
        format!("-ReportExportPath={}", out_dir.display()),
    ];

    let plan = ExecutionPlan {
        action: format!("test '{filter}'"),
        project: ctx.project.path.clone(),
        engine_version: ctx.engine.version.clone(),
        engine_path: ctx.engine.path.clone(),
        engine_reason: ctx.engine_reason.clone(),
        executable: editor_cmd.clone(),
        args,
        working_dir: ctx.project.dir.clone(),
        output_paths: vec![out_dir.clone()],
        is_batch: false,
    };

    Ok((plan, out_dir))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AutomationReport {
    #[serde(default)]
    succeeded: usize,
    #[serde(default)]
    succeeded_with_warnings: usize,
    #[serde(default)]
    failed: usize,
    #[serde(default)]
    not_run: usize,
    #[serde(default)]
    tests: Vec<serde_json::Value>,
}

/// Validates Unreal's exported `index.json` automation report:
/// detects failures, missing report files, and filters that matched zero tests.
pub fn validate_test_report(report_dir: &Path, filter: &str) -> Result<String, String> {
    let index = report_dir.join("index.json");
    if !index.is_file() {
        return Err(format!(
            "Automation report missing at '{}'. Unreal may have crashed or failed to start.",
            index.display()
        ));
    }
    let raw = fs::read_to_string(&index)
        .map_err(|e| format!("Failed to read test report '{}': {e}", index.display()))?;
    let report: AutomationReport = serde_json::from_str(&raw)
        .map_err(|e| format!("Failed to parse test report '{}': {e}", index.display()))?;

    let total = report.succeeded + report.succeeded_with_warnings + report.failed;
    if total == 0 && report.tests.is_empty() {
        return Err(format!(
            "Automation filter '{filter}' matched 0 tests (report: {}).",
            index.display()
        ));
    }
    if report.failed > 0 {
        return Err(format!(
            "Automation tests failed: {} failed, {} passed ({} with warnings), {} not run. Report: {}",
            report.failed,
            report.succeeded,
            report.succeeded_with_warnings,
            report.not_run,
            index.display()
        ));
    }
    Ok(format!(
        "Automation tests passed: {} succeeded ({} with warnings), {} not run.",
        report.succeeded + report.succeeded_with_warnings,
        report.succeeded_with_warnings,
        report.not_run
    ))
}

pub fn run_test_with_report(
    ctx: &ResolvedContext,
    filter: &str,
    report_dir: Option<PathBuf>,
    dry_run: bool,
    json_mode: bool,
    timeout_secs: Option<u64>,
) -> Result<ExecutionResult, String> {
    let (plan, out_dir) = build_test_plan(ctx, filter, report_dir)?;
    if !dry_run {
        // Clear stale index.json so we don't accidentally read an old report
        let stale_index = out_dir.join("index.json");
        if stale_index.is_file() {
            let _ = fs::remove_file(&stale_index);
        }
        fs::create_dir_all(&out_dir)
            .map_err(|e| format!("Failed to create report dir '{}': {e}", out_dir.display()))?;
    }

    let res = execute_plan(plan, dry_run, json_mode, true, timeout_secs)?;
    if dry_run {
        return Ok(res);
    }
    if res.timed_out {
        return Err("Automation test run timed out".into());
    }

    let summary = validate_test_report(&out_dir, filter)?;
    if !json_mode {
        println!("{summary}");
    } else {
        eprintln!("{summary}");
    }

    if res.exit_code != 0 {
        return Err(format!(
            "UnrealEditor-Cmd exited with code {}",
            res.exit_code
        ));
    }
    Ok(res)
}

pub fn build_cook_plan(
    ctx: &ResolvedContext,
    platform: &str,
    config: &str,
) -> Result<ExecutionPlan, String> {
    let uat = ctx
        .engine
        .capabilities
        .run_uat_bat
        .as_ref()
        .ok_or_else(|| format!("RunUAT script not found in '{}'", ctx.engine.path.display()))?;

    let args = vec![
        "BuildCookRun".into(),
        format!("-project={}", ctx.project.path.display()),
        "-noP4".into(),
        format!("-platform={platform}"),
        format!("-clientconfig={config}"),
        "-cook".into(),
        "-skipstage".into(),
        "-utf8output".into(),
    ];

    Ok(ExecutionPlan {
        action: format!("cook ({platform} {config})"),
        project: ctx.project.path.clone(),
        engine_version: ctx.engine.version.clone(),
        engine_path: ctx.engine.path.clone(),
        engine_reason: ctx.engine_reason.clone(),
        executable: uat.clone(),
        args,
        working_dir: ctx.project.dir.clone(),
        output_paths: vec![ctx.project.dir.join("Saved").join("Cooked")],
        is_batch: cfg!(target_os = "windows"),
    })
}

pub fn build_package_plan(
    ctx: &ResolvedContext,
    platform: &str,
    config: &str,
    output_dir: Option<PathBuf>,
) -> Result<ExecutionPlan, String> {
    let uat = ctx
        .engine
        .capabilities
        .run_uat_bat
        .as_ref()
        .ok_or_else(|| format!("RunUAT script not found in '{}'", ctx.engine.path.display()))?;

    let out = output_dir.unwrap_or_else(|| {
        ctx.project
            .dir
            .join("Saved")
            .join("Packaged")
            .join(format!("{platform}_{config}"))
    });

    let args = vec![
        "BuildCookRun".into(),
        format!("-project={}", ctx.project.path.display()),
        "-noP4".into(),
        format!("-platform={platform}"),
        format!("-clientconfig={config}"),
        "-cook".into(),
        "-allmaps".into(),
        "-build".into(),
        "-stage".into(),
        "-pak".into(),
        "-archive".into(),
        format!("-archivedirectory={}", out.display()),
        "-utf8output".into(),
    ];

    Ok(ExecutionPlan {
        action: format!("package ({platform} {config})"),
        project: ctx.project.path.clone(),
        engine_version: ctx.engine.version.clone(),
        engine_path: ctx.engine.path.clone(),
        engine_reason: ctx.engine_reason.clone(),
        executable: uat.clone(),
        args,
        working_dir: ctx.project.dir.clone(),
        output_paths: vec![out],
        is_batch: cfg!(target_os = "windows"),
    })
}

pub fn build_plugin_package_plan(
    ctx: &ResolvedContext,
    plugin_path: &Path,
    output_dir: Option<PathBuf>,
    target_platforms: Option<&str>,
) -> Result<ExecutionPlan, String> {
    let uat = ctx
        .engine
        .capabilities
        .run_uat_bat
        .as_ref()
        .ok_or_else(|| format!("RunUAT script not found in '{}'", ctx.engine.path.display()))?;

    // Resolve .uplugin whether user passed the .uplugin file or its containing directory
    let uplugin = if plugin_path.is_dir() {
        let mut found = None;
        if let Ok(entries) = fs::read_dir(plugin_path) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("uplugin") {
                    found = Some(p);
                    break;
                }
            }
        }
        found.ok_or_else(|| format!("No .uplugin found in '{}'", plugin_path.display()))?
    } else if plugin_path.is_file() {
        plugin_path.to_path_buf()
    } else {
        return Err(format!(
            "Plugin path not found: '{}'",
            plugin_path.display()
        ));
    };

    let uplugin_abs = clean_canonical(&uplugin);
    let plugin_name = uplugin_abs
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Plugin".into());

    let out = output_dir.unwrap_or_else(|| {
        ctx.project
            .dir
            .join("Saved")
            .join("PackagedPlugins")
            .join(&plugin_name)
    });

    let mut args = vec![
        "BuildPlugin".into(),
        format!("-Plugin={}", uplugin_abs.display()),
        format!("-Package={}", out.display()),
        "-Rocket".into(),
    ];
    if let Some(plats) = target_platforms {
        args.push(format!("-TargetPlatforms={plats}"));
    }

    Ok(ExecutionPlan {
        action: format!("plugin package {plugin_name}"),
        project: ctx.project.path.clone(),
        engine_version: ctx.engine.version.clone(),
        engine_path: ctx.engine.path.clone(),
        engine_reason: ctx.engine_reason.clone(),
        executable: uat.clone(),
        args,
        working_dir: ctx.project.dir.clone(),
        output_paths: vec![out],
        is_batch: cfg!(target_os = "windows"),
    })
}

pub fn build_commandlet_plan(
    ctx: &ResolvedContext,
    name: &str,
    extra_args: &[String],
) -> Result<ExecutionPlan, String> {
    let editor_cmd = ctx
        .engine
        .capabilities
        .editor_cmd_exe
        .as_ref()
        .ok_or_else(|| {
            format!(
                "UnrealEditor-Cmd.exe / UE4Editor-Cmd.exe not found in '{}'",
                ctx.engine.path.display()
            )
        })?;

    let mut args = vec![
        ctx.project.path.display().to_string(),
        format!("-run={name}"),
        "-unattended".into(),
        "-nosplash".into(),
    ];
    args.extend(extra_args.iter().cloned());

    Ok(ExecutionPlan {
        action: format!("commandlet {name}"),
        project: ctx.project.path.clone(),
        engine_version: ctx.engine.version.clone(),
        engine_path: ctx.engine.path.clone(),
        engine_reason: ctx.engine_reason.clone(),
        executable: editor_cmd.clone(),
        args,
        working_dir: ctx.project.dir.clone(),
        output_paths: vec![],
        is_batch: false,
    })
}
