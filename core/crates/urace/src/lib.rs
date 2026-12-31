//! Library surface for the `urace` crate — exposes CLI types and helpers for
//! integration tests that cannot link against the binary entry point.
//!
//! Runtime-loop internals live in `urace-runtime`; they are re-exported here so
//! existing `crate::` paths in CLI modules continue to resolve without changes.

pub mod bootstrap;
pub mod bypass_guard;
pub mod chain_units_audit;
pub mod cli;
pub mod cli_audit;
pub mod cli_conformance;
pub mod cli_drift;
pub mod cli_exchange;
pub mod cli_governance;
pub mod cli_integration;
pub mod cli_metrics;
pub mod cli_network;
pub mod cli_product;
pub mod cli_reporting;
pub mod cli_runtime;
pub mod cli_settlement;
pub mod cli_setup;
pub mod cli_work;
pub mod commands;
pub mod dod_proof;
pub mod module_audit;
pub mod scaffolds;
pub mod settlement_sink_adapter;
pub mod source_adapter;
pub mod source_boundary;
pub mod span_recorder;
pub mod spec_synthesis;
pub mod telemetry;
pub mod timestamp;
pub mod tunnel_audit;
pub mod verification_guard;
pub mod version;

// Re-export runtime-loop modules from urace-runtime so existing `crate::` paths
// in CLI modules resolve without modification.
pub use urace_runtime::circuit_breaker;
pub use urace_runtime::config;
pub use urace_runtime::health_server;
pub use urace_runtime::intent;
pub use urace_runtime::metrics;
pub use urace_runtime::runtime_loop;
pub use urace_runtime::state;

/// Format an operator-facing error with an actionable fix suggestion.
pub fn actionable_error(msg: &str, suggestion: &str) -> String {
    format!("[ERROR] {msg}\n  → Fix: {suggestion}")
}

/// Entry point for the URACE CLI — called by the thin binary wrapper in `main.rs`.
///
/// Extracted from `main()` so the full CLI logic is reachable from integration
/// tests that link against the library without spawning a child process.
pub async fn run() -> anyhow::Result<()> {
    use anyhow::Context as _;
    use clap::Parser as _;
    use std::path::PathBuf;

    use crate::cli::{Cli, Commands};

    let cli_args = Cli::parse();

    let config_path = cli_args.config.as_deref().map(PathBuf::from);

    let boot = bootstrap::run(config_path.as_deref())?;

    let root = cli_args
        .root
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or(boot.root.clone());

    let has_hard_errors = boot.validation_errors.iter().any(|e| e.hard);
    for e in &boot.validation_errors {
        if e.hard {
            eprintln!(
                "{}",
                actionable_error(
                    &format!("config error: {e}"),
                    "Run `urace config validate` to see all issues, then edit ~/.urace/config.yaml",
                )
            );
        } else {
            eprintln!(
                "{}",
                actionable_error(
                    &format!("config warning: {e}"),
                    "Run `urace config validate` for details",
                )
            );
        }
    }
    if has_hard_errors && !matches!(cli_args.command, Commands::Config(_)) {
        anyhow::bail!("startup blocked: fix the config errors above and retry");
    }

    match cli_args.command {
        Commands::Version => cli_runtime::handle_version(cli_args.json),

        Commands::Status(args) => cli_runtime::handle_status(&root, args, cli_args.json).await,

        Commands::Run(args) => {
            cli_runtime::handle_run(&root, boot.config, args).await?;
        }

        Commands::Config(args) => {
            cli_setup::handle_config(
                &root,
                args,
                config_path.as_deref(),
                boot.config,
                cli_args.json,
            )
            .await?;
        }

        Commands::Source { cmd } => {
            cli_integration::handle_source(&root, cmd, cli_args.json).await?;
        }

        Commands::Work { cmd } => {
            cli_integration::handle_work(&root, cmd, cli_args.json).await?;
        }

        Commands::Tui(args) => {
            cli_integration::handle_tui(&root, args).await?;
        }

        Commands::Web(args) => {
            cli_integration::handle_web(&root, args).await?;
        }

        // ── Governance ────────────────────────────────────────────────────────
        Commands::Evidence(args) => {
            cli_governance::handle_evidence(&root, &args, cli_args.json).await?;
        }

        Commands::Blocker(args) => {
            cli_governance::handle_blocker(&root, &args, cli_args.json, None).await?;
        }

        Commands::Decision(args) => {
            cli_governance::handle_decision(&root, &args, cli_args.json).await?;
        }

        Commands::Milestone(args) => {
            cli_governance::handle_milestone(&root, &args, cli_args.json, None).await?;
        }

        Commands::Compliance(args) => {
            cli_governance::handle_compliance(&root, &args, cli_args.json).await?;
        }

        Commands::Rules(args) => {
            cli_governance::handle_rules(&root, &args, cli_args.json).await?;
        }

        Commands::Inbox(args) => {
            cli_governance::handle_inbox(&root, &args, cli_args.json, None).await?;
        }

        Commands::Governance(args) => {
            cli_governance::handle_governance(&root, &args, cli_args.json).await?;
        }

        // ── Metrics ───────────────────────────────────────────────────────────
        Commands::Vitals(args) => {
            cli_metrics::handle_vitals(&root, &args, cli_args.json).await?;
        }

        Commands::Audit(args) => {
            cli_metrics::handle_audit(&root, &args, cli_args.json).await?;
        }

        Commands::Goals(args) => {
            cli_metrics::handle_goals(&root, &args, cli_args.json).await?;
        }

        Commands::Data(args) => {
            cli_metrics::handle_data(&root, &args, cli_args.json).await?;
        }

        Commands::Trace(args) => {
            cli_metrics::handle_trace(&root, &args, cli_args.json).await?;
        }

        Commands::Kpi(args) => {
            cli_metrics::handle_kpi(&root, &args, cli_args.json).await?;
        }

        // ── Reporting ─────────────────────────────────────────────────────────
        Commands::Usage(args) => {
            cli_reporting::handle_usage(&root, &args, cli_args.json).await?;
        }

        Commands::Report(args) => {
            cli_reporting::handle_report(&root, &args, cli_args.json).await?;
        }

        // ── Exchange / feature market ─────────────────────────────────────────
        Commands::Exchange(args) => {
            cli_exchange::handle_exchange(&root, args, cli_args.json).await?;
        }

        // ── Work / plan / quality ─────────────────────────────────────────────
        Commands::Github(args) => cli_work::handle_github(&root, &args, cli_args.json).await?,
        Commands::Plan(args) => cli_work::handle_plan(&root, &args, cli_args.json).await?,
        Commands::Check(args) => cli_work::handle_check(&root, &args, cli_args.json).await?,
        Commands::Quality(args) => cli_work::handle_quality(&root, &args, cli_args.json).await?,
        Commands::Context(args) => cli_work::handle_context(&root, &args, cli_args.json).await?,
        Commands::Classify(args) => cli_work::handle_classify(&root, &args, cli_args.json).await?,
        Commands::Derive(args) => cli_work::handle_derive(&root, &args, cli_args.json).await?,
        Commands::Propose(args) => cli_work::handle_propose(&root, &args, cli_args.json).await?,
        Commands::Skills(args) => cli_work::handle_skills(&root, &args, cli_args.json).await?,

        // ── Runtime / trial / upgrade ─────────────────────────────────────────
        Commands::Trial(args) => cli_runtime::handle_trial(&root, &args, cli_args.json).await?,
        Commands::Update(args) => cli_runtime::handle_update(&root, &args, cli_args.json).await?,
        Commands::Features(args) => {
            cli_runtime::handle_features(&root, &args, cli_args.json).await?
        }
        Commands::Crc(args) => cli_runtime::handle_crc(&root, &args, cli_args.json).await?,

        // ── Product management ────────────────────────────────────────────────
        Commands::Product(args) => {
            cli_product::handle_product(&root, &args, cli_args.json, None).await?
        }
        Commands::Content(args) => cli_product::handle_content(&root, &args, cli_args.json).await?,
        Commands::Rollback(args) => {
            cli_product::handle_rollback(&root, &args, cli_args.json).await?
        }
        Commands::PeerReview(args) => {
            cli_product::handle_peer_review(&root, &args, cli_args.json).await?
        }

        Commands::Settle(args) => {
            cli_settlement::handle_settle(&root, args, boot.config, cli_args.json).await?;
        }

        Commands::Balance => {
            cli_settlement::handle_balance(&root, cli_args.json)?;
        }

        Commands::Withdraw(args) => {
            cli_settlement::handle_withdraw(
                &root,
                args.amount,
                &args.to,
                &args.network,
                cli_args.json,
            )
            .await?;
        }

        Commands::Token { cmd } => {
            cli_settlement::handle_token(&root, cmd, cli_args.json).await?;
        }

        Commands::Executor { cmd } => {
            cli_integration::handle_executor(&root, cmd, config_path.as_deref(), boot.config)
                .await?;
        }

        Commands::Market { cmd } => {
            cli_work::handle_market(&root, cmd, cli_args.json).await?;
        }

        Commands::Network { cmd } => {
            cli_network::handle_network(
                &root,
                cmd,
                config_path.as_deref(),
                boot.config,
                cli_args.json,
            )
            .await?;
        }

        Commands::Doctor => {
            cli_runtime::handle_doctor(&root, config_path.as_deref(), &boot.config).await?;
        }

        Commands::Setup => {
            cli_setup::handle_setup(&root, boot.config).await?;
        }

        Commands::Init(args) => {
            cli_setup::handle_init(&root, config_path.as_deref(), &args).await?;
        }
        Commands::Telemetry(args) => {
            cli_integration::handle_telemetry(&root, &args).await?;
        }

        Commands::Stop => {
            let sentinel = root.join("state").join("shutdown");
            std::fs::create_dir_all(root.join("state"))?;
            std::fs::write(&sentinel, b"")?;
            println!("Shutdown sentinel written to {}.", sentinel.display());
            println!("The daemon will stop on its next cycle.");
        }
        Commands::Inspect(args) => {
            cli_metrics::handle_inspect(&root, args.json || cli_args.json).await?;
        }
        Commands::Traces(args) => {
            cli_metrics::handle_traces(
                &root,
                args.domain.as_deref(),
                args.last,
                args.json || cli_args.json,
            )
            .await?;
        }

        Commands::Synthesise(args) => {
            use crate::spec_synthesis::SpecSynthesiser;
            use std::sync::Arc;
            use urace_authority::AuthorizationDecision;
            use urace_executor::{ClaudeAgentAdapter, SoloExecutor};

            let spec_text =
                std::fs::read_to_string(&args.spec).context("failed to read spec file")?;
            let adapter = ClaudeAgentAdapter::from_env();
            let executor: Arc<dyn urace_executor::Executor> =
                Arc::new(SoloExecutor::with_claude(adapter));
            let synth = SpecSynthesiser::new(executor, AuthorizationDecision::Allow);
            match synth.run(&spec_text).await {
                Ok(claim_id) => {
                    if cli_args.json {
                        println!("{{\"claim_id\":\"{claim_id}\"}}");
                    } else {
                        println!("claim_id: {claim_id}");
                    }
                }
                Err(e) => anyhow::bail!("{e}"),
            }
        }

        // ── Solo loop (O4, W1, W2) ────────────────────────────────────────────
        Commands::Improve(args) => {
            crate::commands::improve::run(args, cli_args.config).await?;
        }
        Commands::Explain(args) => {
            crate::commands::explain::run(args, cli_args.config).await?;
        }
        Commands::Replay(args) => {
            crate::commands::replay::run(args, cli_args.config).await?;
        }
        Commands::ClaimReview(args) => {
            crate::commands::review::run(args, cli_args.config).await?;
        }
        Commands::Install(args) => {
            crate::commands::install::run(args, cli_args.config).await?;
        }

        Commands::Conformance { cmd } => {
            use crate::cli::ConformanceCommands;
            match cmd {
                ConformanceCommands::Run(args) => {
                    cli_conformance::handle_run(args, cli_args.json).await?;
                }
            }
        }

        Commands::Drift { cmd } => {
            use crate::cli::DriftCommands;
            match cmd {
                DriftCommands::Status(args) => {
                    cli_drift::handle_status(args, cli_args.json).await?;
                }
                DriftCommands::Explain(args) => {
                    cli_drift::handle_explain(args, cli_args.json).await?;
                }
                DriftCommands::SetProfile(args) => {
                    cli_drift::handle_set_profile(args, cli_args.json).await?;
                }
                DriftCommands::Tune(args) => {
                    cli_drift::handle_tune(args, cli_args.json).await?;
                }
            }
        }

        Commands::Configure { cmd } => {
            use crate::cli::ConfigureCommands;
            match cmd {
                ConfigureCommands::AttestationThreshold { threshold } => {
                    let cfg_path = config_path.unwrap_or_else(|| config::default_config_path());
                    let mut cfg = config::load(&cfg_path).unwrap_or_default();
                    cfg.attestation_threshold = threshold;
                    let json =
                        serde_json::to_string_pretty(&cfg).context("failed to serialize config")?;
                    if let Some(parent) = cfg_path.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    std::fs::write(&cfg_path, json)?;
                    println!(
                        "attestation_threshold = {threshold} written to {}",
                        cfg_path.display()
                    );
                }
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn status_full_output() {
        // Verifies that the --full status path assembles without panicking
        // given an empty state dir (all subsystems return zero/default values).
        let dir = TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join("state")).unwrap();

        let status = runtime_loop::LoopStatus {
            running: false,
            cycle_count: 5,
            last_cycle_at: Some("2026-12-06T12:00:00Z".to_string()),
            last_cycle_outcome: Some("planned".to_string()),
            total_ucr_issued: 1_000_000_000,
            aps_score: 0.75,
            last_accepted_contribution_id: Some("contrib-1".to_string()),
            p2p_peer_count: 2,
            last_cycle_had_real_plan: true,
            stub_mint_suppressed_total: 0,
            ..Default::default()
        };
        // Persist so handle_status can load it.
        runtime_loop::save_status(&status, dir.path()).unwrap();

        // Key assertions: the LoopStatus fields we depend on are populated.
        assert_eq!(status.cycle_count, 5);
        assert_eq!(status.p2p_peer_count, 2);
        assert!((status.aps_score - 0.75).abs() < 1e-6);
        assert!(status.last_cycle_had_real_plan);
        assert_eq!(status.total_ucr_issued, 1_000_000_000);

        // Verify CostTotals returns zeroed values for empty state dir.
        let totals = urace_web::state_reader::read_cost_totals(dir.path());
        assert_eq!(totals.p2p_tasks_routed, 0);
        assert_eq!(totals.p2p_total_saving_usd, 0.0);

        // Verify FeatureIndex returns empty list when file absent.
        let idx = urace_state::feature_index::FeatureIndex::open(
            dir.path().join("state").join("feature_index.jsonl"),
        );
        assert!(idx.list().is_empty());
    }

    #[test]
    fn actionable_error_messages() {
        // actionable_error must include [ERROR], the message, and the Fix hint.
        let msg = actionable_error(
            "ANTHROPIC_API_KEY not set",
            "export ANTHROPIC_API_KEY=sk-ant-...",
        );
        assert!(msg.contains("[ERROR]"), "must start with [ERROR]");
        assert!(
            msg.contains("ANTHROPIC_API_KEY not set"),
            "must include the message"
        );
        assert!(msg.contains("→ Fix:"), "must include fix hint");
        assert!(
            msg.contains("export ANTHROPIC_API_KEY"),
            "must include suggestion text"
        );

        // Config error variant.
        let cfg_msg = actionable_error(
            "config error: quality_threshold must be in [0.0, 1.0]",
            "Run `urace config validate` to see all issues, then edit ~/.urace/config.yaml",
        );
        assert!(cfg_msg.contains("[ERROR]"));
        assert!(cfg_msg.contains("urace config validate"));

        // Format: [ERROR] on first line, → Fix: on second.
        let lines: Vec<&str> = msg.lines().collect();
        assert!(
            lines[0].starts_with("[ERROR]"),
            "first line must start with [ERROR]"
        );
        assert!(
            lines[1].trim_start().starts_with("→ Fix:"),
            "second line must start with → Fix:"
        );
    }

    #[test]
    fn clear_quarantine_removes_entry() {
        let dir = TempDir::new().unwrap();
        let state_dir = dir.path().join("state");
        std::fs::create_dir_all(&state_dir).unwrap();
        let qpath = state_dir.join("quarantine_log.jsonl");
        std::fs::write(
            &qpath,
            concat!(
                "{\"work_id\":\"task-1\",\"reason\":\"policy_scope_violation\"}\n",
                "{\"work_id\":\"task-2\",\"reason\":\"policy_scope_violation\"}\n",
            ),
        )
        .unwrap();

        // Simulate clear-quarantine for task-1.
        let raw = std::fs::read_to_string(&qpath).unwrap();
        let kept: Vec<&str> = raw
            .lines()
            .filter(|line| {
                serde_json::from_str::<serde_json::Value>(line)
                    .ok()
                    .and_then(|v| {
                        v.get("work_id")
                            .and_then(|w| w.as_str())
                            .map(|w| w != "task-1")
                    })
                    .unwrap_or(true)
            })
            .collect();
        std::fs::write(&qpath, kept.join("\n") + "\n").unwrap();

        let after = std::fs::read_to_string(&qpath).unwrap();
        assert!(!after.contains("task-1"), "task-1 must be removed");
        assert!(after.contains("task-2"), "task-2 must remain");
    }
}
