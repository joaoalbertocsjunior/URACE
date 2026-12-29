//! `urace install` — recommended-tool installer.
//!
//! Installs optional-but-recommended helper tools alongside URACE. All tools
//! here are strictly optional — URACE runs without them. Operators pick what
//! they want with `--with` or opt into the vetted set with `--recommended`.
//!
//! Current catalogue:
//! * `serena` — symbol-first code navigation (uvx)
//! * `ast-grep` — bulk pattern refactor (cargo)
//! * `caveman` — terse voice helper (uvx)
//!
//! Each tool is checked for presence before install; present → skipped.
//! Per-tool failure is reported but the batch continues.

use crate::cli::InstallArgs;
use std::process::Command;

/// A single installable tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolSpec {
    Serena,
    AstGrep,
    Caveman,
}

impl ToolSpec {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "serena" => Some(Self::Serena),
            "ast-grep" | "astgrep" | "sg" => Some(Self::AstGrep),
            "caveman" => Some(Self::Caveman),
            _ => None,
        }
    }

    pub fn recommended_set() -> &'static [Self] {
        &[Self::Serena, Self::AstGrep, Self::Caveman]
    }

    /// Name of the binary/entrypoint used for presence detection via `which`.
    pub fn probe_binary(&self) -> &'static str {
        match self {
            Self::Serena => "serena",
            Self::AstGrep => "sg",
            Self::Caveman => "caveman",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Serena => "serena",
            Self::AstGrep => "ast-grep",
            Self::Caveman => "caveman",
        }
    }

    /// Return `(program, args)` for the install command. The caller runs these
    /// with the current environment inherited.
    pub fn install_command(&self) -> (&'static str, Vec<&'static str>) {
        match self {
            Self::Serena => (
                "uvx",
                vec!["install", "git+https://github.com/oraios/serena"],
            ),
            Self::AstGrep => ("cargo", vec!["install", "ast-grep", "--locked"]),
            Self::Caveman => ("uvx", vec!["install", "caveman"]),
        }
    }
}

#[derive(Debug)]
pub struct ToolReport {
    pub tool: ToolSpec,
    pub outcome: ToolOutcome,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ToolOutcome {
    AlreadyPresent,
    Installed,
    Failed { reason: String },
}

/// Parse a user-provided `--with` list into unique `ToolSpec`s.
///
/// Returns the first unknown token as an error.
pub fn parse_with_list(items: &[String]) -> Result<Vec<ToolSpec>, String> {
    let mut out = Vec::new();
    for raw in items {
        let Some(spec) = ToolSpec::parse(raw) else {
            return Err(format!("unknown tool '{raw}'"));
        };
        if !out.contains(&spec) {
            out.push(spec);
        }
    }
    Ok(out)
}

/// Resolve the set of tools to install from the CLI flags.
pub fn resolve_targets(args: &InstallArgs) -> Result<Vec<ToolSpec>, String> {
    if args.recommended {
        return Ok(ToolSpec::recommended_set().to_vec());
    }
    if args.with.is_empty() {
        return Err("specify --recommended or --with <tool>...".to_owned());
    }
    parse_with_list(&args.with)
}

/// `which <bin>` — returns `true` when the binary is on PATH.
fn which(bin: &str) -> bool {
    // Use `command -v` on POSIX, `where.exe` on Windows. Prefer `which` — most
    // operator shells have it. Fall through to a PATH walk as last resort.
    if Command::new("which")
        .arg(bin)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        return true;
    }
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(bin);
            if candidate.exists() {
                return true;
            }
            let candidate_exe = dir.join(format!("{bin}.exe"));
            if candidate_exe.exists() {
                return true;
            }
        }
    }
    false
}

fn install_one(tool: ToolSpec) -> ToolOutcome {
    if which(tool.probe_binary()) {
        return ToolOutcome::AlreadyPresent;
    }
    let (program, args) = tool.install_command();
    match Command::new(program).args(&args).status() {
        Ok(status) if status.success() => ToolOutcome::Installed,
        Ok(status) => ToolOutcome::Failed {
            reason: format!("`{program}` exited with {status}"),
        },
        Err(e) => ToolOutcome::Failed {
            reason: format!("failed to spawn `{program}`: {e}"),
        },
    }
}

/// Run the install flow and return per-tool outcomes. Per-tool failures do
/// not abort the batch — every tool in `targets` is attempted.
pub fn run_install(targets: &[ToolSpec]) -> Vec<ToolReport> {
    targets
        .iter()
        .map(|&tool| ToolReport {
            tool,
            outcome: install_one(tool),
        })
        .collect()
}

pub async fn run(args: InstallArgs, _config_path: Option<String>) -> anyhow::Result<()> {
    let targets = resolve_targets(&args).map_err(|e| anyhow::anyhow!(e))?;

    println!("Installing {} recommended tool(s):", targets.len());
    for t in &targets {
        println!("  - {}", t.display_name());
    }
    println!();

    let reports = run_install(&targets);
    let mut asked_failed = false;

    for r in &reports {
        match &r.outcome {
            ToolOutcome::AlreadyPresent => {
                println!("  [skip] {} — already installed", r.tool.display_name())
            }
            ToolOutcome::Installed => println!("  [ok]   {} — installed", r.tool.display_name()),
            ToolOutcome::Failed { reason } => {
                println!("  [fail] {} — {reason}", r.tool.display_name());
                // Single-tool explicit request treats failure as a user-facing
                // error. --recommended batch is best-effort.
                if !args.recommended && args.with.len() == 1 {
                    asked_failed = true;
                }
            }
        }
    }

    if asked_failed {
        anyhow::bail!("requested tool failed to install");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_known_names() {
        assert_eq!(ToolSpec::parse("serena"), Some(ToolSpec::Serena));
        assert_eq!(ToolSpec::parse("ast-grep"), Some(ToolSpec::AstGrep));
        assert_eq!(ToolSpec::parse("sg"), Some(ToolSpec::AstGrep));
        assert_eq!(ToolSpec::parse("caveman"), Some(ToolSpec::Caveman));
        assert_eq!(ToolSpec::parse("CAVEMAN"), Some(ToolSpec::Caveman));
    }

    #[test]
    fn parse_unknown_returns_none() {
        assert_eq!(ToolSpec::parse("bogus"), None);
    }

    #[test]
    fn recommended_set_has_three() {
        assert_eq!(ToolSpec::recommended_set().len(), 3);
    }

    #[test]
    fn parse_with_list_deduplicates() {
        let got = parse_with_list(&["serena".into(), "serena".into(), "ast-grep".into()]).unwrap();
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn parse_with_list_errors_on_unknown() {
        let err = parse_with_list(&["bogus".into()]).unwrap_err();
        assert!(err.contains("bogus"));
    }

    #[test]
    fn resolve_targets_requires_a_flag() {
        let args = InstallArgs {
            recommended: false,
            with: vec![],
        };
        assert!(resolve_targets(&args).is_err());
    }

    #[test]
    fn resolve_targets_recommended_wins() {
        let args = InstallArgs {
            recommended: true,
            with: vec!["serena".into()],
        };
        let got = resolve_targets(&args).unwrap();
        assert_eq!(got.len(), 3);
    }

    #[test]
    fn install_commands_defined() {
        for t in ToolSpec::recommended_set() {
            let (p, a) = t.install_command();
            assert!(!p.is_empty());
            assert!(!a.is_empty());
        }
    }
}
