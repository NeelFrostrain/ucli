// Copyright (c) 2026 NeelFrostrain. All rights reserved.

use console::style;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionPlan {
    pub action: String,
    pub project: PathBuf,
    pub engine_version: String,
    pub engine_path: PathBuf,
    pub engine_reason: String,
    pub executable: PathBuf,
    pub args: Vec<String>,
    pub working_dir: PathBuf,
    pub output_paths: Vec<PathBuf>,
    pub is_batch: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionResult {
    pub plan: ExecutionPlan,
    pub exit_code: i32,
    pub duration_ms: u128,
    pub timed_out: bool,
}

impl ExecutionPlan {
    pub fn print_human_summary(&self, to_stderr: bool) {
        let write_line = |s: &str| {
            if to_stderr {
                eprintln!("{s}");
            } else {
                println!("{s}");
            }
        };
        write_line(&format!(
            "{} {}",
            style("▸").cyan().bold(),
            style(&self.action).bold()
        ));
        write_line(&format!(
            "  {} {}",
            style("Project   :").dim(),
            self.project.display()
        ));
        write_line(&format!(
            "  {} {} {}",
            style("Engine    :").dim(),
            style(&self.engine_version).green().bold(),
            style(format!("({})", self.engine_path.display())).dim()
        ));
        write_line(&format!(
            "  {} {}",
            style("Reason    :").dim(),
            self.engine_reason
        ));
        write_line(&format!(
            "  {} {}",
            style("Executable:").dim(),
            self.executable.display()
        ));
        write_line(&format!(
            "  {} {}",
            style("WorkDir   :").dim(),
            self.working_dir.display()
        ));
        if !self.output_paths.is_empty() {
            let outs: Vec<String> = self
                .output_paths
                .iter()
                .map(|p| p.display().to_string())
                .collect();
            write_line(&format!(
                "  {} {}",
                style("Outputs   :").dim(),
                outs.join(", ")
            ));
        }
        write_line(&format!(
            "  {} {}",
            style("Args      :").dim(),
            if self.args.is_empty() {
                style("(none)").dim().to_string()
            } else {
                format_args_for_display(&self.args)
            }
        ));
    }
}

pub fn format_args_for_display(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            if a.contains(' ') || a.contains('\t') {
                format!("\"{a}\"")
            } else {
                a.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Builds a `std::process::Command` for either a direct executable or a Windows `.bat` script.
/// Isolating batch-file invocation here ensures consistent quoting for spaces and Unicode paths.
pub fn build_command(plan: &ExecutionPlan, json_mode: bool) -> Command {
    let mut cmd = if cfg!(target_os = "windows") && plan.is_batch {
        // Use cmd.exe /C with `call` so batch files with spaces/Unicode and non-zero exit codes propagate cleanly.
        let mut c = Command::new("cmd.exe");
        c.arg("/C");
        c.arg("call");
        c.arg(&plan.executable);
        c.args(&plan.args);
        c
    } else {
        let mut c = Command::new(&plan.executable);
        c.args(&plan.args);
        c
    };

    cmd.current_dir(&plan.working_dir);
    if json_mode {
        // Keep stdout clean for JSON; stream child stdout to stderr.
        cmd.stdout(Stdio::from(std::io::stderr()));
        cmd.stderr(Stdio::inherit());
    } else {
        cmd.stdout(Stdio::inherit());
        cmd.stderr(Stdio::inherit());
    }
    cmd
}

/// Executes an `ExecutionPlan`.
/// - `dry_run`: returns immediately with `exit_code = 0` after printing plan/JSON.
/// - `wait`: if false, spawns detached and returns `exit_code = 0`.
/// - `timeout_secs`: if `Some(s)` and `wait` is true, kills the process after `s` seconds.
pub fn execute_plan(
    plan: ExecutionPlan,
    dry_run: bool,
    json_mode: bool,
    wait: bool,
    timeout_secs: Option<u64>,
) -> Result<ExecutionResult, String> {
    if !json_mode {
        plan.print_human_summary(false);
        println!();
    } else {
        plan.print_human_summary(true);
    }

    if dry_run {
        return Ok(ExecutionResult {
            plan,
            exit_code: 0,
            duration_ms: 0,
            timed_out: false,
        });
    }

    let start = Instant::now();
    let mut cmd = build_command(&plan, json_mode);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start '{}': {e}", plan.executable.display()))?;

    if !wait {
        return Ok(ExecutionResult {
            plan,
            exit_code: 0,
            duration_ms: start.elapsed().as_millis(),
            timed_out: false,
        });
    }

    let (exit_code, timed_out) = if let Some(secs) = timeout_secs {
        let limit = Duration::from_secs(secs);
        loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                break (status.code().unwrap_or(1), false);
            }
            if start.elapsed() >= limit {
                let _ = child.kill();
                let _ = child.wait();
                break (124, true);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    } else {
        let status = child.wait().map_err(|e| e.to_string())?;
        (status.code().unwrap_or(1), false)
    };

    Ok(ExecutionResult {
        plan,
        exit_code,
        duration_ms: start.elapsed().as_millis(),
        timed_out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_args_quotes_spaces() {
        let args = vec![
            "-WaitMutex".to_string(),
            r"D:\My Projects\Test\Test.uproject".to_string(),
        ];
        assert_eq!(
            format_args_for_display(&args),
            r#"-WaitMutex "D:\My Projects\Test\Test.uproject""#
        );
    }
}
