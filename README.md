# ucli (`ue` / `ucli`)

A Windows-first Unreal Engine CLI in Rust for engine discovery, profile-based editor launching, C++ target compilation, automation testing, packaging, standalone plugin builds, and Fab submission preflight checks.

## Features

- **Project & Engine Resolution**: Automatically locates the nearest `.uproject`, reads `EngineAssociation`, discovers installed UE versions (Windows Registry, `LauncherInstalled.dat`, custom search roots, `ucli engines add`), and explains every resolution decision via `ucli doctor`.
- **Predictable Launch Presets**: `default` (zero overrides), `low`, `high`, `skeleton`, `performance` (`-perf`), `balanced`, `cinematic`, `raytrace-showcase`, `headless-ci`, plus tri-state (`inherit` / `on` / `off`) overrides and `--` passthrough arguments.
- **Interactive Prompt & History**: Run `ue` with no arguments for an interactive launcher that remembers your last launch mode (`Open`, `Build & Open`, `Clean Build & Open`), preset, and RHI per project (`--last` / `-last` to repeat non-interactively).
- **Compile, Test & Package**: `ucli compile`, `ucli rebuild`, `ucli targets list`, `ucli generate`, `ucli test` (with `index.json` report validation), `ucli cook`, `ucli package`, `ucli commandlet`, and `.ucli.toml` workflows (`ucli run ci`).
- **Standalone Plugin Compilation & Fab Preflight**:
  - `ucli plugin compile` — compiles a `.uplugin` via `RunUAT BuildPlugin` across one or more engines using isolated staging (preserving the original `.uplugin` byte-for-byte).
  - `ucli fab check` — validates Unreal code-plugin folder or `.zip` layout, `.uplugin` metadata, module `.Build.cs` rules, disallowed artifacts, and optional `--build` compilation.
- **Self-Update & Installer**: `install.ps1`, `uninstall.ps1`, `release.ps1`, and `ucli update` (`--repo` or `--from-source`).

## Installation (Windows)

### Using the PowerShell Installer

```powershell
.\install.ps1
```

Installs `ucli.exe` and `ue.exe` to `%LOCALAPPDATA%\ucli\bin`, adds it to your User `PATH`, and configures PowerShell tab-completions.

To install from a GitHub Release instead of building locally:

```powershell
.\install.ps1 -Repo NeelFrostrain/ucli
```

### Using Cargo

```powershell
cargo install --path .
```

## Quick Start

```powershell
# Interactive launcher (remembers last mode, preset & RHI per project)
ue

# Open with preset shortcuts
ue open -low
ue open -default
ue open -perf --build
ue rebuild -low

# Inspect resolved project, engine, targets & capabilities
ucli doctor
ucli engines list

# Compile C++ targets
ucli compile
ucli compile --target game --config Shipping

# Compile a standalone plugin across multiple UE versions
ucli plugin compile --engine 5.8
ucli plugin compile .\Plugins\HealthSystem --engine 5.7 --engine 5.8

# Run Fab code-plugin preflight checks
ucli fab check .\Plugins\HealthSystem
ucli fab check .\HealthSystem_UE5.8.zip --strict

# Self-update
ucli update --repo NeelFrostrain/ucli --save-repo
```

## License

Licensed under the [GNU General Public License v3.0](LICENSE).
