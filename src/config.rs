// Copyright (c) 2026 NeelFrostrain. All rights reserved.

use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Tri-state toggle for rendering features:
/// - `Inherit`: emit no override; let project/engine defaults decide
/// - `On`: explicitly enable via `-ini:` CVars
/// - `Off`: explicitly disable via `-ini:` CVars
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TriState {
    #[default]
    Inherit,
    On,
    Off,
}

impl fmt::Display for TriState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TriState::Inherit => write!(f, "inherit"),
            TriState::On => write!(f, "on"),
            TriState::Off => write!(f, "off"),
        }
    }
}

impl FromStr for TriState {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "inherit" | "default" => Ok(TriState::Inherit),
            "on" | "true" | "1" | "yes" => Ok(TriState::On),
            "off" | "false" | "0" | "no" => Ok(TriState::Off),
            _ => Err(format!(
                "invalid tri-state '{s}' (expected inherit, on, off, true, or false)"
            )),
        }
    }
}

impl Serialize for TriState {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for TriState {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct TriStateVisitor;
        impl<'de> serde::de::Visitor<'de> for TriStateVisitor {
            type Value = TriState;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str(r#""inherit", "on", "off", or a boolean"#)
            }
            fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Self::Value, E> {
                // In the legacy TS schema, `true` meant "no disable override" (Inherit) and `false` meant Off.
                Ok(if v { TriState::Inherit } else { TriState::Off })
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                TriState::from_str(v).map_err(E::custom)
            }
        }
        deserializer.deserialize_any(TriStateVisitor)
    }
}

/// Graphics API override. `Default` means no `-dx11`/`-dx12`/`-vulkan`/`-opengl` override.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Rhi {
    #[default]
    Default,
    Dx11,
    Dx12,
    Vulkan,
    Opengl,
}

impl fmt::Display for Rhi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Rhi::Default => write!(f, "default"),
            Rhi::Dx11 => write!(f, "dx11"),
            Rhi::Dx12 => write!(f, "dx12"),
            Rhi::Vulkan => write!(f, "vulkan"),
            Rhi::Opengl => write!(f, "opengl"),
        }
    }
}

impl Rhi {
    /// Returns the safest low-end RHI for the current platform.
    pub fn skeleton_for_platform() -> Self {
        if cfg!(target_os = "linux") {
            Rhi::Vulkan
        } else if cfg!(target_os = "macos") {
            Rhi::Default
        } else {
            Rhi::Dx11
        }
    }

    /// Returns true if a given RHI flag is valid/meaningful on the current platform.
    pub fn is_available(self) -> bool {
        if self == Rhi::Default {
            return true;
        }
        if cfg!(target_os = "windows") {
            matches!(self, Rhi::Dx11 | Rhi::Dx12 | Rhi::Vulkan | Rhi::Opengl)
        } else if cfg!(target_os = "linux") {
            matches!(self, Rhi::Vulkan | Rhi::Opengl)
        } else {
            !cfg!(target_os = "macos")
        }
    }

    pub fn as_flag(self) -> Option<&'static str> {
        match self {
            Rhi::Default => None,
            Rhi::Dx11 => Some("-dx11"),
            Rhi::Dx12 => Some("-dx12"),
            Rhi::Vulkan => Some("-vulkan"),
            Rhi::Opengl => Some("-opengl"),
        }
    }
}

/// Engine scalability group preset.
/// 0 = Low, 1 = Medium, 2 = High, 3 = Epic, 4 = Cinematic, `Default` = no override.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum Scalability {
    #[default]
    #[value(name = "default")]
    Default,
    #[value(name = "0", alias = "low")]
    Low,
    #[value(name = "1", alias = "medium")]
    Medium,
    #[value(name = "2", alias = "high")]
    High,
    #[value(name = "3", alias = "epic")]
    Epic,
    #[value(name = "4", alias = "cinematic")]
    Cinematic,
}

impl fmt::Display for Scalability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Scalability::Default => write!(f, "default"),
            Scalability::Low => write!(f, "0 (Low)"),
            Scalability::Medium => write!(f, "1 (Medium)"),
            Scalability::High => write!(f, "2 (High)"),
            Scalability::Epic => write!(f, "3 (Epic)"),
            Scalability::Cinematic => write!(f, "4 (Cinematic)"),
        }
    }
}

impl Scalability {
    pub fn level(self) -> Option<u8> {
        match self {
            Scalability::Default => None,
            Scalability::Low => Some(0),
            Scalability::Medium => Some(1),
            Scalability::High => Some(2),
            Scalability::Epic => Some(3),
            Scalability::Cinematic => Some(4),
        }
    }

    pub fn resolution_quality(self) -> Option<u8> {
        match self {
            Scalability::Default => None,
            Scalability::Low => Some(50),
            Scalability::Medium => Some(71),
            Scalability::High => Some(87),
            Scalability::Epic => Some(100),
            Scalability::Cinematic => Some(100),
        }
    }
}

impl Serialize for Scalability {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.level() {
            None => serializer.serialize_str("default"),
            Some(n) => serializer.serialize_u8(n),
        }
    }
}

impl<'de> Deserialize<'de> for Scalability {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ScalabilityVisitor;
        impl<'de> serde::de::Visitor<'de> for ScalabilityVisitor {
            type Value = Scalability;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str(r#""default" or an integer 0..=4"#)
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                match v.to_ascii_lowercase().as_str() {
                    "default" | "inherit" => Ok(Scalability::Default),
                    "0" | "low" => Ok(Scalability::Low),
                    "1" | "medium" => Ok(Scalability::Medium),
                    "2" | "high" => Ok(Scalability::High),
                    "3" | "epic" => Ok(Scalability::Epic),
                    "4" | "cinematic" => Ok(Scalability::Cinematic),
                    _ => Err(E::custom(format!("invalid scalability string: {v}"))),
                }
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                match v {
                    0 => Ok(Scalability::Low),
                    1 => Ok(Scalability::Medium),
                    2 => Ok(Scalability::High),
                    3 => Ok(Scalability::Epic),
                    4 => Ok(Scalability::Cinematic),
                    _ => Err(E::custom(format!("scalability out of range (0..=4): {v}"))),
                }
            }
        }
        deserializer.deserialize_any(ScalabilityVisitor)
    }
}

/// Built-in launch configuration presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Preset {
    Default,
    Low,
    High,
    Skeleton,
    Performance,
    Balanced,
    Cinematic,
    #[value(name = "raytrace-showcase")]
    RaytraceShowcase,
    #[value(name = "headless-ci")]
    HeadlessCi,
}

impl Preset {
    pub const ALL: &'static [Preset] = &[
        Preset::Default,
        Preset::Low,
        Preset::High,
        Preset::Skeleton,
        Preset::Performance,
        Preset::Balanced,
        Preset::Cinematic,
        Preset::RaytraceShowcase,
        Preset::HeadlessCi,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Preset::Default => "default",
            Preset::Low => "low",
            Preset::High => "high",
            Preset::Skeleton => "skeleton",
            Preset::Performance => "performance",
            Preset::Balanced => "balanced",
            Preset::Cinematic => "cinematic",
            Preset::RaytraceShowcase => "raytrace-showcase",
            Preset::HeadlessCi => "headless-ci",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Preset::Default => "Default",
            Preset::Low => "Low",
            Preset::High => "High",
            Preset::Skeleton => "Skeleton",
            Preset::Performance => "Performance",
            Preset::Balanced => "Balanced",
            Preset::Cinematic => "Cinematic",
            Preset::RaytraceShowcase => "Raytrace Showcase",
            Preset::HeadlessCi => "Headless CI",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Preset::Default => "Open with project's normal settings (zero preset overrides)",
            Preset::Low => "Low scalability, expensive rendering features off, keep project RHI",
            Preset::High => "High scalability, project defaults/overrides for Lumen/Nanite/VSM/RT",
            Preset::Skeleton => "Everything off, lowest scalability, platform-safe RHI",
            Preset::Performance => {
                "Lean, high-FPS preset: cheap GI, no ray tracing, minimal post-process"
            }
            Preset::Balanced => "Middle ground: modern GI/shadows on, cosmetic post-process off",
            Preset::Cinematic => {
                "Everything maxed for screenshots/trailers — not for playable framerates"
            }
            Preset::RaytraceShowcase => {
                "Hardware ray tracing (DX12) front and center with Lumen & Nanite"
            }
            Preset::HeadlessCi => {
                "For commandlets & tests: -nullrhi -nosound, unattended, no splash"
            }
        }
    }
}

/// A launch configuration profile that controls which Unreal Engine features
/// are enabled/disabled at startup via command-line arguments.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LaunchConfig {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,

    // ── Graphics API ────────────────────────────────────────────────────────
    pub rhi: Rhi,

    // ── Scalability / quality ───────────────────────────────────────────────
    pub scalability: Scalability,

    // ── Rendering features ──────────────────────────────────────────────────
    pub lumen: TriState,
    pub nanite: TriState,
    pub vsm: TriState,
    pub ray_tracing: TriState,
    pub ssr: TriState,
    pub taa: TriState,
    pub bloom: TriState,
    pub ambient_occlusion: TriState,
    pub motion_blur: TriState,
    pub lens_flare: TriState,
    pub auto_exposure: TriState,
    pub depth_of_field: TriState,

    // ── Editor / startup ────────────────────────────────────────────────────
    pub no_splash: bool,
    pub no_loading_screen: bool,
    pub no_shader_compile: bool,
    pub unattended: bool,
    pub extra_args: String,
}

impl LaunchConfig {
    pub fn from_preset(preset: Preset) -> Self {
        match preset {
            Preset::Default => Self {
                id: preset.id().into(),
                name: preset.display_name().into(),
                description: Some(preset.description().into()),
                ..Self::default()
            },
            Preset::Low => Self {
                id: preset.id().into(),
                name: preset.display_name().into(),
                description: Some(preset.description().into()),
                rhi: Rhi::Default,
                scalability: Scalability::Low,
                lumen: TriState::Off,
                nanite: TriState::Off,
                vsm: TriState::Off,
                ray_tracing: TriState::Off,
                ssr: TriState::Off,
                taa: TriState::Inherit,
                bloom: TriState::Off,
                ambient_occlusion: TriState::Off,
                motion_blur: TriState::Off,
                lens_flare: TriState::Off,
                auto_exposure: TriState::Inherit,
                depth_of_field: TriState::Off,
                ..Self::default()
            },
            Preset::High => Self {
                id: preset.id().into(),
                name: preset.display_name().into(),
                description: Some(preset.description().into()),
                rhi: Rhi::Default,
                scalability: Scalability::High,
                ..Self::default()
            },
            Preset::Skeleton => Self {
                id: preset.id().into(),
                name: preset.display_name().into(),
                description: Some(preset.description().into()),
                rhi: Rhi::skeleton_for_platform(),
                scalability: Scalability::Low,
                lumen: TriState::Off,
                nanite: TriState::Off,
                vsm: TriState::Off,
                ray_tracing: TriState::Off,
                ssr: TriState::Off,
                taa: TriState::Off,
                bloom: TriState::Off,
                ambient_occlusion: TriState::Off,
                motion_blur: TriState::Off,
                lens_flare: TriState::Off,
                auto_exposure: TriState::Off,
                depth_of_field: TriState::Off,
                ..Self::default()
            },
            Preset::Performance => Self {
                id: preset.id().into(),
                name: preset.display_name().into(),
                description: Some(preset.description().into()),
                rhi: Rhi::Default,
                scalability: Scalability::Medium,
                lumen: TriState::Off,
                nanite: TriState::Inherit,
                vsm: TriState::Off,
                ray_tracing: TriState::Off,
                ssr: TriState::Inherit,
                taa: TriState::Inherit,
                bloom: TriState::Off,
                ambient_occlusion: TriState::Off,
                motion_blur: TriState::Off,
                lens_flare: TriState::Off,
                auto_exposure: TriState::Inherit,
                depth_of_field: TriState::Off,
                ..Self::default()
            },
            Preset::Balanced => Self {
                id: preset.id().into(),
                name: preset.display_name().into(),
                description: Some(preset.description().into()),
                rhi: Rhi::Default,
                scalability: Scalability::High,
                lumen: TriState::Inherit,
                nanite: TriState::Inherit,
                vsm: TriState::Inherit,
                ray_tracing: TriState::Off,
                ssr: TriState::Off,
                taa: TriState::Inherit,
                bloom: TriState::Inherit,
                ambient_occlusion: TriState::Inherit,
                motion_blur: TriState::Off,
                lens_flare: TriState::Off,
                auto_exposure: TriState::Inherit,
                depth_of_field: TriState::Off,
                ..Self::default()
            },
            Preset::Cinematic => Self {
                id: preset.id().into(),
                name: preset.display_name().into(),
                description: Some(preset.description().into()),
                rhi: Rhi::Default,
                scalability: Scalability::Cinematic,
                lumen: TriState::On,
                nanite: TriState::On,
                vsm: TriState::On,
                ray_tracing: TriState::On,
                ssr: TriState::Off,
                no_loading_screen: true,
                ..Self::default()
            },
            Preset::RaytraceShowcase => Self {
                id: preset.id().into(),
                name: preset.display_name().into(),
                description: Some(preset.description().into()),
                rhi: Rhi::Dx12,
                scalability: Scalability::Epic,
                lumen: TriState::On,
                nanite: TriState::On,
                vsm: TriState::On,
                ray_tracing: TriState::On,
                ssr: TriState::Off,
                motion_blur: TriState::Off,
                ..Self::default()
            },
            Preset::HeadlessCi => Self {
                id: preset.id().into(),
                name: preset.display_name().into(),
                description: Some(preset.description().into()),
                rhi: Rhi::Default,
                scalability: Scalability::Low,
                lumen: TriState::Off,
                nanite: TriState::Off,
                vsm: TriState::Off,
                ray_tracing: TriState::Off,
                ssr: TriState::Off,
                taa: TriState::Off,
                bloom: TriState::Off,
                ambient_occlusion: TriState::Off,
                motion_blur: TriState::Off,
                lens_flare: TriState::Off,
                auto_exposure: TriState::Off,
                depth_of_field: TriState::Off,
                no_splash: true,
                no_loading_screen: true,
                no_shader_compile: true,
                unattended: true,
                extra_args: "-nullrhi -nosound".into(),
            },
        }
    }
}

/// Validates `extra_args` string against shell injection & path traversal.
pub fn validate_extra_args(extra_args: &str) -> Result<(), String> {
    let trimmed = extra_args.trim();
    if trimmed.is_empty() {
        return Ok(());
    }

    const FORBIDDEN_CHARS: &[char] = &[';', '&', '|', '`', '$', '(', ')'];
    if trimmed.chars().any(|c| FORBIDDEN_CHARS.contains(&c)) {
        return Err("Extra args contain forbidden shell metacharacters".into());
    }

    if trimmed.contains("..") {
        return Err("Extra args contain forbidden path traversal ('..')".into());
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("-exec") || lower.starts_with("-system") {
        return Err("Extra args contain forbidden '-exec' or '-system' argument".into());
    }

    Ok(())
}

fn split_extra_args(extra_args: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;

    for ch in extra_args.trim().chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                current.push(ch);
            }
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Converts a `LaunchConfig` into Unreal Engine CLI arguments.
/// `Inherit` features emit nothing; `On`/`Off` emit explicit `-ini:` CVars.
pub fn build_launch_args(config: &LaunchConfig) -> Result<Vec<String>, String> {
    validate_extra_args(&config.extra_args)?;

    let mut args = Vec::new();

    // ── RHI ─────────────────────────────────────────────────────────────────
    if config.rhi != Rhi::Default && config.rhi.is_available() {
        if let Some(flag) = config.rhi.as_flag() {
            args.push(flag.to_string());
        }
    }

    // ── Scalability ─────────────────────────────────────────────────────────
    if let (Some(level), Some(res_quality)) = (
        config.scalability.level(),
        config.scalability.resolution_quality(),
    ) {
        args.push(format!(
            "-ExecCmds=sg.ResolutionQuality {res_quality},\
             sg.ViewDistanceQuality {level},\
             sg.AntiAliasingQuality {level},\
             sg.ShadowQuality {level},\
             sg.GlobalIlluminationQuality {level},\
             sg.ReflectionQuality {level},\
             sg.PostProcessQuality {level},\
             sg.TextureQuality {level},\
             sg.EffectsQuality {level},\
             sg.FoliageQuality {level},\
             sg.ShadingQuality {level},\
             sg.LandscapeQuality {level}"
        ));
    }

    // ── Rendering features (TriState) ───────────────────────────────────────
    match config.lumen {
        TriState::Off => {
            args.push(
                "-ini:Engine:[/Script/Engine.RendererSettings]:r.Lumen.Reflections.Allow=0".into(),
            );
            args.push(
                "-ini:Engine:[/Script/Engine.RendererSettings]:r.DynamicGlobalIlluminationMethod=0"
                    .into(),
            );
            args.push("-ini:Engine:[/Script/Engine.RendererSettings]:r.ReflectionMethod=0".into());
        }
        TriState::On => {
            args.push(
                "-ini:Engine:[/Script/Engine.RendererSettings]:r.Lumen.Reflections.Allow=1".into(),
            );
            args.push(
                "-ini:Engine:[/Script/Engine.RendererSettings]:r.DynamicGlobalIlluminationMethod=1"
                    .into(),
            );
            args.push("-ini:Engine:[/Script/Engine.RendererSettings]:r.ReflectionMethod=1".into());
        }
        TriState::Inherit => {}
    }

    push_tristate(
        &mut args,
        config.nanite,
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.Nanite.ProjectEnabled=1",
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.Nanite.ProjectEnabled=0",
    );
    push_tristate(
        &mut args,
        config.vsm,
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.Shadow.Virtual.Enable=1",
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.Shadow.Virtual.Enable=0",
    );
    push_tristate(
        &mut args,
        config.ray_tracing,
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.RayTracing.Enable=1",
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.RayTracing.Enable=0",
    );
    push_tristate(
        &mut args,
        config.ssr,
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.SSR.Quality=3",
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.SSR.Quality=0",
    );
    push_tristate(
        &mut args,
        config.taa,
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.AntiAliasingMethod=2",
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.AntiAliasingMethod=1",
    );
    push_tristate(
        &mut args,
        config.bloom,
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.BloomQuality=5",
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.BloomQuality=0",
    );
    push_tristate(
        &mut args,
        config.ambient_occlusion,
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.AmbientOcclusionLevels=3",
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.AmbientOcclusionLevels=0",
    );
    push_tristate(
        &mut args,
        config.motion_blur,
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.MotionBlurQuality=4",
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.MotionBlurQuality=0",
    );
    push_tristate(
        &mut args,
        config.lens_flare,
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.LensFlareQuality=2",
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.LensFlareQuality=0",
    );
    push_tristate(
        &mut args,
        config.auto_exposure,
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.EyeAdaptationQuality=2",
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.EyeAdaptationQuality=0",
    );
    push_tristate(
        &mut args,
        config.depth_of_field,
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.DepthOfFieldQuality=2",
        "-ini:Engine:[/Script/Engine.RendererSettings]:r.DepthOfFieldQuality=0",
    );

    // ── Editor / startup ────────────────────────────────────────────────────
    if config.no_splash {
        args.push("-nosplash".into());
    }
    if config.no_loading_screen {
        args.push("-noloadingscreen".into());
    }
    if config.no_shader_compile {
        args.push("-noshadercompile".into());
    }
    if config.unattended {
        args.push("-unattended".into());
    }

    // ── Extra raw args ──────────────────────────────────────────────────────
    if !config.extra_args.trim().is_empty() {
        args.extend(split_extra_args(&config.extra_args));
    }

    Ok(args)
}

fn push_tristate(args: &mut Vec<String>, state: TriState, on_flag: &str, off_flag: &str) {
    match state {
        TriState::On => args.push(on_flag.into()),
        TriState::Off => args.push(off_flag.into()),
        TriState::Inherit => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_emits_zero_overrides() {
        let cfg = LaunchConfig::from_preset(Preset::Default);
        let args = build_launch_args(&cfg).unwrap();
        assert!(args.is_empty(), "Expected zero overrides, got: {args:?}");
    }

    #[test]
    fn low_preset_keeps_rhi_and_disables_expensive_features() {
        let cfg = LaunchConfig::from_preset(Preset::Low);
        let args = build_launch_args(&cfg).unwrap();
        assert!(!args
            .iter()
            .any(|a| a == "-dx11" || a == "-dx12" || a == "-vulkan"));
        assert!(args
            .iter()
            .any(|a| a.starts_with("-ExecCmds=sg.ResolutionQuality 50")));
        assert!(args.contains(
            &"-ini:Engine:[/Script/Engine.RendererSettings]:r.Nanite.ProjectEnabled=0".to_string()
        ));
    }

    #[test]
    fn high_preset_allows_explicit_on_override() {
        let mut cfg = LaunchConfig::from_preset(Preset::High);
        cfg.lumen = TriState::On;
        cfg.ray_tracing = TriState::Off;
        let args = build_launch_args(&cfg).unwrap();
        assert!(args
            .iter()
            .any(|a| a.starts_with("-ExecCmds=sg.ResolutionQuality 87")));
        assert!(args.contains(
            &"-ini:Engine:[/Script/Engine.RendererSettings]:r.DynamicGlobalIlluminationMethod=1"
                .to_string()
        ));
        assert!(args.contains(
            &"-ini:Engine:[/Script/Engine.RendererSettings]:r.RayTracing.Enable=0".to_string()
        ));
    }

    #[test]
    fn headless_ci_includes_expected_flags() {
        let cfg = LaunchConfig::from_preset(Preset::HeadlessCi);
        let args = build_launch_args(&cfg).unwrap();
        assert!(args.contains(&"-nosplash".to_string()));
        assert!(args.contains(&"-noloadingscreen".to_string()));
        assert!(args.contains(&"-noshadercompile".to_string()));
        assert!(args.contains(&"-unattended".to_string()));
        assert!(args.contains(&"-nullrhi".to_string()));
        assert!(args.contains(&"-nosound".to_string()));
    }

    #[test]
    fn validate_extra_args_blocks_injection() {
        assert!(validate_extra_args("-log -windowed").is_ok());
        assert!(validate_extra_args("-log; calc.exe").is_err());
        assert!(validate_extra_args("-log && whoami").is_err());
        assert!(validate_extra_args("../secret").is_err());
        assert!(validate_extra_args("-Exec=foo").is_err());
        assert!(validate_extra_args("-system").is_err());
    }

    #[test]
    fn serde_roundtrip_accepts_ts_booleans_and_tristate() {
        let legacy_json = r#"{
            "id": "legacy",
            "name": "Legacy",
            "rhi": "dx12",
            "scalability": 2,
            "lumen": true,
            "nanite": false
        }"#;
        let parsed: LaunchConfig = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(parsed.lumen, TriState::Inherit);
        assert_eq!(parsed.nanite, TriState::Off);
        assert_eq!(parsed.scalability, Scalability::High);
    }
}
