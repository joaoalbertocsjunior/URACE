//! Setup subcommand handlers for the `urace` CLI.
//!
//! Covers: setup, init, config, executor resolution.

use anyhow::Result;
use std::path::Path;

use crate::bootstrap;
use crate::cli::{ConfigArgs, ConfigCommands, InitArgs};
use crate::config;

// ── Executor resolution ───────────────────────────────────────────────────────

/// Resolve the executor adapter from environment.
///
/// Tries adapters in priority order:
/// 1. `ClaudeAgentAdapter` when `ANTHROPIC_API_KEY` is set.
/// 2. `CodexAdapter` when `CODEX_ENDPOINT` is set.
/// Falls back to `SoloExecutor` only when compiled with the `noop-fallback` feature.
pub fn resolve_executor() -> anyhow::Result<std::sync::Arc<dyn urace_executor::Executor>> {
    // Try Claude adapter — from_env() succeeds whenever ANTHROPIC_API_KEY is set.
    let claude = urace_executor::ClaudeAgentAdapter::from_env();
    if std::env::var("ANTHROPIC_API_KEY")
        .map(|k| !k.trim().is_empty())
        .unwrap_or(false)
    {
        return Ok(std::sync::Arc::new(claude));
    }
    // Try Codex adapter — from_env() returns None when CODEX_ENDPOINT is not set.
    if let Some(adapter) = urace_executor::CodexAdapter::from_env() {
        return Ok(std::sync::Arc::new(adapter));
    }
    // Noop fallback for tests only.
    #[cfg(feature = "noop-fallback")]
    {
        tracing::warn!("no LLM adapter configured; using SoloExecutor noop fallback");
        return Ok(std::sync::Arc::new(urace_executor::SoloExecutor::default()));
    }
    #[cfg(not(feature = "noop-fallback"))]
    anyhow::bail!(
        "no executor adapter configured; set ANTHROPIC_API_KEY or CODEX_ENDPOINT, \
         or enable the noop-fallback feature for tests"
    )
}

// ── config ────────────────────────────────────────────────────────────────────

pub async fn handle_config(
    _root: &Path,
    args: ConfigArgs,
    config_path: Option<&Path>,
    mut cfg: config::RuntimeConfig,
    json_mode: bool,
) -> Result<()> {
    let resolved_path = config_path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(config::default_config_path);

    match args.cmd {
        ConfigCommands::Show => {
            println!("{}", serde_json::to_string_pretty(&cfg)?);
        }

        ConfigCommands::Get { path } => {
            let value = serde_json::to_value(&cfg)?;
            let parts: Vec<&str> = path.split('.').collect();
            let mut cur = &value;
            for part in &parts {
                cur = cur
                    .get(part)
                    .ok_or_else(|| anyhow::anyhow!("config key {path:?} not found"))?;
            }
            if json_mode {
                println!("{}", cur);
            } else {
                println!("{path} = {cur}");
            }
        }

        ConfigCommands::Set { path, value } => {
            // Authority gate: config mutations require authorization (§62z)
            let auth_outcome = bootstrap::check_authority_policy(
                &format!("config_set:{path}"),
                "documentation",
                &cfg,
            );
            if !matches!(
                auth_outcome,
                bootstrap::AuthorityCheckOutcome::AutonomouslyAuthorized
            ) {
                anyhow::bail!(
                    "config set {path:?}: authority check failed ({auth_outcome:?}). \
                     Requires operator confirmation."
                );
            }

            // Apply the value via JSON patch
            let mut raw = serde_json::to_value(&cfg)?;
            let parts: Vec<&str> = path.split('.').collect();
            set_nested_json(&mut raw, &parts, serde_json::Value::String(value.clone()))?;
            cfg = serde_json::from_value(raw)?;

            // Validate before saving
            let errors = config::validate(&cfg);
            if !errors.is_empty() {
                for e in &errors {
                    eprintln!("validation error: {e}");
                }
                anyhow::bail!("config has validation errors; not saved");
            }

            config::save(&cfg, &resolved_path)?;
            if json_mode {
                println!(
                    "{}",
                    serde_json::json!({"status": "ok", "path": path, "value": value})
                );
            } else {
                println!("set {path} = {value}");
            }
        }

        ConfigCommands::Validate => {
            let issues = config::validate(&cfg);
            if json_mode {
                println!(
                    "{}",
                    serde_json::json!({"issues": issues.iter().map(|e| {
                    serde_json::json!({"path": e.path, "message": e.message, "hard": e.hard})
                }).collect::<Vec<_>>()})
                );
            } else if issues.is_empty() {
                println!("config OK");
            } else {
                for e in &issues {
                    let tag = if e.hard { "[ERROR]" } else { "[WARN]" };
                    eprintln!("{tag} {e}");
                }
                if issues.iter().any(|e| e.hard) {
                    std::process::exit(1);
                }
            }
        }

        ConfigCommands::Path => {
            println!("{}", resolved_path.display());
        }
    }

    Ok(())
}

/// Set a value at a dotted path in a JSON object.
fn set_nested_json(
    root: &mut serde_json::Value,
    parts: &[&str],
    value: serde_json::Value,
) -> Result<()> {
    if parts.is_empty() {
        *root = value;
        return Ok(());
    }
    let (head, tail) = parts.split_first().unwrap();
    if let serde_json::Value::Object(map) = root {
        if tail.is_empty() {
            map.insert(head.to_string(), value);
        } else {
            let child = map
                .entry(head.to_string())
                .or_insert_with(|| serde_json::Value::Object(Default::default()));
            set_nested_json(child, tail, value)?;
        }
        Ok(())
    } else {
        Err(anyhow::anyhow!(
            "cannot navigate into non-object at {}",
            head
        ))
    }
}

// ── setup ─────────────────────────────────────────────────────────────────────

pub async fn handle_setup(_root: &Path, cfg: config::RuntimeConfig) -> Result<()> {
    use std::collections::HashMap;
    use urace_settlement::settlement_manager::{SettlementConfig, SettlementManager};
    use urace_work::AnyPlanner;

    println!("urace setup — checking your configuration\n");

    // 1. Check provider keys
    let claude_ok = std::env::var("ANTHROPIC_API_KEY")
        .map(|k| !k.trim().is_empty())
        .unwrap_or(false);
    let openai_ok = std::env::var("OPENAI_API_KEY")
        .map(|k| !k.trim().is_empty())
        .unwrap_or(false);

    if claude_ok {
        println!("  [ok] ANTHROPIC_API_KEY is set (Claude provider active)");
    } else {
        println!("  [!!] ANTHROPIC_API_KEY is NOT set — Claude provider unavailable");
        println!("       set it with: export ANTHROPIC_API_KEY=your-key-here");
    }
    if openai_ok {
        println!("  [ok] OPENAI_API_KEY is set (Codex/OpenAI provider active)");
    } else {
        println!("  [--] OPENAI_API_KEY is not set — Codex provider unavailable");
        println!("       set it with: export OPENAI_API_KEY=your-key-here");
    }

    // 2. Provider mode summary
    let planner = AnyPlanner::new_from_env(60);
    let active = planner.active_planners();
    if claude_ok && openai_ok {
        println!("\n  [**] Compounding mode — dual-planner quality boost: +20–30%");
        println!("       Both Claude and Codex active. Plans will be merged for richer task sets.");
    } else if active.len() == 1 {
        println!("\n  [--] Single-provider mode — dual-planner quality boost unavailable");
        println!("       Add a second provider key to unlock compound planning.");
    } else {
        println!("\n  [!!] No AI providers active — running in stub mode (no LLM planning)");
    }

    // 3. Estimated savings breakdown by layer
    println!("\n  Estimated savings breakdown (typical cycle):");
    if claude_ok || openai_ok {
        println!("    Model selection (Haiku/mini vs Sonnet):  up to 80% cost saving");
        if claude_ok && openai_ok {
            println!("    Provider competition (Claude vs Codex):  5–20% additional saving");
        }
        println!("    Token optimisation (prompt compression):  10–25% additional saving");
        println!("    P2P borrow (when peers available):         up to 30% additional saving");
        println!("    Cache hit (result reuse):                  100% saving");
        if claude_ok && openai_ok {
            println!("    Compound total (all layers active):      up to 92% cost saving");
        } else {
            println!("    Compound total (single provider):        up to 86% cost saving");
        }
    } else {
        println!("    (no providers active — savings unavailable)");
    }

    // 4. Check settlement config
    let settlement_config = SettlementConfig::default();
    let manager = SettlementManager::from_config(&HashMap::new())
        .expect("default settlement config must be valid");

    if settlement_config.rail == "none" {
        println!("\n  [--] Settlement rail: none (internal UCR accounting only)");
        println!("       To enable Lightning: set settlement_rail=managed_lightning and");
        println!("       export STRIKE_API_KEY=your-strike-key (or VOLTAGE_API_KEY)");
        println!(
            "       To enable EVM: set settlement_rail=evm, evm_rpc_url, and evm_contract_address"
        );
    } else {
        println!("\n  [ok] Settlement rail: {}", settlement_config.rail);
    }

    // 5. Dry-run settlement cycle
    let sim = manager.simulate_settle(100);
    println!("\n  [dry-run] {}", sim.description);

    // 6. Estimated earnings per improvement cycle
    use urace_cost::rate::{UcrUsdRate, UCR_TO_USD_DEFAULT};
    let rate = UcrUsdRate::default();
    // A typical improvement cycle earns 1–10 score_delta → 1–10 UCR (at zero issuance).
    let min_ucr = 1u64;
    let max_ucr = 10u64;
    let min_usd = rate.ucr_to_usd(min_ucr * 100_000_000); // 1 UCR in smallest units
    let max_usd = rate.ucr_to_usd(max_ucr * 100_000_000); // 10 UCR in smallest units
                                                          // Dual-provider mode boosts improvement rate by ~20–30%, boosting earnings proportionally.
    let (min_boost, max_boost) = if claude_ok && openai_ok {
        (1.20, 1.30)
    } else {
        (1.0, 1.0)
    };
    println!(
        "\n  [est] Earnings per improvement cycle: {min_ucr}–{max_ucr} UCR\
         (${:.4}–${:.4} at default rate ${UCR_TO_USD_DEFAULT}/UCR)",
        min_usd * min_boost,
        max_usd * max_boost
    );
    if claude_ok && openai_ok {
        println!("       Dual-provider quality boost: +20–30% improvement rate → higher earnings.");
    }
    println!("       Actual earnings depend on score_delta and total supply issued.");

    // 7. Config summary
    println!("\n  Config summary:");
    println!("    auto_goals.enabled:        {}", cfg.auto_goals.enabled);
    println!("    executor.enabled:          {}", cfg.executor.enabled);
    println!("    network.enabled:           {}", cfg.network.enabled);
    println!(
        "    sources.auto_sync:         {}s",
        cfg.sources.auto_sync_interval_s
    );
    println!(
        "    goal_templates:            {} defined",
        cfg.goal_templates.len()
    );

    Ok(())
}

// ── init ──────────────────────────────────────────────────────────────────────

pub async fn handle_init(root: &Path, config_path: Option<&Path>, args: &InitArgs) -> Result<()> {
    // Solo-mode path: initialise a project directory with config.json +
    // capabilities subdir, then print a getting-started summary.
    if args.solo || args.project_dir.is_some() {
        return handle_init_solo(root, args).await;
    }

    let path = config_path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(config::default_config_path);

    if path.exists() && !args.force {
        println!(
            "Config already exists at {}. Use --force to overwrite.",
            path.display()
        );
        return Ok(());
    }

    // Build config from flags or interactive wizard.
    let cfg = if args.non_interactive {
        build_config_from_flags(args)
    } else {
        #[cfg(feature = "interactive-init")]
        {
            run_interactive_wizard(args)?
        }
        #[cfg(not(feature = "interactive-init"))]
        {
            // Interactive wizard not compiled in — fall back to flags.
            println!("note: interactive wizard requires --features interactive-init; using flag defaults");
            build_config_from_flags(args)
        }
    };

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    config::save(&cfg, &path)?;

    // Validate and surface any warnings.
    let issues = config::validate(&cfg);
    for issue in &issues {
        if issue.hard {
            println!("  [!!] {}", issue.message);
        } else {
            println!("  [warn] {}", issue.message);
        }
    }
    println!("Config written to {}  [ok]", path.display());

    // Run doctor inline so the operator sees their setup status immediately.
    println!();
    println!("── Setup check ──────────────────────────────────────────");
    crate::cli_runtime::handle_doctor(root, Some(&path), &cfg).await?;
    Ok(())
}

/// Solo-mode initialisation: create ~/.urace (or --project-dir) with the
/// capabilities subdir and a config.json with solo/auto-approval defaults.
async fn handle_init_solo(root: &Path, args: &InitArgs) -> Result<()> {
    let config_dir = args
        .project_dir
        .clone()
        .unwrap_or_else(|| root.to_path_buf());

    // 1. Create config dir + capabilities subdir (idempotent).
    std::fs::create_dir_all(config_dir.join("capabilities"))?;

    // 2. Write config.json if absent (idempotent).
    let config_path = config_dir.join("config.json");
    if !config_path.exists() {
        let solo_config = serde_json::json!({
            "solo_mode": args.solo,
            "auto_approval": {
                "enabled": true,
                "min_evidence_grade": 2,
                "min_peer_attestations": 3,
                "min_score_delta": 0.15,
                "epoch_budget_cap_ucr": 10_000_000_000u64
            }
        });
        std::fs::write(&config_path, serde_json::to_string_pretty(&solo_config)?)?;
        println!("Created {}", config_path.display());
    } else {
        println!("Already initialized at {}", config_dir.display());
    }

    // 3. Apply language scaffold if requested.
    if let Some(lang) = args.lang.as_deref() {
        match crate::scaffolds::for_lang(lang) {
            Some(scaffold) => {
                let files = scaffold.apply(&config_dir)?;
                if files.is_empty() {
                    println!("scaffold: all {} starter files already exist", lang);
                } else {
                    for f in &files {
                        println!("Created {}", f.display());
                    }
                }
            }
            None => {
                println!("warning: unknown --lang {lang:?} (supported: python, node, go, rust)");
            }
        }
    }

    // 4. Print getting-started summary.
    println!();
    println!("URACE is ready.");
    println!(
        "  Mode: {}",
        if args.solo {
            "Solo (no P2P)"
        } else {
            "Network"
        }
    );
    println!("  Config: {}", config_path.display());
    if let Some(lang) = args.lang.as_deref() {
        println!("  Language: {lang}  →  agents/starter.{}", lang_ext(lang));
    }
    println!();
    println!("Next: urace run --solo");
    Ok(())
}

fn lang_ext(lang: &str) -> &'static str {
    match lang {
        "python" | "py" => "py",
        "node" | "nodejs" | "js" => "js",
        "go" | "golang" => "go",
        "rust" | "rs" => "rs",
        _ => "txt",
    }
}

fn build_config_from_flags(args: &InitArgs) -> config::RuntimeConfig {
    let mut cfg = if args.safe {
        config::RuntimeConfig::safe_mode()
    } else {
        config::RuntimeConfig::optimized()
    };
    let executor_url = args.executor_url.as_ref().or(args.openhands_url.as_ref());
    if let Some(url) = executor_url {
        cfg.executor.openhands_base_url = Some(url.clone());
    }
    cfg
}

#[cfg(feature = "interactive-init")]
fn run_interactive_wizard(args: &InitArgs) -> Result<config::RuntimeConfig> {
    use dialoguer::{Confirm, Input, Select};

    println!("urace init — interactive setup (5 questions)\n");

    // Q1: API key
    let has_key = std::env::var("ANTHROPIC_API_KEY")
        .map(|k| !k.trim().is_empty())
        .unwrap_or(false);
    if has_key {
        let key_preview = std::env::var("ANTHROPIC_API_KEY").unwrap_or_default();
        let short: String = key_preview.chars().take(12).collect();
        let use_it = Confirm::new()
            .with_prompt(format!(
                "ANTHROPIC_API_KEY detected: {short}…  Use it? [Y/n]"
            ))
            .default(true)
            .interact()?;
        if !use_it {
            println!("  note: set ANTHROPIC_API_KEY before running `urace run`");
        }
    } else {
        println!("  note: ANTHROPIC_API_KEY not set — planning will use stub mode.");
        println!("        Set the env var before running `urace run`.");
    }

    // Q2: Executor URL
    let executor_url_default = args
        .executor_url
        .as_ref()
        .or(args.openhands_url.as_ref())
        .cloned()
        .unwrap_or_default();
    let executor_url_input: String = Input::new()
        .with_prompt("OpenHands executor URL (leave blank to skip)")
        .default(executor_url_default)
        .allow_empty(true)
        .interact_text()?;
    let executor_url = if executor_url_input.trim().is_empty() {
        None
    } else {
        Some(executor_url_input.trim().to_string())
    };

    // Q3: Settlement rail
    let rails = &["none", "managed_lightning", "evm"];
    let rail_idx = Select::new()
        .with_prompt("Settlement rail")
        .items(rails)
        .default(1)
        .interact()?;
    let _rail = rails[rail_idx];

    // Q4: Safe mode
    let safe = Confirm::new()
        .with_prompt("Safe mode (Balanced autonomy, $1/day budget)? [y/N]")
        .default(false)
        .interact()?;

    // Build config
    let mut cfg = if safe {
        config::RuntimeConfig::safe_mode()
    } else {
        config::RuntimeConfig::optimized()
    };
    if let Some(url) = executor_url {
        cfg.executor.openhands_base_url = Some(url);
    }

    // Q5: Confirm
    let preview = serde_json::to_string_pretty(&cfg).unwrap_or_default();
    println!("\nConfig preview:\n{preview}\n");
    let confirm = Confirm::new()
        .with_prompt("Write this config?")
        .default(true)
        .interact()?;
    if !confirm {
        anyhow::bail!("init cancelled by operator");
    }

    Ok(cfg)
}
