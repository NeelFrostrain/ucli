// Copyright (c) 2026 NeelFrostrain. All rights reserved.

pub mod config;
pub mod engine;
pub mod fab;
pub mod ops;
pub mod plugin;
pub mod resolver;
pub mod runner;
pub mod settings;
pub mod updater;

use clap::{Args, CommandFactory, Parser, Subcommand};
use clap_complete::{generate, Shell};
use config::{build_launch_args, LaunchConfig, Preset, Rhi, Scalability, TriState};
use console::style;
use dialoguer::{theme::ColorfulTheme, Select};
use engine::{clean_canonical, discover_engines};
use fab::{print_fab_report, run_fab_check, FabCheckOptions};
use ops::{
    build_commandlet_plan, build_compile_plan, build_cook_plan, build_generate_plan,
    build_package_plan, build_plugin_package_plan, default_platform, run_test_with_report,
    CompileOptions,
};
use plugin::{
    build_plugin_for_engines, print_plugin_build_summary, resolve_plugin, resolve_plugin_engines,
    PluginBuildOptions,
};
use resolver::{resolve_context, resolve_project};
use runner::{execute_plan, ExecutionPlan};
use settings::{LastLaunchChoice, LaunchHistory, UserConfig, WorkflowStep};
use std::fs;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;
use updater::{run_update, UpdateOptions};

#[derive(Parser)]
#[command(
    name = "ucli",
    version,
    about = "Windows-first Unreal Engine CLI: discover engines, launch projects, compile targets, run tests, and package builds/plugins",
    after_help = "\
EXAMPLES:
  ue                                    Interactive prompt: choose clean/build/open & preset
  ue open -low                          Open nearest .uproject with Low preset (keeps RHI)
  ue open -default                      Open with zero preset overrides
  ue open -perf --build                 Build Editor target first, then open with Performance preset
  ue open -low --clean                  Clean build Editor target, then open with Low preset
  ue rebuild -low                       Clean build Editor target and open with Low preset
  ue compile --target game --config Shipping
  ue doctor                             Show resolved project, engine, targets & capabilities
  ue engines list                       List all discovered Unreal Engine installations
  ucli plugin compile --engine 5.8      Compile plugin from inside its own directory
  ucli plugin compile .\\Plugins\\HealthSystem --engine 5.7 --engine 5.8
  ucli fab check .\\Plugins\\HealthSystem --build --engine 5.8
  ucli fab check .\\HealthSystem_UE5.8.zip"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    #[command(flatten)]
    global: GlobalOpts,
}

#[derive(Args, Clone, Default)]
struct GlobalOpts {
    /// Print machine-readable JSON output to stdout (human progress goes to stderr)
    #[arg(long, global = true)]
    json: bool,

    /// Skip interactive prompts (fail on ambiguity instead of prompting)
    #[arg(short = 'y', long, global = true)]
    non_interactive: bool,
}

#[derive(Subcommand)]
enum Commands {
    /// Open an Unreal project in the editor (compatibility alias: launch)
    #[command(visible_alias = "launch")]
    Open(OpenArgs),

    /// Clean-build the Editor target and launch (alias: clean-build)
    #[command(visible_alias = "clean-build")]
    Rebuild(RebuildArgs),

    /// Manage and inspect discovered Unreal Engine installations
    Engines {
        #[command(subcommand)]
        action: EngineAction,
    },

    /// Compatibility alias for `engines list`
    #[command(hide = true)]
    ListEngines,

    /// Inspect resolved project, engine, capabilities, and potential issues
    Doctor(DoctorArgs),

    /// List available C++ targets (.Target.cs) for a project
    Targets {
        #[command(subcommand)]
        action: TargetAction,
    },

    /// Compile a project target using UnrealBuildTool
    Compile(CompileArgs),

    /// Generate IDE project files for the project
    Generate(ProjectEngineArgs),

    /// Run Unreal automation tests with report validation
    Test(TestArgs),

    /// Cook project content via AutomationTool BuildCookRun
    Cook(CookArgs),

    /// Build, cook, stage, and package a project via AutomationTool BuildCookRun
    Package(PackageArgs),

    /// Plugin operations (compile or package .uplugin via RunUAT BuildPlugin)
    Plugin {
        #[command(subcommand)]
        action: PluginAction,
    },

    /// Fab submission preflight checks for Unreal Engine code plugins
    Fab {
        #[command(subcommand)]
        action: FabAction,
    },

    /// Run an Unreal commandlet
    Commandlet(CommandletArgs),

    /// Run a named workflow defined in .ucli.toml (e.g. `ucli run ci`)
    Run(RunWorkflowArgs),

    /// List built-in LaunchConfig presets
    Presets {
        #[command(subcommand)]
        action: PresetAction,
    },

    /// Compatibility alias for `presets list`
    #[command(hide = true)]
    ListPresets,

    /// Generate shell completion scripts
    Completions {
        /// Target shell (powershell, bash, zsh, fish, elvish)
        #[arg(value_enum)]
        shell: Shell,
    },

    /// Check for updates or self-update ucli & ue (from GitHub Releases or local source)
    Update(UpdateArgs),
}

#[derive(Subcommand)]
enum EngineAction {
    /// List all discovered Unreal Engine installations and their capabilities
    List,
    /// Register an engine installation with an alias in per-user config
    Add { alias: String, path: PathBuf },
    /// Remove a user-registered engine alias
    Remove { alias: String },
}

#[derive(Subcommand)]
enum TargetAction {
    /// List discovered *.Target.cs targets for the project
    List(ProjectEngineArgs),
}

#[derive(Subcommand)]
enum PluginAction {
    /// Compile/validate one .uplugin via RunUAT BuildPlugin (no distribution ZIP)
    Compile(PluginCompileArgs),
    /// Package a .uplugin using RunUAT BuildPlugin
    Package(PluginPackageArgs),
}

#[derive(Subcommand)]
enum FabAction {
    /// Run local Fab submission preflight checks on a plugin folder or ZIP
    Check(FabCheckArgs),
}

#[derive(Subcommand)]
enum PresetAction {
    /// List all built-in presets
    List,
}

#[derive(Args, Clone, Default)]
struct ProjectEngineArgs {
    /// Path to .uproject, directory, or project alias (walks up from cwd if omitted)
    #[arg(value_name = "PROJECT")]
    project: Option<String>,

    /// Engine version, alias, GUID, or path
    #[arg(short, long, value_name = "ENGINE")]
    engine: Option<String>,

    /// Print the execution plan without running
    #[arg(long)]
    dry_run: bool,
}

#[derive(Args, Clone, Default)]
struct DoctorArgs {
    /// Path to .uproject, directory, or project alias
    #[arg(value_name = "PROJECT")]
    project: Option<String>,

    /// Override engine version, alias, GUID, or path
    #[arg(short, long, value_name = "ENGINE")]
    engine: Option<String>,
}

#[derive(Args, Clone, Default)]
#[command(after_help = "\
PRESET SHORTCUTS (single-dash or double-dash):
  -default           Open with project's normal settings (zero overrides)
  -low               Low scalability, expensive features off, keep RHI
  -high              High scalability, project/explicit feature overrides
  -skeleton          Everything off, lowest scalability, platform-safe RHI
  -perf              Lean high-FPS preset (also -performance)
  -balanced          Modern GI/shadows on, cosmetic post-process off
  -cinematic         Max quality for screenshots/trailers
  -raytrace          Hardware ray tracing (DX12) showcase (also -raytrace-showcase)
  -headless          Headless CI (-nullrhi -nosound -unattended) (also -headless-ci)

EXAMPLES:
  ue open -low
  ue open --last
  ue open -perf --build
  ue open -low --clean
  ue open --preset balanced --rhi dx12 -- -log -ResX=1280")]
struct OpenArgs {
    /// Path to .uproject, directory, or project alias
    #[arg(value_name = "PROJECT")]
    project: Option<String>,

    /// Engine version, alias, GUID, or path
    #[arg(short, long, value_name = "ENGINE")]
    engine: Option<String>,

    /// Repeat the last launch mode, preset, and RHI used for this project (also -last)
    #[arg(long)]
    last: bool,

    /// Shortcut preset: default (zero overrides; also accepts -default)
    #[arg(long)]
    default: bool,

    /// Shortcut preset: low scalability & reduced rendering cost (also accepts -low)
    #[arg(long)]
    low: bool,

    /// Shortcut preset: high scalability (also accepts -high)
    #[arg(long)]
    high: bool,

    /// Shortcut preset: skeleton (also accepts -skeleton)
    #[arg(long)]
    skeleton: bool,

    /// Shortcut preset: performance (also accepts -performance / -perf)
    #[arg(long, visible_alias = "perf")]
    performance: bool,

    /// Shortcut preset: balanced (also accepts -balanced)
    #[arg(long)]
    balanced: bool,

    /// Shortcut preset: cinematic (also accepts -cinematic)
    #[arg(long)]
    cinematic: bool,

    /// Shortcut preset: raytrace-showcase (also accepts -raytrace-showcase / -raytrace)
    #[arg(long = "raytrace-showcase", visible_alias = "raytrace")]
    raytrace_showcase: bool,

    /// Shortcut preset: headless-ci (also accepts -headless-ci / -headless)
    #[arg(long = "headless-ci", visible_alias = "headless")]
    headless_ci: bool,

    /// Named LaunchConfig preset (or custom profile in .ucli.toml)
    #[arg(short, long, value_name = "PRESET")]
    preset: Option<String>,

    /// Load a LaunchConfig JSON file
    #[arg(short, long, value_name = "FILE")]
    config: Option<PathBuf>,

    /// Save the resolved LaunchConfig to a JSON file
    #[arg(long, value_name = "FILE")]
    save_config: Option<PathBuf>,

    /// Compile the Editor target first and open only if compilation succeeds
    #[arg(long)]
    build: bool,

    /// Clean-build the Editor target first and open only if compilation succeeds
    #[arg(long, visible_alias = "clean-build")]
    clean: bool,

    /// Force interactive prompt for build mode and preset
    #[arg(short = 'i', long)]
    interactive: bool,

    // ── Graphics API & Scalability ──────────────────────────────────────────
    #[arg(long, value_enum)]
    rhi: Option<Rhi>,

    #[arg(long, value_enum)]
    scalability: Option<Scalability>,

    // ── TriState rendering overrides (inherit|on|off|true|false) ────────────
    #[arg(long, value_name = "STATE")]
    lumen: Option<TriState>,
    #[arg(long, value_name = "STATE")]
    nanite: Option<TriState>,
    #[arg(long, value_name = "STATE")]
    vsm: Option<TriState>,
    #[arg(long, value_name = "STATE")]
    ray_tracing: Option<TriState>,
    #[arg(long, value_name = "STATE")]
    ssr: Option<TriState>,
    #[arg(long, value_name = "STATE")]
    taa: Option<TriState>,
    #[arg(long, value_name = "STATE")]
    bloom: Option<TriState>,
    #[arg(long, value_name = "STATE")]
    ambient_occlusion: Option<TriState>,
    #[arg(long, value_name = "STATE")]
    motion_blur: Option<TriState>,
    #[arg(long, value_name = "STATE")]
    lens_flare: Option<TriState>,
    #[arg(long, value_name = "STATE")]
    auto_exposure: Option<TriState>,
    #[arg(long, value_name = "STATE")]
    depth_of_field: Option<TriState>,

    // ── Startup flags ───────────────────────────────────────────────────────
    #[arg(long)]
    no_splash: bool,
    #[arg(long)]
    no_loading_screen: bool,
    #[arg(long)]
    no_shader_compile: bool,
    #[arg(long)]
    unattended: bool,

    #[arg(long, value_name = "ARGS")]
    extra_args: Option<String>,

    /// Print the execution plan without launching
    #[arg(long)]
    dry_run: bool,

    /// Wait for the editor process to exit
    #[arg(short, long)]
    wait: bool,

    /// Extra Unreal Engine arguments passed after `--`
    #[arg(last = true, value_name = "UE_ARGS")]
    passthrough: Vec<String>,
}

#[derive(Args, Clone, Default)]
struct RebuildArgs {
    #[command(flatten)]
    open: OpenArgs,

    /// Only clean-build; do not open the editor afterward
    #[arg(long)]
    no_open: bool,
}

#[derive(Args, Clone)]
struct CompileArgs {
    /// Target name or kind (editor, game, client, server)
    #[arg(short, long, value_name = "TARGET")]
    target: Option<String>,

    /// Build configuration (Debug, DebugGame, Development, Shipping, Test)
    #[arg(short, long, default_value = "Development")]
    config: String,

    /// Target platform
    #[arg(long, default_value = default_platform())]
    platform: String,

    /// Treat compiler warnings as errors
    #[arg(long)]
    warnings_as_errors: bool,

    /// Perform a clean build (-Clean)
    #[arg(long)]
    clean: bool,

    #[arg(short, long, value_name = "PROJECT")]
    project: Option<String>,

    #[arg(short, long, value_name = "ENGINE")]
    engine: Option<String>,

    #[arg(long)]
    dry_run: bool,
}

#[derive(Args, Clone)]
struct TestArgs {
    /// Automation test filter (e.g. MultiplayerKit)
    filter: String,

    /// Report export directory (defaults to <ProjectDir>/Saved/TestReports)
    #[arg(long, value_name = "DIR")]
    report_dir: Option<PathBuf>,

    /// Optional timeout in seconds
    #[arg(long)]
    timeout: Option<u64>,

    #[arg(short, long, value_name = "PROJECT")]
    project: Option<String>,

    #[arg(short, long, value_name = "ENGINE")]
    engine: Option<String>,

    #[arg(long)]
    dry_run: bool,
}

#[derive(Args, Clone)]
struct CookArgs {
    #[arg(long, default_value = default_platform())]
    platform: String,

    #[arg(short, long, default_value = "Development")]
    config: String,

    #[arg(short, long, value_name = "PROJECT")]
    project: Option<String>,

    #[arg(short, long, value_name = "ENGINE")]
    engine: Option<String>,

    #[arg(long)]
    dry_run: bool,
}

#[derive(Args, Clone)]
struct PackageArgs {
    #[arg(long, default_value = default_platform())]
    platform: String,

    #[arg(short, long, default_value = "Development")]
    config: String,

    #[arg(short, long, value_name = "DIR")]
    output: Option<PathBuf>,

    #[arg(short, long, value_name = "PROJECT")]
    project: Option<String>,

    #[arg(short, long, value_name = "ENGINE")]
    engine: Option<String>,

    #[arg(long)]
    dry_run: bool,
}

#[derive(Args, Clone)]
#[command(after_help = "\
EXAMPLES:
  ucli plugin compile --engine 5.8
  ucli plugin compile .\\Plugins\\HealthSystem --engine 5.7 --engine 5.8
  ucli plugin compile .\\Plugins\\HealthSystem\\HealthSystem.uplugin --engine 5.8 --dry-run")]
struct PluginCompileArgs {
    /// Path to .uplugin file or plugin directory (walks up from cwd if omitted)
    #[arg(value_name = "PLUGIN")]
    path: Option<PathBuf>,

    /// Target Unreal Engine version(s), alias(es), or path(s) (repeatable)
    #[arg(short, long = "engine", value_name = "ENGINE")]
    engines: Vec<String>,

    /// Target platforms (defaults to Win64 on Windows)
    #[arg(long, default_value = default_platform())]
    target_platforms: String,

    /// Optional build output directory (uses a unique temp directory if omitted)
    #[arg(short, long, value_name = "DIR")]
    output: Option<PathBuf>,

    /// Print the execution plan without running RunUAT
    #[arg(long)]
    dry_run: bool,
}

#[derive(Args, Clone)]
struct PluginPackageArgs {
    /// Path to .uplugin file or plugin directory (walks up from cwd if omitted)
    #[arg(value_name = "PLUGIN")]
    path: Option<PathBuf>,

    /// Output directory (defaults to <PluginDir>/Packaged/<Plugin>_UE<Ver>)
    #[arg(short, long, value_name = "DIR")]
    output: Option<PathBuf>,

    /// Target platforms (defaults to Win64 on Windows)
    #[arg(long, default_value = default_platform())]
    target_platforms: String,

    /// Target Unreal Engine version(s), alias(es), or path(s) (repeatable)
    #[arg(short, long = "engine", value_name = "ENGINE")]
    engines: Vec<String>,

    #[arg(long)]
    dry_run: bool,
}

#[derive(Args, Clone)]
#[command(after_help = "\
EXAMPLES:
  ucli fab check
  ucli fab check .\\Plugins\\HealthSystem
  ucli fab check .\\HealthSystem_UE5.8.zip
  ucli fab check .\\Plugins\\HealthSystem --build --engine 5.7 --engine 5.8
  ucli fab check .\\Plugins\\HealthSystem --strict --json")]
struct FabCheckArgs {
    /// Path to plugin directory, .uplugin, or submission .zip (walks up from cwd if omitted)
    #[arg(value_name = "PATH")]
    target: Option<PathBuf>,

    /// Run RunUAT plugin compilation for the specified engine(s)
    #[arg(long)]
    build: bool,

    /// Target Unreal Engine version(s) for --build (repeatable)
    #[arg(short, long = "engine", value_name = "ENGINE")]
    engines: Vec<String>,

    /// Treat warnings as failures (nonzero exit code)
    #[arg(long)]
    strict: bool,
}

#[derive(Args, Clone)]
struct CommandletArgs {
    /// Commandlet name (passed as -run=<name>)
    name: String,

    #[arg(long)]
    timeout: Option<u64>,

    #[arg(short, long, value_name = "PROJECT")]
    project: Option<String>,

    #[arg(short, long, value_name = "ENGINE")]
    engine: Option<String>,

    #[arg(long)]
    dry_run: bool,

    /// Extra commandlet arguments passed after `--`
    #[arg(last = true, value_name = "ARGS")]
    args: Vec<String>,
}

#[derive(Args, Clone)]
struct RunWorkflowArgs {
    /// Workflow name defined under `[workflows.<name>]` in .ucli.toml
    workflow: String,

    #[arg(short, long, value_name = "PROJECT")]
    project: Option<String>,

    #[arg(short, long, value_name = "ENGINE")]
    engine: Option<String>,

    #[arg(long)]
    dry_run: bool,
}

#[derive(Args, Clone, Default)]
#[command(after_help = "\
EXAMPLES:
  ucli update --check --repo NeelFrostrain/ucli
  ucli update --repo NeelFrostrain/ucli --save-repo
  ucli update --from-source .\\Tools\\ucli")]
struct UpdateArgs {
    /// Only check whether a newer release is available (do not install)
    #[arg(long)]
    check: bool,

    /// GitHub repository (owner/repo) hosting releases
    #[arg(long, value_name = "OWNER/REPO")]
    repo: Option<String>,

    /// Save --repo into user config for future `ucli update` runs
    #[arg(long)]
    save_repo: bool,

    /// Rebuild and self-update from a local Cargo project directory
    #[arg(long, value_name = "PATH")]
    from_source: Option<PathBuf>,
}

/// Normalizes single-dash preset aliases (`-low`, `-default`, `-high`, `-perf`, `-skeleton`, etc.)
/// into double-dash flags before `--` so `clap` parses them cleanly.
fn normalize_single_dash_flags(raw_args: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(raw_args.len());
    let mut after_double_dash = false;
    for arg in raw_args {
        if arg == "--" {
            after_double_dash = true;
            out.push(arg);
            continue;
        }
        if !after_double_dash {
            match arg.as_str() {
                "-low" => out.push("--low".into()),
                "-default" => out.push("--default".into()),
                "-high" => out.push("--high".into()),
                "-skeleton" => out.push("--skeleton".into()),
                "-performance" => out.push("--performance".into()),
                "-perf" => out.push("--perf".into()),
                "-balanced" => out.push("--balanced".into()),
                "-cinematic" => out.push("--cinematic".into()),
                "-raytrace-showcase" => out.push("--raytrace-showcase".into()),
                "-raytrace" => out.push("--raytrace".into()),
                "-headless-ci" => out.push("--headless-ci".into()),
                "-headless" => out.push("--headless".into()),
                "-clean" => out.push("--clean".into()),
                "-build" => out.push("--build".into()),
                "-last" => out.push("--last".into()),
                _ => out.push(arg),
            }
        } else {
            out.push(arg);
        }
    }
    out
}

pub fn main_entry() -> ExitCode {
    let normalized = normalize_single_dash_flags(std::env::args().collect());
    let cli = Cli::parse_from(normalized);
    let json_mode = cli.global.json;
    let interactive = !cli.global.non_interactive && std::io::stdin().is_terminal();

    let result = dispatch(cli, interactive);

    match result {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            if json_mode {
                let err_json = serde_json::json!({ "ok": false, "error": e });
                println!("{}", serde_json::to_string_pretty(&err_json).unwrap());
            } else {
                eprintln!("Error: {e}");
            }
            ExitCode::FAILURE
        }
    }
}

fn dispatch(cli: Cli, interactive: bool) -> Result<u8, String> {
    let json_mode = cli.global.json;
    let user_cfg = UserConfig::load();

    let Some(cmd) = cli.command else {
        // Default: `ue` / `ucli` with no subcommand opens interactive launcher prompt
        let mut args = OpenArgs::default();
        if interactive {
            args.interactive = true;
        }
        return cmd_open(args, &user_cfg, interactive, json_mode);
    };

    match cmd {
        Commands::Open(args) => cmd_open(args, &user_cfg, interactive, json_mode),
        Commands::Rebuild(args) => {
            let mut open_args = args.open;
            open_args.clean = true;
            if args.no_open {
                let ctx = resolve_context(
                    open_args.project.as_deref(),
                    open_args.engine.as_deref(),
                    &user_cfg,
                    interactive,
                )?;
                let opts = CompileOptions {
                    clean: true,
                    ..Default::default()
                };
                let plan = build_compile_plan(&ctx, &opts, interactive)?;
                let res = execute_plan(plan, open_args.dry_run, json_mode, true, None)?;
                if json_mode {
                    println!("{}", serde_json::to_string_pretty(&res).unwrap());
                }
                return Ok(res.exit_code as u8);
            }
            cmd_open(open_args, &user_cfg, interactive, json_mode)
        }
        Commands::Engines { action } => match action {
            EngineAction::List => cmd_engines_list(&user_cfg, json_mode),
            EngineAction::Add { alias, path } => cmd_engines_add(alias, path, json_mode),
            EngineAction::Remove { alias } => cmd_engines_remove(&alias, json_mode),
        },
        Commands::ListEngines => cmd_engines_list(&user_cfg, json_mode),
        Commands::Doctor(args) => cmd_doctor(args, &user_cfg, interactive, json_mode),
        Commands::Targets { action } => match action {
            TargetAction::List(args) => cmd_targets_list(args, &user_cfg, interactive, json_mode),
        },
        Commands::Compile(args) => cmd_compile(args, &user_cfg, interactive, json_mode),
        Commands::Generate(args) => cmd_generate(args, &user_cfg, interactive, json_mode),
        Commands::Test(args) => cmd_test(args, &user_cfg, interactive, json_mode),
        Commands::Cook(args) => cmd_cook(args, &user_cfg, interactive, json_mode),
        Commands::Package(args) => cmd_package(args, &user_cfg, interactive, json_mode),
        Commands::Plugin { action } => match action {
            PluginAction::Compile(args) => {
                cmd_plugin_compile(args, &user_cfg, interactive, json_mode)
            }
            PluginAction::Package(args) => {
                cmd_plugin_package(args, &user_cfg, interactive, json_mode)
            }
        },
        Commands::Fab { action } => match action {
            FabAction::Check(args) => cmd_fab_check(args, &user_cfg, interactive, json_mode),
        },
        Commands::Commandlet(args) => cmd_commandlet(args, &user_cfg, interactive, json_mode),
        Commands::Run(args) => cmd_run_workflow(args, &user_cfg, interactive, json_mode),
        Commands::Presets { action } => match action {
            PresetAction::List => cmd_presets_list(json_mode),
        },
        Commands::ListPresets => cmd_presets_list(json_mode),
        Commands::Completions { shell } => {
            let mut app = Cli::command();
            generate(shell, &mut app, "ucli", &mut std::io::stdout());
            Ok(0)
        }
        Commands::Update(args) => {
            let mut cfg = user_cfg;
            let outcome = run_update(
                &UpdateOptions {
                    check_only: args.check,
                    repo: args.repo,
                    save_repo: args.save_repo,
                    from_source: args.from_source,
                    yes: cli.global.non_interactive,
                    json_mode,
                },
                &mut cfg,
            )?;
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&outcome).unwrap());
            }
            Ok(0)
        }
    }
}

fn cmd_engines_list(user_cfg: &UserConfig, json_mode: bool) -> Result<u8, String> {
    let engines = discover_engines(user_cfg);
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&engines).unwrap());
        return Ok(0);
    }
    if engines.is_empty() {
        println!("No Unreal Engine installations discovered.");
        return Ok(0);
    }
    println!(
        "{} ({}):",
        style("Discovered Unreal Engine installations")
            .cyan()
            .bold(),
        engines.len()
    );
    for eng in &engines {
        let status = if eng.is_stale {
            style(" [STALE]").red().bold().to_string()
        } else {
            style(" ●").green().to_string()
        };
        let patch = eng
            .patch_version
            .map(|p| format!(".{p}"))
            .unwrap_or_default();
        let aliases = if eng.aliases.is_empty() {
            String::new()
        } else {
            format!(
                " {}",
                style(format!("aliases=[{}]", eng.aliases.join(", "))).yellow()
            )
        };
        println!(
            " {} {} {}{}",
            status,
            style(format!("[{}{}]", eng.version, patch)).bold(),
            eng.path.display(),
            aliases
        );
        let cap_tag = |ok: bool, name: &str| {
            if ok {
                style(format!("✓ {name}")).green().to_string()
            } else {
                style(format!("✗ {name}")).dim().to_string()
            }
        };
        println!(
            "     {} {} {}  {}",
            cap_tag(eng.capabilities.can_launch, "launch"),
            cap_tag(eng.capabilities.can_compile, "compile"),
            cap_tag(eng.capabilities.can_package, "package"),
            style(format!("| {}", eng.sources.join(", "))).dim()
        );
    }
    Ok(0)
}

fn cmd_engines_add(alias: String, path: PathBuf, json_mode: bool) -> Result<u8, String> {
    let abs = clean_canonical(&path);
    if !abs.is_dir() {
        return Err(format!(
            "Engine directory does not exist: '{}'",
            abs.display()
        ));
    }
    let mut cfg = UserConfig::load();
    cfg.engines.insert(alias.clone(), abs.clone());
    let saved = cfg.save()?;
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "ok": true,
                "alias": alias,
                "path": abs,
                "config": saved
            }))
            .unwrap()
        );
    } else {
        println!(
            "Registered engine alias '{}' -> '{}' (saved to {})",
            alias,
            abs.display(),
            saved.display()
        );
    }
    Ok(0)
}

fn cmd_engines_remove(alias: &str, json_mode: bool) -> Result<u8, String> {
    let mut cfg = UserConfig::load();
    let removed = cfg.engines.remove(alias);
    if removed.is_none() {
        return Err(format!("Engine alias '{alias}' not found in user config"));
    }
    let saved = cfg.save()?;
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "ok": true,
                "removed": alias,
                "config": saved
            }))
            .unwrap()
        );
    } else {
        println!("Removed engine alias '{alias}' from {}", saved.display());
    }
    Ok(0)
}

fn cmd_presets_list(json_mode: bool) -> Result<u8, String> {
    if json_mode {
        let list: Vec<LaunchConfig> = Preset::ALL
            .iter()
            .map(|&p| LaunchConfig::from_preset(p))
            .collect();
        println!("{}", serde_json::to_string_pretty(&list).unwrap());
        return Ok(0);
    }
    println!("{}", style("Available LaunchConfig presets:").cyan().bold());
    for &preset in Preset::ALL {
        let cfg = LaunchConfig::from_preset(preset);
        let args = build_launch_args(&cfg).unwrap_or_default();
        println!(
            "  {}  {}",
            style(format!("{:<18}", preset.id())).green().bold(),
            preset.description()
        );
        println!(
            "    {}",
            style(format!(
                "RHI: {}, Scalability: {}, Overrides: {} flag(s)",
                cfg.rhi,
                cfg.scalability,
                args.len()
            ))
            .dim()
        );
    }
    Ok(0)
}

fn cmd_doctor(
    args: DoctorArgs,
    user_cfg: &UserConfig,
    interactive: bool,
    json_mode: bool,
) -> Result<u8, String> {
    let ctx = resolve_context(
        args.project.as_deref(),
        args.engine.as_deref(),
        user_cfg,
        interactive,
    )?;

    if json_mode {
        println!("{}", serde_json::to_string_pretty(&ctx).unwrap());
        return Ok(0);
    }

    println!(
        "{} {}",
        style("▸").cyan().bold(),
        style("Environment Doctor").bold()
    );
    println!(
        "  {} {} {}",
        style("Project     :").dim(),
        style(&ctx.project.name).bold(),
        style(format!("({})", ctx.project.path.display())).dim()
    );
    println!(
        "  {} {}",
        style("Association :").dim(),
        ctx.project
            .engine_association
            .as_deref()
            .unwrap_or("(empty)")
    );
    println!(
        "  {} {}",
        style("Project Cfg :").dim(),
        ctx.project_config_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "(none)".into())
    );
    println!(
        "  {} {} ({} target(s))",
        style("C++ Modules :").dim(),
        ctx.project.has_cpp_modules,
        ctx.project.targets.len()
    );
    for t in &ctx.project.targets {
        println!(
            "    {} {} {}",
            style("•").cyan(),
            t.name,
            style(format!("({})", t.kind)).dim()
        );
    }
    println!(
        "  {} {} {}",
        style("Engine      :").dim(),
        style(&ctx.engine.version).green().bold(),
        style(format!("({})", ctx.engine.path.display())).dim()
    );
    println!("  {} {}", style("Reason      :").dim(), ctx.engine_reason);
    println!(
        "  {} launch={} compile={} package={}",
        style("Capabilities:").dim(),
        ctx.engine.capabilities.can_launch,
        ctx.engine.capabilities.can_compile,
        ctx.engine.capabilities.can_package
    );

    Ok(0)
}

fn cmd_targets_list(
    args: ProjectEngineArgs,
    user_cfg: &UserConfig,
    interactive: bool,
    json_mode: bool,
) -> Result<u8, String> {
    let project = resolve_project(args.project.as_deref(), user_cfg, interactive)?;
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&project.targets).unwrap()
        );
        return Ok(0);
    }
    if project.targets.is_empty() {
        println!(
            "No *.Target.cs files found in '{}'. (Blueprint-only project?)",
            project.dir.join("Source").display()
        );
        return Ok(0);
    }
    println!("Targets for {}:", project.name);
    for t in &project.targets {
        println!(
            "  {:<28} [{:<8}] {}",
            t.name,
            t.kind.to_string(),
            t.file.display()
        );
    }
    Ok(0)
}

fn cmd_open(
    mut args: OpenArgs,
    user_cfg: &UserConfig,
    interactive: bool,
    json_mode: bool,
) -> Result<u8, String> {
    let ctx = resolve_context(
        args.project.as_deref(),
        args.engine.as_deref(),
        user_cfg,
        interactive,
    )?;

    let mut history = LaunchHistory::load();
    let last_choice = history.get(&ctx.project.path).cloned();

    let has_explicit_preset = args.low
        || args.high
        || args.default
        || args.skeleton
        || args.performance
        || args.balanced
        || args.cinematic
        || args.raytrace_showcase
        || args.headless_ci
        || args.preset.is_some()
        || args.config.is_some();

    // Handle `--last` flag (repeat previous options for this project)
    if args.last {
        let prev = last_choice.as_ref().ok_or_else(|| {
            format!(
                "No saved launch history found for '{}'. Run `ue` interactively or pass a preset once first.",
                ctx.project.name
            )
        })?;
        if !args.clean && !args.build {
            args.build = prev.build;
            args.clean = prev.clean;
        }
        if !has_explicit_preset {
            args.preset = Some(prev.preset.clone());
        }
        if args.rhi.is_none() && prev.rhi != Rhi::Default {
            args.rhi = Some(prev.rhi);
        }
    }

    let has_explicit_preset_after_last = has_explicit_preset || args.preset.is_some();

    // Interactive prompt wizard when `ue` (no args) or `ue open -i` is used
    let mut chosen_preset: Option<Preset> = None;
    if interactive
        && !json_mode
        && !args.last
        && (args.interactive || (!has_explicit_preset_after_last && !args.build && !args.clean))
    {
        let theme = ColorfulTheme::default();
        println!(
            "\n{} {}  {} {}\n",
            style("▸").cyan().bold(),
            style(&ctx.project.name).bold(),
            style("on UE").dim(),
            style(&ctx.engine.version).green().bold()
        );

        let mut repeated_last = false;
        if let Some(ref prev) = last_choice {
            let build_choices = [
                format!("Repeat last: {}", prev.summary()),
                "Open Editor (no build)".to_string(),
                "Build & Open Editor (incremental)".to_string(),
                "Clean Build & Open Editor (-Clean)".to_string(),
            ];
            let build_idx = Select::with_theme(&theme)
                .with_prompt("Launch mode")
                .items(&build_choices)
                .default(0)
                .interact()
                .map_err(|e| e.to_string())?;
            match build_idx {
                0 => {
                    repeated_last = true;
                    args.build = prev.build;
                    args.clean = prev.clean;
                    args.preset = Some(prev.preset.clone());
                    if args.rhi.is_none() && prev.rhi != Rhi::Default {
                        args.rhi = Some(prev.rhi);
                    }
                }
                2 => args.build = true,
                3 => args.clean = true,
                _ => {}
            }
        } else {
            let build_choices = [
                "Open Editor (no build)",
                "Build & Open Editor (incremental)",
                "Clean Build & Open Editor (-Clean)",
            ];
            let build_default = if args.clean {
                2
            } else if args.build {
                1
            } else {
                0
            };
            let build_idx = Select::with_theme(&theme)
                .with_prompt("Launch mode")
                .items(&build_choices)
                .default(build_default)
                .interact()
                .map_err(|e| e.to_string())?;
            match build_idx {
                1 => args.build = true,
                2 => args.clean = true,
                _ => {}
            }
        }

        if !repeated_last && !has_explicit_preset_after_last {
            let preset_items: Vec<String> = Preset::ALL
                .iter()
                .map(|p| format!("{:<18} — {}", p.id(), p.description()))
                .collect();
            let default_preset_idx = last_choice
                .as_ref()
                .and_then(|prev| Preset::ALL.iter().position(|p| p.id() == prev.preset))
                .unwrap_or(0);
            let p_idx = Select::with_theme(&theme)
                .with_prompt("Launch preset")
                .items(&preset_items)
                .default(default_preset_idx)
                .interact()
                .map_err(|e| e.to_string())?;
            chosen_preset = Some(Preset::ALL[p_idx]);

            let rhis: Vec<Rhi> = [Rhi::Default, Rhi::Dx11, Rhi::Dx12, Rhi::Vulkan, Rhi::Opengl]
                .into_iter()
                .filter(|r| r.is_available())
                .collect();
            let rhi_labels: Vec<String> = rhis
                .iter()
                .map(|r| match r {
                    Rhi::Default => "default (keep project RHI)".to_string(),
                    _ => r.to_string(),
                })
                .collect();
            let r_default = last_choice
                .as_ref()
                .and_then(|prev| rhis.iter().position(|&r| r == prev.rhi))
                .unwrap_or(0);
            let r_idx = Select::with_theme(&theme)
                .with_prompt("Graphics API (RHI)")
                .items(&rhi_labels)
                .default(r_default)
                .interact()
                .map_err(|e| e.to_string())?;
            if rhis[r_idx] != Rhi::Default {
                args.rhi = Some(rhis[r_idx]);
            }
        }
    }

    // Optional --clean or --build before opening editor
    if args.clean || args.build {
        let compile_opts = CompileOptions {
            clean: args.clean,
            ..Default::default()
        };
        let compile_plan = build_compile_plan(&ctx, &compile_opts, interactive)?;
        let res = execute_plan(compile_plan, args.dry_run, json_mode, true, None)?;
        if res.exit_code != 0 {
            return Err(format!(
                "Compilation failed with exit code {}; aborting editor launch.",
                res.exit_code
            ));
        }
    }

    let editor_exe = ctx.engine.capabilities.editor_exe.as_ref().ok_or_else(|| {
        format!(
            "Engine '{}' at '{}' does not have a built editor executable (can_launch = false).",
            ctx.engine.version,
            ctx.engine.path.display()
        )
    })?;

    // Resolve LaunchConfig preset
    let mut cfg = if let Some(ref path) = args.config {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("Failed to read config '{}': {e}", path.display()))?;
        serde_json::from_str::<LaunchConfig>(&raw)
            .map_err(|e| format!("Invalid LaunchConfig JSON '{}': {e}", path.display()))?
    } else if let Some(p) = chosen_preset {
        LaunchConfig::from_preset(p)
    } else if args.low {
        LaunchConfig::from_preset(Preset::Low)
    } else if args.high {
        LaunchConfig::from_preset(Preset::High)
    } else if args.default {
        LaunchConfig::from_preset(Preset::Default)
    } else if args.skeleton {
        LaunchConfig::from_preset(Preset::Skeleton)
    } else if args.performance {
        LaunchConfig::from_preset(Preset::Performance)
    } else if args.balanced {
        LaunchConfig::from_preset(Preset::Balanced)
    } else if args.cinematic {
        LaunchConfig::from_preset(Preset::Cinematic)
    } else if args.raytrace_showcase {
        LaunchConfig::from_preset(Preset::RaytraceShowcase)
    } else if args.headless_ci {
        LaunchConfig::from_preset(Preset::HeadlessCi)
    } else if let Some(ref name) = args.preset {
        resolve_named_profile(name, &ctx.project_config.profiles)?
    } else if let Some(ref def_name) = ctx.project_config.default_preset {
        resolve_named_profile(def_name, &ctx.project_config.profiles)?
    } else {
        LaunchConfig::from_preset(Preset::Default)
    };

    apply_open_overrides(&mut cfg, &args);

    if let Some(ref save_path) = args.save_config {
        let json = serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?;
        fs::write(save_path, json)
            .map_err(|e| format!("Failed to write '{}': {e}", save_path.display()))?;
    }

    // Persist last launch choices for this project (unless --dry-run)
    if !args.dry_run {
        history.set(
            &ctx.project.path,
            LastLaunchChoice {
                preset: cfg.id.clone(),
                build: args.build,
                clean: args.clean,
                rhi: cfg.rhi,
            },
        );
        let _ = history.save();
    }

    let mut ue_args = vec![ctx.project.path.display().to_string()];
    ue_args.extend(build_launch_args(&cfg)?);
    ue_args.extend(args.passthrough.iter().cloned());

    let plan = ExecutionPlan {
        action: format!("open ({})", cfg.id),
        project: ctx.project.path.clone(),
        engine_version: ctx.engine.version.clone(),
        engine_path: ctx.engine.path.clone(),
        engine_reason: ctx.engine_reason.clone(),
        executable: editor_exe.clone(),
        args: ue_args,
        working_dir: ctx.project.dir.clone(),
        output_paths: vec![],
        is_batch: false,
    };

    let res = execute_plan(plan, args.dry_run, json_mode, args.wait, None)?;
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
    }
    Ok(res.exit_code as u8)
}

fn resolve_named_profile(
    name: &str,
    custom: &std::collections::BTreeMap<String, LaunchConfig>,
) -> Result<LaunchConfig, String> {
    if let Some(cfg) = custom.get(name) {
        return Ok(cfg.clone());
    }
    let lower = name.trim().to_ascii_lowercase();
    for &preset in Preset::ALL {
        if preset.id() == lower {
            return Ok(LaunchConfig::from_preset(preset));
        }
    }
    Err(format!(
        "Unknown preset or profile '{name}'. Run `ucli presets list` to see built-in presets."
    ))
}

fn apply_open_overrides(cfg: &mut LaunchConfig, args: &OpenArgs) {
    if let Some(rhi) = args.rhi {
        cfg.rhi = rhi;
    }
    if let Some(scalability) = args.scalability {
        cfg.scalability = scalability;
    }
    if let Some(v) = args.lumen {
        cfg.lumen = v;
    }
    if let Some(v) = args.nanite {
        cfg.nanite = v;
    }
    if let Some(v) = args.vsm {
        cfg.vsm = v;
    }
    if let Some(v) = args.ray_tracing {
        cfg.ray_tracing = v;
    }
    if let Some(v) = args.ssr {
        cfg.ssr = v;
    }
    if let Some(v) = args.taa {
        cfg.taa = v;
    }
    if let Some(v) = args.bloom {
        cfg.bloom = v;
    }
    if let Some(v) = args.ambient_occlusion {
        cfg.ambient_occlusion = v;
    }
    if let Some(v) = args.motion_blur {
        cfg.motion_blur = v;
    }
    if let Some(v) = args.lens_flare {
        cfg.lens_flare = v;
    }
    if let Some(v) = args.auto_exposure {
        cfg.auto_exposure = v;
    }
    if let Some(v) = args.depth_of_field {
        cfg.depth_of_field = v;
    }
    if args.no_splash {
        cfg.no_splash = true;
    }
    if args.no_loading_screen {
        cfg.no_loading_screen = true;
    }
    if args.no_shader_compile {
        cfg.no_shader_compile = true;
    }
    if args.unattended {
        cfg.unattended = true;
    }
    if let Some(ref extra) = args.extra_args {
        cfg.extra_args = extra.clone();
    }
}

fn cmd_compile(
    args: CompileArgs,
    user_cfg: &UserConfig,
    interactive: bool,
    json_mode: bool,
) -> Result<u8, String> {
    let ctx = resolve_context(
        args.project.as_deref(),
        args.engine.as_deref(),
        user_cfg,
        interactive,
    )?;
    let opts = CompileOptions {
        target: args.target,
        config: args.config,
        platform: args.platform,
        warnings_as_errors: args.warnings_as_errors,
        clean: args.clean,
    };
    let plan = build_compile_plan(&ctx, &opts, interactive)?;
    let res = execute_plan(plan, args.dry_run, json_mode, true, None)?;
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
    }
    Ok(res.exit_code as u8)
}

fn cmd_generate(
    args: ProjectEngineArgs,
    user_cfg: &UserConfig,
    interactive: bool,
    json_mode: bool,
) -> Result<u8, String> {
    let ctx = resolve_context(
        args.project.as_deref(),
        args.engine.as_deref(),
        user_cfg,
        interactive,
    )?;
    let plan = build_generate_plan(&ctx)?;
    let res = execute_plan(plan, args.dry_run, json_mode, true, None)?;
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
    }
    Ok(res.exit_code as u8)
}

fn cmd_test(
    args: TestArgs,
    user_cfg: &UserConfig,
    interactive: bool,
    json_mode: bool,
) -> Result<u8, String> {
    let ctx = resolve_context(
        args.project.as_deref(),
        args.engine.as_deref(),
        user_cfg,
        interactive,
    )?;
    let res = run_test_with_report(
        &ctx,
        &args.filter,
        args.report_dir,
        args.dry_run,
        json_mode,
        args.timeout,
    )?;
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
    }
    Ok(res.exit_code as u8)
}

fn cmd_cook(
    args: CookArgs,
    user_cfg: &UserConfig,
    interactive: bool,
    json_mode: bool,
) -> Result<u8, String> {
    let ctx = resolve_context(
        args.project.as_deref(),
        args.engine.as_deref(),
        user_cfg,
        interactive,
    )?;
    let plan = build_cook_plan(&ctx, &args.platform, &args.config)?;
    let res = execute_plan(plan, args.dry_run, json_mode, true, None)?;
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
    }
    Ok(res.exit_code as u8)
}

fn cmd_package(
    args: PackageArgs,
    user_cfg: &UserConfig,
    interactive: bool,
    json_mode: bool,
) -> Result<u8, String> {
    let ctx = resolve_context(
        args.project.as_deref(),
        args.engine.as_deref(),
        user_cfg,
        interactive,
    )?;
    let plan = build_package_plan(&ctx, &args.platform, &args.config, args.output)?;
    let res = execute_plan(plan, args.dry_run, json_mode, true, None)?;
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
    }
    Ok(res.exit_code as u8)
}

fn cmd_plugin_compile(
    args: PluginCompileArgs,
    user_cfg: &UserConfig,
    interactive: bool,
    json_mode: bool,
) -> Result<u8, String> {
    let plugin = resolve_plugin(args.path.as_deref())?;
    let engines = resolve_plugin_engines(&args.engines, &plugin, user_cfg, interactive)?;
    let opts = PluginBuildOptions {
        target_platforms: args.target_platforms,
        output_dir: args.output,
        package_mode: false,
        dry_run: args.dry_run,
        json_mode,
    };
    let results = build_plugin_for_engines(&plugin, &engines, &opts)?;
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&results).unwrap());
    } else {
        print_plugin_build_summary(&results, false);
    }
    if results.iter().all(|r| r.success) {
        Ok(0)
    } else {
        Ok(1)
    }
}

fn cmd_plugin_package(
    args: PluginPackageArgs,
    user_cfg: &UserConfig,
    interactive: bool,
    json_mode: bool,
) -> Result<u8, String> {
    let plugin = resolve_plugin(args.path.as_deref())?;
    let engines = resolve_plugin_engines(&args.engines, &plugin, user_cfg, interactive)?;
    let opts = PluginBuildOptions {
        target_platforms: args.target_platforms,
        output_dir: args.output,
        package_mode: true,
        dry_run: args.dry_run,
        json_mode,
    };
    let results = build_plugin_for_engines(&plugin, &engines, &opts)?;
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&results).unwrap());
    } else {
        print_plugin_build_summary(&results, false);
    }
    if results.iter().all(|r| r.success) {
        Ok(0)
    } else {
        Ok(1)
    }
}

fn cmd_fab_check(
    args: FabCheckArgs,
    user_cfg: &UserConfig,
    interactive: bool,
    json_mode: bool,
) -> Result<u8, String> {
    let opts = FabCheckOptions {
        target: args.target,
        build: args.build,
        engines: args.engines,
        strict: args.strict,
        json_mode,
    };
    let report = run_fab_check(&opts, user_cfg, interactive)?;
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    } else {
        print_fab_report(&report);
    }
    if report.passed {
        Ok(0)
    } else {
        Ok(1)
    }
}

fn cmd_commandlet(
    args: CommandletArgs,
    user_cfg: &UserConfig,
    interactive: bool,
    json_mode: bool,
) -> Result<u8, String> {
    let ctx = resolve_context(
        args.project.as_deref(),
        args.engine.as_deref(),
        user_cfg,
        interactive,
    )?;
    let plan = build_commandlet_plan(&ctx, &args.name, &args.args)?;
    let res = execute_plan(plan, args.dry_run, json_mode, true, args.timeout)?;
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
    }
    Ok(res.exit_code as u8)
}

fn cmd_run_workflow(
    args: RunWorkflowArgs,
    user_cfg: &UserConfig,
    interactive: bool,
    json_mode: bool,
) -> Result<u8, String> {
    let ctx = resolve_context(
        args.project.as_deref(),
        args.engine.as_deref(),
        user_cfg,
        interactive,
    )?;

    let wf = ctx
        .project_config
        .workflows
        .get(&args.workflow)
        .ok_or_else(|| {
            format!(
                "Workflow '{}' not found in .ucli.toml. Defined workflows: {}",
                args.workflow,
                if ctx.project_config.workflows.is_empty() {
                    "(none)".into()
                } else {
                    ctx.project_config
                        .workflows
                        .keys()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            )
        })?
        .clone();

    if wf.steps.is_empty() {
        return Err(format!("Workflow '{}' has no steps.", args.workflow));
    }

    let mut step_results = Vec::new();
    for (idx, step) in wf.steps.iter().enumerate() {
        if !json_mode {
            println!(
                "=== Workflow '{}' step {}/{} ===",
                args.workflow,
                idx + 1,
                wf.steps.len()
            );
        } else {
            eprintln!(
                "=== Workflow '{}' step {}/{} ===",
                args.workflow,
                idx + 1,
                wf.steps.len()
            );
        }

        let res = match step {
            WorkflowStep::Compile {
                target,
                config,
                platform,
                warnings_as_errors,
            } => {
                let opts = CompileOptions {
                    target: target.clone(),
                    config: config.clone().unwrap_or_else(|| "Development".into()),
                    platform: platform
                        .clone()
                        .unwrap_or_else(|| default_platform().into()),
                    warnings_as_errors: *warnings_as_errors,
                    clean: false,
                };
                let plan = build_compile_plan(&ctx, &opts, interactive)?;
                execute_plan(plan, args.dry_run, json_mode, true, None)?
            }
            WorkflowStep::Test {
                filter,
                timeout_secs,
            } => run_test_with_report(&ctx, filter, None, args.dry_run, json_mode, *timeout_secs)?,
            WorkflowStep::Cook { platform, config } => {
                let plan = build_cook_plan(
                    &ctx,
                    platform.as_deref().unwrap_or(default_platform()),
                    config.as_deref().unwrap_or("Development"),
                )?;
                execute_plan(plan, args.dry_run, json_mode, true, None)?
            }
            WorkflowStep::Package {
                platform,
                config,
                output,
            } => {
                let plan = build_package_plan(
                    &ctx,
                    platform.as_deref().unwrap_or(default_platform()),
                    config.as_deref().unwrap_or("Development"),
                    output.clone(),
                )?;
                execute_plan(plan, args.dry_run, json_mode, true, None)?
            }
            WorkflowStep::PluginPackage { path, output } => {
                let plan = build_plugin_package_plan(&ctx, path, output.clone(), None)?;
                execute_plan(plan, args.dry_run, json_mode, true, None)?
            }
            WorkflowStep::Commandlet {
                name,
                args: cmd_args,
                timeout_secs,
            } => {
                let plan = build_commandlet_plan(&ctx, name, cmd_args)?;
                execute_plan(plan, args.dry_run, json_mode, true, *timeout_secs)?
            }
        };

        let failed = res.exit_code != 0 || res.timed_out;
        let code = res.exit_code;
        step_results.push(res);
        if failed {
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&step_results).unwrap());
            }
            return Err(format!(
                "Workflow '{}' stopped at step {} (exit code {}).",
                args.workflow,
                idx + 1,
                code
            ));
        }
    }

    if json_mode {
        println!("{}", serde_json::to_string_pretty(&step_results).unwrap());
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_single_dash_presets_only_before_double_dash() {
        let input = vec![
            "ucli".into(),
            "open".into(),
            "-low".into(),
            "--".into(),
            "-low".into(),
            "-default".into(),
        ];
        assert_eq!(
            normalize_single_dash_flags(input),
            vec!["ucli", "open", "--low", "--", "-low", "-default"]
        );
    }
}
