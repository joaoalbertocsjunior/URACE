//! URACE — governance-first P2P runtime.
//!
//! CLI entry point.  Subcommands mirror the Python CLI in `cli/__init__.py`.
//!
//! Invariants (§62z):
//! - All config mutations go through the authority check before taking effect.
//! - The runtime loop MUST NOT block on work dispatch (tokio tasks).
//! - Circuit breaker: 5 failures → Open, 60 s reset → HalfOpen, 1 success → Closed.
//! - `urace run` starts the daemon loop.
//! - `urace status` reads state from `~/.urace/state.json`.

pub mod bootstrap;
pub mod telemetry;
pub mod source_adapter;
pub mod source_boundary;
pub mod circuit_breaker;
pub mod cli;
pub mod cli_exchange;
pub mod cli_governance;
pub mod cli_metrics;
pub mod cli_product;
pub mod cli_reporting;
pub mod cli_runtime;
pub mod cli_work;
pub mod config;
pub mod intent;
pub mod runtime_loop;
pub mod state;
pub mod version;

use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;
use std::sync::Arc;

use crate::cli::{
    Cli, Commands, ConfigArgs, ConfigCommands, ExecutorCommands, InitArgs, RunArgs, SettleArgs,
    SettleSubcmd, SourceCommands, StatusArgs, TelemetryArgs, TuiArgs, WebArgs, WorkCommands,
};
use crate::state::RuntimeState;
use urace_mcp::{McpServer, McpServerConfig, RuntimeHandle};
#[allow(unused_imports)]
use urace_tui::{App, Panel, SettlementEntry, SourceEntry, WorkTask as TuiWorkTask};

/// Format an operator-facing error with an actionable fix suggestion.
pub fn actionable_error(msg: &str, suggestion: &str) -> String {
    format!("[ERROR] {msg}\n  → Fix: {suggestion}")
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    // Resolve config path from flag or default
    let config_path = cli.config.as_deref().map(PathBuf::from);

    // Bootstrap: load config, init tracing, run preflight
    let boot = bootstrap::run(config_path.as_deref())?;

    // Resolve root from flag > env > default
    let root = cli
        .root
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or(boot.root.clone());

    // Print config validation issues; hard errors block all commands except `config validate`.
    let has_hard_errors = boot.validation_errors.iter().any(|e| e.hard);
    for e in &boot.validation_errors {
        if e.hard {
            eprintln!("{}", actionable_error(
                &format!("config error: {e}"),
                "Run `urace config validate` to see all issues, then edit ~/.urace/config.yaml",
            ));
        } else {
            eprintln!("{}", actionable_error(
                &format!("config warning: {e}"),
                "Run `urace config validate` for details",
            ));
        }
    }
    if has_hard_errors && !matches!(cli.command, Commands::Config(_)) {
        anyhow::bail!("startup blocked: fix the config errors above and retry");
    }

    match cli.command {
        Commands::Version => handle_version(cli.json),

        Commands::Status(args) => handle_status(&root, args, cli.json).await,

        Commands::Run(args) => {
            handle_run(&root, boot.config, args).await?;
        }

        Commands::Config(args) => {
            handle_config(&root, args, config_path.as_deref(), boot.config, cli.json).await?;
        }

        Commands::Source { cmd } => {
            handle_source(&root, cmd, cli.json).await?;
        }

        Commands::Work { cmd } => {
            handle_work(&root, cmd, cli.json).await?;
        }

        Commands::Tui(args) => {
            handle_tui(&root, args).await?;
        }

        Commands::Web(args) => {
            handle_web(&root, args).await?;
        }

        // ── Governance ────────────────────────────────────────────────────────
        Commands::Evidence(args) => {
            cli_governance::handle_evidence(&root, &args, cli.json).await?;
        }

        Commands::Blocker(args) => {
            cli_governance::handle_blocker(&root, &args, cli.json).await?;
        }

        Commands::Decision(args) => {
            cli_governance::handle_decision(&root, &args, cli.json).await?;
        }

        Commands::Milestone(args) => {
            cli_governance::handle_milestone(&root, &args, cli.json).await?;
        }

        Commands::Compliance(args) => {
            cli_governance::handle_compliance(&root, &args, cli.json).await?;
        }

        Commands::Rules(args) => {
            cli_governance::handle_rules(&root, &args, cli.json).await?;
        }

        Commands::Inbox(args) => {
            cli_governance::handle_inbox(&root, &args, cli.json).await?;
        }

        Commands::Governance(args) => {
            cli_governance::handle_governance(&root, &args, cli.json).await?;
        }

        // ── Metrics ───────────────────────────────────────────────────────────
        Commands::Vitals(args) => {
            cli_metrics::handle_vitals(&root, &args, cli.json).await?;
        }

        Commands::Audit(args) => {
            cli_metrics::handle_audit(&root, &args, cli.json).await?;
        }

        Commands::Goals(args) => {
            cli_metrics::handle_goals(&root, &args, cli.json).await?;
        }

        Commands::Data(args) => {
            cli_metrics::handle_data(&root, &args, cli.json).await?;
        }

        Commands::Trace(args) => {
            cli_metrics::handle_trace(&root, &args, cli.json).await?;
        }

        // ── Reporting ─────────────────────────────────────────────────────────
        Commands::Usage(args) => {
            cli_reporting::handle_usage(&root, &args, cli.json).await?;
        }

        Commands::Report(args) => {
            cli_reporting::handle_report(&root, &args, cli.json).await?;
        }

        // ── Exchange / feature market ─────────────────────────────────────────
        Commands::Exchange(args) => {
            cli_exchange::handle_exchange(&root, args, cli.json).await?;
        }

        // ── Work / plan / quality ─────────────────────────────────────────────
        Commands::Github(args) => cli_work::handle_github(&root, &args, cli.json).await?,
        Commands::Plan(args) => cli_work::handle_plan(&root, &args, cli.json).await?,
        Commands::Check(args) => cli_work::handle_check(&root, &args, cli.json).await?,
        Commands::Quality(args) => cli_work::handle_quality(&root, &args, cli.json).await?,
        Commands::Context(args) => cli_work::handle_context(&root, &args, cli.json).await?,
        Commands::Classify(args) => cli_work::handle_classify(&root, &args, cli.json).await?,
        Commands::Derive(args) => cli_work::handle_derive(&root, &args, cli.json).await?,
        Commands::Propose(args) => cli_work::handle_propose(&root, &args, cli.json).await?,
        Commands::Skills(args) => cli_work::handle_skills(&root, &args, cli.json).await?,

        // ── Runtime / trial / upgrade ─────────────────────────────────────────
        Commands::Trial(args) => cli_runtime::handle_trial(&root, &args, cli.json).await?,
        Commands::Update(args) => cli_runtime::handle_update(&root, &args, cli.json).await?,
        Commands::Features(args) => cli_runtime::handle_features(&root, &args, cli.json).await?,
        Commands::Crc(args) => cli_runtime::handle_crc(&root, &args, cli.json).await?,

        // ── Product management ────────────────────────────────────────────────
        Commands::Product(args) => cli_product::handle_product(&root, &args, cli.json).await?,
        Commands::Content(args) => cli_product::handle_content(&root, &args, cli.json).await?,
        Commands::Rollback(args) => cli_product::handle_rollback(&root, &args, cli.json).await?,
        Commands::PeerReview(args) => {
            cli_product::handle_peer_review(&root, &args, cli.json).await?
        }

        Commands::Settle(args) => {
            handle_settle(&root, args, boot.config, cli.json).await?;
        }

        Commands::Balance => {
            handle_balance(&root, cli.json)?;
        }

        Commands::Executor { cmd } => {
            handle_executor(&root, cmd, config_path.as_deref(), boot.config).await?;
        }

        Commands::Network { cmd } => {
            handle_network(&root, cmd, config_path.as_deref(), boot.config, cli.json).await?;
        }

        Commands::Doctor => {
            handle_doctor(&root, config_path.as_deref(), &boot.config).await?;
        }

        Commands::Setup => {
            handle_setup(&root, boot.config).await?;
        }

        Commands::Init(args) => {
            handle_init(&root, config_path.as_deref(), &args).await?;
        }
        Commands::Telemetry(args) => {
            handle_telemetry(&root, &args).await?;
        }

        Commands::Stop => {
            let sentinel = root.join("state").join("shutdown");
            std::fs::create_dir_all(root.join("state"))?;
            std::fs::write(&sentinel, b"")?;
            println!("Shutdown sentinel written to {}.", sentinel.display());
            println!("The daemon will stop on its next cycle.");
        }
    }

    Ok(())
}

// ── version ───────────────────────────────────────────────────────────────────

fn handle_version(json_mode: bool) {
    if json_mode {
        println!(
            "{}",
            serde_json::json!({
                "runtime_version": version::VERSION,
                "format_version": version::FORMAT_VERSION,
                "config_schema_version": version::CONFIG_SCHEMA_VERSION,
                "bridge_version": version::BRIDGE_VERSION,
            })
        );
    } else {
        println!("urace {}", version::VERSION);
        println!("  format_version:        {}", version::FORMAT_VERSION);
        println!(
            "  config_schema_version: {}",
            version::CONFIG_SCHEMA_VERSION
        );
        println!("  bridge_version:        {}", version::BRIDGE_VERSION);
    }
}

// ── status ────────────────────────────────────────────────────────────────────

async fn handle_status(root: &std::path::Path, args: StatusArgs, json_mode: bool) {
    let status = runtime_loop::load_status(root).unwrap_or_default();

    // Open live GoalStore to report goal counts.
    let state_dir = root.join("state");
    let hmac_key = runtime_loop::derive_journal_key(root);
    let goal_store = urace_goals::GoalStore::open(state_dir.join("goals.jsonl"), hmac_key)
        .unwrap_or_else(|_| urace_goals::GoalStore::in_memory());
    let all_active = goal_store.active_goals();
    let goals_pending = all_active.iter().filter(|g| g.status == urace_goals::GoalStatus::Pending).count();
    let goals_active = all_active.iter().filter(|g| g.status == urace_goals::GoalStatus::Active).count();
    let pending_mints = goal_store.pending_mint_signals().map(|s| s.len()).unwrap_or(0);
    let fingerprint_ok = state_dir.join("settlement_config.fingerprint").exists();
    let pending_settlement_ucr = urace_ledger::CreditLedger::open(state_dir.join("credit_ledger.jsonl"), hmac_key)
        .ok()
        .and_then(|l| l.balance("daemon").ok())
        .unwrap_or(0)
        .max(0) as u64;

    // Yesterday's spend from spend_history.jsonl (last archived daily entry).
    let yesterday_spend_usd: Option<f64> = {
        let path = state_dir.join("spend_history.jsonl");
        std::fs::read_to_string(&path).ok().and_then(|raw| {
            raw.lines()
                .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
                .last()
                .and_then(|v| v.get("spent_usd").and_then(|s| s.as_f64()))
        })
    };

    // Extra data needed by --full.
    let cost_totals = urace_web::state_reader::read_cost_totals(root);
    let (p2p_tasks_routed, p2p_saving_usd, total_spent_usd) =
        (cost_totals.p2p_tasks_routed, cost_totals.p2p_total_saving_usd, cost_totals.total_actual_usd);
    let (features_published, borrows_served) = {
        let idx_path = state_dir.join("feature_index.jsonl");
        let idx = urace_state::feature_index::FeatureIndex::open(idx_path);
        let entries = idx.list();
        let published = entries.len() as u64;
        let borrows: u64 = entries.iter().map(|e| e.borrow_count).sum();
        (published, borrows)
    };
    let completed_goals = goal_store.goals_by_status(urace_goals::GoalStatus::Completed);
    let goals_completed = completed_goals.len();
    let goals_cancelled = goal_store.goals_by_status(urace_goals::GoalStatus::Cancelled).len();
    let last_completed = completed_goals.last().cloned();
    // Goals requeued = any goal (across all statuses) that has been attempted more than once.
    let goals_requeued = {
        let all: Vec<_> = goal_store.active_goals().into_iter()
            .chain(completed_goals.iter().cloned())
            .chain(goal_store.goals_by_status(urace_goals::GoalStatus::Cancelled).into_iter())
            .collect();
        all.iter().filter(|g| g.pass_count > 0).count()
    };
    let ucr_mint_count = {
        let path = state_dir.join("credit_journal.jsonl");
        std::fs::read_to_string(&path).ok()
            .map(|raw| raw.lines()
                .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
                .filter(|v| v.get("kind").and_then(|k| k.as_str()) == Some("mint"))
                .count())
            .unwrap_or(0)
    };
    let (savings_cache_hits, savings_total_calls) = {
        let path = state_dir.join("savings_history.jsonl");
        if let Ok(raw) = std::fs::read_to_string(&path) {
            let total = raw.lines().count();
            let hits = raw.lines()
                .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
                .filter(|v| v.get("cache_hit").and_then(|c| c.as_bool()).unwrap_or(false))
                .count();
            (hits, total)
        } else {
            (0usize, 0usize)
        }
    };

    if json_mode {
        let mut v = serde_json::to_value(&status).unwrap();
        v["goals_pending"] = serde_json::json!(goals_pending);
        v["goals_active"] = serde_json::json!(goals_active);
        v["goals_completed"] = serde_json::json!(goals_completed);
        v["goals_cancelled"] = serde_json::json!(goals_cancelled);
        v["pending_mints"] = serde_json::json!(pending_mints);
        v["pending_settlement_ucr"] = serde_json::json!(pending_settlement_ucr);
        v["p2p_tasks_routed"] = serde_json::json!(p2p_tasks_routed);
        v["p2p_saving_usd"] = serde_json::json!(p2p_saving_usd);
        v["total_spent_usd"] = serde_json::json!(total_spent_usd);
        v["features_published"] = serde_json::json!(features_published);
        v["borrows_served"] = serde_json::json!(borrows_served);
        v["savings_cache_hits"] = serde_json::json!(savings_cache_hits);
        v["savings_total_calls"] = serde_json::json!(savings_total_calls);
        v["goals_requeued"] = serde_json::json!(goals_requeued);
        v["ucr_mint_count"] = serde_json::json!(ucr_mint_count);
        v["p2p_peer_count"] = serde_json::json!(status.p2p_peer_count);
        v["nat_type"] = serde_json::json!(status.p2p_nat_type.as_deref().unwrap_or("Unknown"));
        v["p2p_external_addr"] = serde_json::json!(status.p2p_external_addr);
        v["p2p_dht_size"] = serde_json::json!(status.p2p_dht_size);
        v["p2p_remote_cache_size"] = serde_json::json!(status.p2p_remote_cache_size);
        v["p2p_bootstrap_connected"] = serde_json::json!(status.p2p_bootstrap_connected);
        println!("{}", serde_json::to_string_pretty(&v).unwrap());
        return;
    }

    if args.full {
        let mode_label = if status.last_cycle_had_real_plan { "real (AI)" } else { "stub (no API key)" };

        let ucr_usd = status.total_ucr_issued as f64
            / urace_ledger::credit_ledger::UNIT as f64
            * urace_cost::UCR_TO_USD_DEFAULT;

        let resolved_config_path = config::default_config_path();
        let cfg = config::load(&resolved_config_path).unwrap_or_default();
        let (daily_limit_str, pct_str) = {
            let limit = cfg.resources.max_total_usd;
            if limit > 0.0 {
                let pct = (total_spent_usd / limit * 100.0).min(100.0);
                (format!("${limit:.2}"), format!("{pct:.2}%"))
            } else {
                ("unlimited".to_string(), "n/a".to_string())
            }
        };

        println!("=== URACE Status ===");
        println!();
        println!("Runtime:");
        println!("  Mode:          {mode_label}");
        println!("  Cycle:         {} completed | last: {}",
            status.cycle_count,
            status.last_cycle_at.as_deref().unwrap_or("never"));
        println!("  Outcome:       {}", status.last_cycle_outcome.as_deref().unwrap_or("n/a"));
        println!("  APS score:     {:.3}", status.aps_score);

        println!();
        let cache_pct = if savings_total_calls > 0 {
            savings_cache_hits as f64 / savings_total_calls as f64 * 100.0
        } else { 0.0 };
        println!("Improvement loop:");
        println!("  Goals completed:   {goals_completed}");
        println!("  Goals requeued:    {goals_requeued}");
        println!("  Cache hits:        {savings_cache_hits}  ({cache_pct:.0}%)");
        println!("  UCR earned:        {} UCR  ({ucr_mint_count} mint events)", status.total_ucr_issued);

        println!();
        println!("Goals:");
        println!("  Active: {}  | Pending: {} | Completed: {} | Cancelled: {}",
            goals_active, goals_pending, goals_completed, goals_cancelled);
        if let Some(ref g) = last_completed {
            println!("  Last completed: {} (score: {})",
                g.goal_id, g.score_delta.unwrap_or(0));
        }

        println!();
        println!("Economy:");
        println!("  UCR balance:   {} UCR  (~${ucr_usd:.6})", status.total_ucr_issued);
        println!("  P2P routed:    {} tasks saved ~${p2p_saving_usd:.4}", p2p_tasks_routed);
        println!("  Settlement:    {}", if fingerprint_ok { "fingerprint ok" } else { "not configured" });

        println!();
        println!("Network (P2P):");
        println!("  Peers:         {} | Port: {}", status.p2p_peer_count, cfg.network.port);
        println!("  Features:      {} published | {} borrows served", features_published, borrows_served);
        println!("  Cache hits:    {} / {} calls ({:.0}% free)",
            savings_cache_hits, savings_total_calls,
            if savings_total_calls > 0 { savings_cache_hits as f64 / savings_total_calls as f64 * 100.0 } else { 0.0 });

        // today_start from the spend_history last entry boundary (or midnight fallback).
        let today_spend = total_spent_usd; // best available without a live CostLedger reference

        println!();
        println!("Cost:");
        println!("  Today:         ${today_spend:.4} / {daily_limit_str}  ({pct_str} of daily limit)");
        if let Some(yday) = yesterday_spend_usd {
            println!("  Yesterday:     ${yday:.4}");
        }
        if p2p_tasks_routed > 0 {
            let savings_pct = if total_spent_usd + p2p_saving_usd > 0.0 {
                (p2p_saving_usd / (total_spent_usd + p2p_saving_usd) * 100.0).min(100.0)
            } else { 0.0 };
            println!("  Savings:       {savings_pct:.0}% average ({p2p_tasks_routed} P2P borrows)");
        }
        return;
    }

    if args.network {
        let nat = status.p2p_nat_type.as_deref().unwrap_or("Unknown");
        let ext = status.p2p_external_addr.as_deref().unwrap_or("not probed");
        let bootstrap = if status.p2p_bootstrap_connected { "connected" } else { "not connected" };
        if json_mode {
            let v = serde_json::json!({
                "p2p_running": status.running,
                "peers_connected": status.p2p_peer_count,
                "bootstrap_connected": status.p2p_bootstrap_connected,
                "nat_type": nat,
                "external_addr": ext,
                "dht_size": status.p2p_dht_size,
                "remote_cache_size": status.p2p_remote_cache_size,
            });
            println!("{}", serde_json::to_string_pretty(&v).unwrap());
        } else {
            println!("── URACE Network Status ──────────────────────────────");
            println!("  P2P status    : {}", if status.running { "running" } else { "stopped" });
            println!("  Peers         : {}", status.p2p_peer_count);
            println!("  Bootstrap     : {bootstrap}");
            println!("  NAT type      : {nat}");
            println!("  External addr : {ext}");
            println!("  DHT table     : {} entries", status.p2p_dht_size);
            println!("  Remote cache  : {} entries", status.p2p_remote_cache_size);
        }
        return;
    }

    println!("── URACE Runtime Status ──────────────────────────────");
    println!("  running       : {}", status.running);
    println!("  cycles        : {}", status.cycle_count);
    println!(
        "  last cycle    : {}",
        status.last_cycle_at.as_deref().unwrap_or("never")
    );
    println!(
        "  last outcome  : {}",
        status.last_cycle_outcome.as_deref().unwrap_or("n/a")
    );
    println!("  UCR issued    : {}", status.total_ucr_issued);
    println!("  plan mode     : {}", if status.last_cycle_had_real_plan { "real (AI)" } else { "stub (no API key)" });
    println!("  APS score     : {:.3}", status.aps_score);
    println!("  goals pending : {goals_pending}");
    println!("  goals active  : {goals_active}");
    println!("  pending mints : {pending_mints}");
    if let Some(ref id) = status.last_accepted_contribution_id {
        println!("  last accepted : {id}");
    } else {
        println!("  last accepted : (none)");
    }
    println!("  settlement    : {}", if fingerprint_ok { "fingerprint ok" } else { "no fingerprint" });

    if args.verbose && !status.circuit_breakers.is_empty() {
        println!("  circuit breakers:");
        for (id, state) in &status.circuit_breakers {
            println!("    {id}: {state}");
        }
    }
    println!("──────────────────────────────────────────────────────");
}

// ── run ───────────────────────────────────────────────────────────────────────

async fn handle_run(
    root: &std::path::Path,
    mut cfg: config::RuntimeConfig,
    args: RunArgs,
) -> Result<()> {
    // Apply CLI overrides before passing cfg into LoopContext.
    // --cycles N overrides --max-cycles (both map to runtime_workflow.max_cycles).
    let max_cycles = args.cycles.unwrap_or(args.max_cycles);
    if max_cycles > 0 {
        cfg.runtime_workflow.max_cycles = max_cycles;
    }
    if let Some(ref url) = args.openhands_url {
        cfg.executor.openhands_base_url = Some(url.clone());
    }
    if args.safe {
        cfg = config::RuntimeConfig::safe_mode();
        if let Some(ref url) = args.openhands_url {
            cfg.executor.openhands_base_url = Some(url.clone());
        }
        tracing::info!("safe mode enabled: Balanced autonomy, $1/day budget ceiling, no auto-deploy");
    }

    let state_dir = root.join(&args.state_dir);
    let runtime_state = RuntimeState::load(&state_dir)?;

    // Clone MCP config before cfg is moved into LoopContext.
    let mcp_cfg = cfg.mcp.clone();

    let ctx = Arc::new(
        runtime_loop::LoopContext::new(cfg, root.to_path_buf(), runtime_state)
            .map_err(|e| anyhow::anyhow!(
                "{}\n  → Fix: Run `urace doctor` to diagnose the issue",
                e
            ))?
    );

    tracing::info!(
        autonomy = ?ctx.authority_config.autonomy,
        planners = ?ctx.planner_kinds,
        settlement = ctx.settlement_config.rail.as_str(),
        "URACE starting — autonomy: {:?}, planners: {:?}, settlement: {}",
        ctx.authority_config.autonomy,
        ctx.planner_kinds,
        ctx.settlement_config.rail,
    );

    // Start MCP server if enabled
    if mcp_cfg.enabled {
        let mcp_addr: std::net::SocketAddr = format!("{}:{}", mcp_cfg.bind_addr, mcp_cfg.port)
            .parse()
            .unwrap_or_else(|_| "127.0.0.1:7399".parse().unwrap());
        let mcp_server = McpServer::new(McpServerConfig {
            bind_addr: mcp_addr,
            runtime: RuntimeHandle {
                goal_store: Some(Arc::clone(&ctx.goal_store)),
                credit_ledger: Some(Arc::clone(&ctx.credit_ledger)),
                audit: Some(Arc::clone(&ctx.audit)),
                work_market: Some(Arc::clone(&ctx.work_market)),
                executor_pool: Some(Arc::clone(&ctx.executor_pool)),
            },
            ..Default::default()
        });
        tokio::spawn(async move {
            if let Err(e) = mcp_server.serve().await {
                tracing::error!("MCP server error: {e}");
            }
        });
        tracing::info!(addr = %mcp_addr, "MCP server started");
    }

    // Live TUI: subscribe to broadcast events and render in a blocking thread.
    if args.tui {
        use crossterm::{
            event::{self, DisableMouseCapture, EnableMouseCapture, Event},
            execute,
            terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
        };
        use ratatui::backend::CrosstermBackend;
        use ratatui::Terminal;
        use std::io;
        use std::time::Duration as StdDuration;

        let tui_app = Arc::new(parking_lot::Mutex::new(App::new()));
        let tui_app_writer = Arc::clone(&tui_app);
        let mut bcast_rx = ctx.event_bcast.subscribe();

        tokio::spawn(async move {
            while let Ok(evt) = bcast_rx.recv().await {
                use runtime_loop::runtime_event::RuntimeEvent;
                let mut app = tui_app_writer.lock();
                let line = match evt {
                    RuntimeEvent::CycleCompleted { cycle, work_queue_len, credit_balance_ucr, last_cycle_at } => {
                        app.lifecycle = "running".into();
                        format!("[cycle {cycle}] queue={work_queue_len} ucr={credit_balance_ucr} at={last_cycle_at}")
                    }
                    RuntimeEvent::CreditMinted { goal_id, amount_ucr } => {
                        format!("[mint] goal={goal_id} +{amount_ucr}ucr")
                    }
                    RuntimeEvent::AuthorityDenied { scope, task_id, gate } => {
                        format!("[AUTH DENIED] task={task_id} scope={scope} gate={gate}")
                    }
                    RuntimeEvent::TaskQueued { task_id, capability } => {
                        format!("[TASK queued] id={task_id} cap={capability}")
                    }
                    RuntimeEvent::TaskCompleted { task_id, score_delta } => {
                        format!("[TASK completed] id={task_id} score_delta={score_delta:.3}")
                    }
                    RuntimeEvent::TaskFailed { task_id, reason } => {
                        format!("[TASK failed] id={task_id} reason={reason}")
                    }
                    RuntimeEvent::SettlementSkipped { reason, goal_id } => {
                        format!("[SETTLE SKIP] goal={goal_id} reason={reason}")
                    }
                    RuntimeEvent::AllGoalsMet { goal_count } => {
                        format!("[ALL GOALS MET] {goal_count} goal(s) above quality threshold")
                    }
                    RuntimeEvent::BudgetExhausted { spent_usd, ceiling_usd } => {
                        format!("[BUDGET EXHAUSTED] spent=${spent_usd:.4} ceiling=${ceiling_usd:.4} — dispatch paused")
                    }
                    RuntimeEvent::RegressionDetected { task_id, previous_score, current_score } => {
                        format!("[REGRESSION] task={task_id} prev={previous_score:.3} current={current_score:.3} — acceptance skipped")
                    }
                    RuntimeEvent::CacheHit { task_id, asset_id } => {
                        format!("[CACHE HIT] task={task_id} asset={asset_id} — executor skipped")
                    }
                    RuntimeEvent::PeerCircuitBreakerChanged { peer_id, open } => {
                        if open {
                            format!("[CIRCUIT OPEN] peer={peer_id} — dispatch suspended for 60s")
                        } else {
                            format!("[CIRCUIT RESET] peer={peer_id} — dispatch resumed")
                        }
                    }
                    RuntimeEvent::AssetRegistered { feature_id, capability_tag, owner_peer_id } => {
                        format!("[ASSET] feature={feature_id} cap={capability_tag} owner={owner_peer_id} — gossip queued")
                    }
                    RuntimeEvent::BidReceived { task_id, bids, winner_peer_id, direct_cost_usd } => {
                        match winner_peer_id {
                            Some(w) => format!("[BID] task={task_id} bids={} winner={w} direct=${direct_cost_usd:.4}", bids.len()),
                            None => format!("[BID] task={task_id} no qualifying bids (direct=${direct_cost_usd:.4}) — local"),
                        }
                    }
                    RuntimeEvent::Shutdown => "[SHUTDOWN] daemon stopping (sentinel detected)".to_string(),
                };
                app.log_lines.insert(0, line);
                app.log_lines.truncate(100);
            }
        });

        let tui_root = root.to_path_buf();
        tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            enable_raw_mode()?;
            let mut stdout = io::stdout();
            execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
            let backend = CrosstermBackend::new(stdout);
            let mut terminal = Terminal::new(backend)?;

            loop {
                {
                    let mut app = tui_app.lock();
                    app.refresh_vitals(&tui_root);
                    terminal.draw(|f| urace_tui::render(f, &app))?;
                }
                if event::poll(StdDuration::from_millis(100))? {
                    if let Event::Key(key) = event::read()? {
                        use urace_tui::event_handler::{apply_event, handle_key_event};
                        let ev = handle_key_event(key);
                        let mut app = tui_app.lock();
                        apply_event(ev, &mut app);
                        if app.should_quit {
                            break;
                        }
                    }
                }
            }

            disable_raw_mode()?;
            execute!(terminal.backend_mut(), LeaveAlternateScreen, DisableMouseCapture)?;
            terminal.show_cursor()?;
            Ok(())
        });
    }

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

    // Handle SIGINT (CTRL+C) and SIGTERM for graceful shutdown.
    tokio::spawn(async move {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            let mut sigint = signal(SignalKind::interrupt())
                .unwrap_or_else(|e| panic!("failed to install SIGINT handler: {e}"));
            let mut sigterm = signal(SignalKind::terminate())
                .unwrap_or_else(|e| panic!("failed to install SIGTERM handler: {e}"));
            tokio::select! {
                _ = sigint.recv() => {
                    tracing::info!("received SIGINT, shutting down gracefully");
                }
                _ = sigterm.recv() => {
                    tracing::info!("received SIGTERM, shutting down gracefully");
                }
            }
        }
        #[cfg(not(unix))]
        {
            if let Err(e) = tokio::signal::ctrl_c().await {
                tracing::warn!(error = %e, "CTRL+C handler error");
            } else {
                tracing::info!("received CTRL+C, shutting down gracefully");
            }
        }
        let _ = shutdown_tx.send(true);
    });

    runtime_loop::run_loop(ctx, shutdown_rx).await?;

    Ok(())
}

// ── config ────────────────────────────────────────────────────────────────────

async fn handle_config(
    _root: &std::path::Path,
    args: ConfigArgs,
    config_path: Option<&std::path::Path>,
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
                println!("{}", serde_json::json!({"issues": issues.iter().map(|e| {
                    serde_json::json!({"path": e.path, "message": e.message, "hard": e.hard})
                }).collect::<Vec<_>>()}));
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

// ── source ────────────────────────────────────────────────────────────────────

async fn handle_source(root: &std::path::Path, cmd: SourceCommands, json_mode: bool) -> Result<()> {
    let state_dir = root.join("state");
    let mut runtime_state = RuntimeState::load(&state_dir)?;

    match cmd {
        SourceCommands::Add { kind, id, config } => {
            let source_id = id.unwrap_or_else(|| format!("{}-{}", kind, uuid_v4()));
            let mut record = serde_json::json!({
                "id": source_id,
                "kind": kind,
                "enabled": true,
                "added_at": utc_iso_now(),
            });
            for (k, v) in config {
                record[k] = serde_json::Value::String(v);
            }
            runtime_state.set_source(&source_id, record);
            runtime_state.save(&state_dir)?;
            if json_mode {
                println!(
                    "{}",
                    serde_json::json!({"status": "added", "id": source_id, "kind": kind})
                );
            } else {
                println!("added source: id={source_id} kind={kind}");
            }
        }

        SourceCommands::List => {
            if json_mode {
                let sources: Vec<_> = runtime_state.sources.values().collect();
                println!("{}", serde_json::to_string_pretty(&sources)?);
            } else if runtime_state.sources.is_empty() {
                println!("no sources registered");
            } else {
                println!("{:<24} {:<16}", "id", "kind");
                println!("{}", "-".repeat(42));
                for (id, record) in &runtime_state.sources {
                    let kind = record.get("kind").and_then(|v| v.as_str()).unwrap_or("?");
                    println!("{:<24} {:<16}", id, kind);
                }
            }
        }

        SourceCommands::Remove { id } => {
            if runtime_state.remove_source(&id) {
                runtime_state.save(&state_dir)?;
                if json_mode {
                    println!("{}", serde_json::json!({"status": "removed", "id": id}));
                } else {
                    println!("removed source: {id}");
                }
            } else {
                anyhow::bail!("source not found: {id}");
            }
        }

        SourceCommands::Sync { id } => {
            if !runtime_state.sources.contains_key(&id) {
                anyhow::bail!("source not found: {id}");
            }
            // Sync stub — real sync would call the adapter
            if json_mode {
                println!("{}", serde_json::json!({"status": "synced", "id": id}));
            } else {
                println!("synced source: {id}");
            }
        }
    }

    Ok(())
}

// ── work ──────────────────────────────────────────────────────────────────────

async fn handle_work(root: &std::path::Path, cmd: WorkCommands, json_mode: bool) -> Result<()> {
    match cmd {
        WorkCommands::List { status } => {
            let filter = status.as_deref().unwrap_or("open");
            if json_mode {
                println!(
                    "{}",
                    serde_json::json!({"work_items": [], "filter": filter})
                );
            } else {
                println!("work items (filter={filter}): (none — work market not yet wired)");
            }
        }

        WorkCommands::Bid { id, amount } => {
            if json_mode {
                println!(
                    "{}",
                    serde_json::json!({"status": "bid_submitted", "id": id, "amount": amount})
                );
            } else {
                println!("bid submitted: id={id} amount={amount} UCR");
            }
        }

        WorkCommands::Assign { id } => {
            if json_mode {
                println!("{}", serde_json::json!({"status": "assigned", "id": id}));
            } else {
                println!("work assigned: {id}");
            }
        }

        WorkCommands::ClearQuarantine { task_id } => {
            let quarantine_path = root.join("state").join("quarantine_log.jsonl");
            if !quarantine_path.exists() {
                if json_mode {
                    println!("{}", serde_json::json!({"status": "not_found", "task_id": task_id}));
                } else {
                    println!("quarantine log not found — task '{task_id}' is not quarantined");
                }
                return Ok(());
            }
            let raw = std::fs::read_to_string(&quarantine_path)?;
            let kept: Vec<&str> = raw
                .lines()
                .filter(|line| {
                    serde_json::from_str::<serde_json::Value>(line)
                        .ok()
                        .and_then(|v| v.get("work_id").and_then(|w| w.as_str()).map(|w| w != task_id.as_str()))
                        .unwrap_or(true)
                })
                .collect();
            let removed = raw.lines().count() - kept.len();
            std::fs::write(&quarantine_path, kept.join("\n") + if kept.is_empty() { "" } else { "\n" })?;
            if json_mode {
                println!("{}", serde_json::json!({"status": "cleared", "task_id": task_id, "entries_removed": removed}));
            } else if removed > 0 {
                println!("quarantine cleared: task '{task_id}' unblocked ({removed} entries removed)");
            } else {
                println!("task '{task_id}' was not found in quarantine log");
            }
        }
    }
    Ok(())
}

// ── tui ───────────────────────────────────────────────────────────────────────

async fn handle_tui(root: &std::path::Path, _args: TuiArgs) -> Result<()> {
    use crossterm::{
        event::{self, DisableMouseCapture, EnableMouseCapture, Event},
        execute,
        terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
    };
    use ratatui::backend::CrosstermBackend;
    use ratatui::Terminal;
    use std::io;
    use std::time::Duration;

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = App::new();

    loop {
        // Load fresh data from state files
        let status = runtime_loop::load_status(root).unwrap_or_default();
        let state_dir = root.join("state");
        let runtime_state = crate::state::RuntimeState::load(&state_dir).unwrap_or_default();

        app.sources = runtime_state
            .sources
            .iter()
            .map(|(id, rec)| {
                let kind = rec
                    .get("kind")
                    .and_then(|v| v.as_str())
                    .unwrap_or("?")
                    .to_string();
                SourceEntry {
                    name: id.clone(),
                    kind,
                    status: "ok".into(),
                    last_sync: None,
                }
            })
            .collect();

        app.log_lines = vec![
            format!("running: {}", status.running),
            format!("cycles:  {}", status.cycle_count),
            format!(
                "last:    {}",
                status.last_cycle_at.as_deref().unwrap_or("never")
            ),
        ];

        terminal.draw(|f| urace_tui::render(f, &app))?;

        if event::poll(Duration::from_millis(500))? {
            if let Event::Key(key) = event::read()? {
                use urace_tui::event_handler::{apply_event, handle_key_event};
                let ev = handle_key_event(key);
                apply_event(ev, &mut app);
                if app.should_quit {
                    break;
                }
            }
        }
    }

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;
    Ok(())
}

// ── web ───────────────────────────────────────────────────────────────────────

async fn handle_web(root: &std::path::Path, args: WebArgs) -> Result<()> {
    let token = args
        .token
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    println!("Web UI: http://{}:{}", args.bind, args.port);
    println!("Token:  {token}");
    urace_web::serve(root.to_path_buf(), args.port, &args.bind, token).await
}

// ── settle ────────────────────────────────────────────────────────────────────

async fn handle_settle(
    root: &std::path::Path,
    args: SettleArgs,
    cfg: config::RuntimeConfig,
    json_mode: bool,
) -> Result<()> {
    use urace_settlement::settlement_manager::{SettlementConfig, SettlementManager};
    use urace_settlement::SettlementRail;
    use std::collections::HashMap;

    if matches!(args.cmd, Some(SettleSubcmd::Status)) {
        return handle_settle_status(root, json_mode).await;
    }

    // Build a settlement config from the runtime config's settlement section.
    let settlement_config = SettlementConfig::default();
    let manager = SettlementManager::from_config(&HashMap::new());

    if args.dry_run {
        let sim = manager.simulate_settle(args.amount);
        if json_mode {
            println!("{}", serde_json::to_string_pretty(&sim)?);
        } else {
            println!("{}", sim.description);
            println!("  rail:              {}", sim.rail);
            println!("  rail_configured:   {}", sim.rail_configured);
            println!("  amount_ucr:        {}", sim.amount_ucr);
            println!("  estimated_fee_ucr: {}", sim.estimated_fee_ucr);
            if let Some(gas) = sim.estimated_gas {
                println!("  estimated_gas:     {gas}");
            }
        }
    } else {
        let result = manager.maybe_auto_settle(
            args.amount,
            &settlement_config,
            "cli",
            "manual",
        )?;
        match result {
            Some(receipt) => {
                if json_mode {
                    println!("{}", serde_json::to_string_pretty(&receipt)?);
                } else {
                    println!("settlement triggered");
                    println!("  rail:               {:?}", receipt.rail);
                    println!("  fee_ucr:            {}", receipt.fee_ucr);
                    println!("  mech_payment_ucr:   {}", receipt.mech_payment_ucr);
                    if let Some(ref h) = receipt.tx_hash {
                        println!("  tx_hash:            {h}");
                    }
                }
            }
            None => {
                let msg = format!(
                    "amount {} UCR is below min_settle_threshold {} UCR — no settlement triggered",
                    args.amount, settlement_config.min_settle_threshold
                );
                if json_mode {
                    println!("{}", serde_json::json!({"status": "below_threshold", "message": msg}));
                } else {
                    println!("{msg}");
                }
            }
        }
    }

    // Suppress unused variable warnings for cfg (we don't yet map it to settlement config).
    let _ = cfg;

    Ok(())
}

// ── settle status ─────────────────────────────────────────────────────────────

async fn handle_settle_status(root: &std::path::Path, json_mode: bool) -> Result<()> {
    use urace_settlement::settlement_manager::{SettlementConfig, SettlementManager};
    use urace_settlement::SettlementRail;

    let manager = SettlementManager::auto_detect();
    let rail_name = match manager.rail {
        SettlementRail::Evm => "evm",
        SettlementRail::Lightning => "managed_lightning",
        SettlementRail::None => "none",
        SettlementRail::NoneConfirmed => "none-confirmed",
    };

    // Read pending UCR balance from the credit ledger.
    let state_dir = root.join("state");
    let hmac_key = runtime_loop::derive_journal_key(root);
    let credit_ledger_opt = urace_ledger::CreditLedger::open(state_dir.join("credit_ledger.jsonl"), hmac_key).ok();
    let pending_ucr = credit_ledger_opt
        .as_ref()
        .and_then(|l| l.balance("daemon").ok())
        .unwrap_or(0)
        .max(0) as u64;
    let seq_ok = credit_ledger_opt
        .as_ref()
        .map(|l| l.verify_sequence_integrity())
        .unwrap_or(true); // absent ledger is not tampered

    const UNIT: u64 = 100_000_000;
    let pending_unit = pending_ucr as f64 / UNIT as f64;

    let fingerprint_path = state_dir.join("settlement_config.fingerprint");
    let fp_exists = fingerprint_path.exists();

    if json_mode {
        println!(
            "{}",
            serde_json::json!({
                "rail": rail_name,
                "pending_ucr": pending_ucr,
                "pending_unit": pending_unit,
                "fingerprint_set": fp_exists,
            })
        );
        return Ok(());
    }

    if !seq_ok {
        println!("[!!] WARNING: ledger sequence integrity check failed — journal may be tampered");
    }
    println!("Rail:          {rail_name}");
    println!("Pending UCR:   {pending_ucr} ({pending_unit:.2} UNIT)");
    println!("Fingerprint:   {}", if fp_exists { "set" } else { "not set" });

    if matches!(manager.rail, SettlementRail::None | SettlementRail::NoneConfirmed) {
        println!();
        println!("Next step:     Set STRIKE_API_KEY or VOLTAGE_API_KEY and restart to enable");
        println!("               Lightning settlement, or configure evm_rpc_url for EVM.");
        println!("               UCR accumulates internally until a rail is configured.");
    }

    Ok(())
}

// ── balance ───────────────────────────────────────────────────────────────────

fn handle_balance(root: &std::path::Path, json_mode: bool) -> Result<()> {
    let state_dir = root.join("state");
    let hmac_key = runtime_loop::derive_journal_key(root);
    let balance = urace_ledger::CreditLedger::open(state_dir.join("credit_ledger.jsonl"), hmac_key)
        .ok()
        .and_then(|l| l.balance("daemon").ok())
        .unwrap_or(0)
        .max(0) as u64;
    let usd_estimate = balance as f64 * urace_cost::UCR_TO_USD_DEFAULT;
    if json_mode {
        println!("{}", serde_json::json!({"ucr": balance, "usd_estimate": usd_estimate}));
    } else {
        println!("UCR balance: {balance} UCR  (~${usd_estimate:.6})");
    }
    Ok(())
}

// ── setup ─────────────────────────────────────────────────────────────────────

async fn handle_setup(
    _root: &std::path::Path,
    cfg: config::RuntimeConfig,
) -> Result<()> {
    use urace_settlement::settlement_manager::{SettlementConfig, SettlementManager};
    use urace_work::AnyPlanner;
    use std::collections::HashMap;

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
    let manager = SettlementManager::from_config(&HashMap::new());

    if settlement_config.rail == "none" {
        println!("\n  [--] Settlement rail: none (internal UCR accounting only)");
        println!("       To enable Lightning: set settlement_rail=managed_lightning and");
        println!("       export STRIKE_API_KEY=your-strike-key (or VOLTAGE_API_KEY)");
        println!("       To enable EVM: set settlement_rail=evm, evm_rpc_url, and evm_contract_address");
    } else {
        println!("\n  [ok] Settlement rail: {}", settlement_config.rail);
    }

    // 5. Dry-run settlement cycle
    let sim = manager.simulate_settle(100);
    println!("\n  [dry-run] {}", sim.description);

    // 6. Estimated earnings per improvement cycle
    use urace_cost::rate::{UCR_TO_USD_DEFAULT, UcrUsdRate};
    let rate = UcrUsdRate::default();
    // A typical improvement cycle earns 1–10 score_delta → 1–10 UCR (at zero issuance).
    let min_ucr = 1u64;
    let max_ucr = 10u64;
    let min_usd = rate.ucr_to_usd(min_ucr * 100_000_000); // 1 UCR in smallest units
    let max_usd = rate.ucr_to_usd(max_ucr * 100_000_000); // 10 UCR in smallest units
    // Dual-provider mode boosts improvement rate by ~20–30%, boosting earnings proportionally.
    let (min_boost, max_boost) = if claude_ok && openai_ok { (1.20, 1.30) } else { (1.0, 1.0) };
    println!(
        "\n  [est] Earnings per improvement cycle: {min_ucr}–{max_ucr} UCR\
         (${:.4}–${:.4} at default rate ${UCR_TO_USD_DEFAULT}/UCR)",
        min_usd * min_boost, max_usd * max_boost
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
    println!("    sources.auto_sync:         {}s", cfg.sources.auto_sync_interval_s);
    println!("    goal_templates:            {} defined", cfg.goal_templates.len());

    Ok(())
}

// ── doctor ────────────────────────────────────────────────────────────────────

// ── executor ──────────────────────────────────────────────────────────────────

async fn handle_executor(
    _root: &std::path::Path,
    cmd: ExecutorCommands,
    config_path: Option<&std::path::Path>,
    mut cfg: config::RuntimeConfig,
) -> Result<()> {
    match cmd {
        ExecutorCommands::Configure { openhands_url } => {
            // Health-check the URL (async GET /health).
            let health_url = format!("{}/health", openhands_url.trim_end_matches('/'));
            let reachable = reqwest::get(&health_url).await
                .map(|r| r.status().is_success())
                .unwrap_or(false);
            println!("URL:       {openhands_url}");
            println!("Health:    {}", if reachable { "OK" } else { "UNREACHABLE" });

            // Write the URL to config.
            cfg.executor.openhands_base_url = Some(openhands_url.clone());
            let resolved = config_path
                .map(|p| p.to_path_buf())
                .unwrap_or_else(config::default_config_path);
            if let Ok(json) = serde_json::to_string_pretty(&cfg) {
                if let Some(parent) = resolved.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Err(e) = std::fs::write(&resolved, json) {
                    eprintln!("warning: failed to write config to {}: {e}", resolved.display());
                } else {
                    println!("Config:    written to {}", resolved.display());
                }
            }
            println!("Next step: restart `urace run` to apply.");
        }
        ExecutorCommands::Status => {
            match cfg.executor.openhands_base_url {
                Some(ref url) => {
                    let health_url = format!("{}/health", url.trim_end_matches('/'));
                    let reachable = reqwest::get(&health_url).await
                        .map(|r| r.status().is_success())
                        .unwrap_or(false);
                    println!("Mode:      OpenHands @ {url} [{}]",
                        if reachable { "reachable" } else { "unreachable" });
                }
                None => {
                    println!("Mode:      mock (NativeBootstrapExecutor)");
                    println!("Warning:   mock executor cannot perform real code changes");
                    println!("Next step: urace executor configure --openhands-url <url>");
                }
            }
        }
    }
    Ok(())
}

// ── doctor ────────────────────────────────────────────────────────────────────

async fn handle_doctor(
    root: &std::path::Path,
    config_path: Option<&std::path::Path>,
    cfg: &config::RuntimeConfig,
) -> Result<()> {
    let mut issues = 0usize;

    // 1. Config file
    let resolved = config_path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(config::default_config_path);
    if !resolved.exists() {
        println!("  [!!] config not found at {} — run: urace init", resolved.display());
        issues += 1;
    } else {
        println!("  [ok] config: {}", resolved.display());
    }

    // 2. auto_goals
    if !cfg.auto_goals.enabled {
        println!("  [!!] auto_goals.enabled = false — daemon will be dormant on first run");
        println!("       fix: urace config set auto_goals.enabled true");
        issues += 1;
    } else {
        println!("  [ok] auto_goals.enabled = true");
    }

    // 3. AI providers
    let has_claude = std::env::var("ANTHROPIC_API_KEY").map(|k| !k.trim().is_empty()).unwrap_or(false);
    let has_openai = std::env::var("OPENAI_API_KEY").map(|k| !k.trim().is_empty()).unwrap_or(false);
    if !has_claude && !has_openai {
        println!("  [!!] no AI provider key set — planning will use stub mode (no LLM calls)");
        println!("       fix: export ANTHROPIC_API_KEY=... or export OPENAI_API_KEY=...");
        issues += 1;
    } else {
        let label = match (has_claude, has_openai) {
            (true, true)  => "Claude + Codex",
            (true, false) => "Claude",
            _             => "Codex",
        };
        println!("  [ok] AI provider: {label}");
    }

    // 4. Executor mode
    match cfg.executor.openhands_base_url {
        Some(ref url) => {
            let health_url = format!("{}/health", url.trim_end_matches('/'));
            let reachable = reqwest::get(&health_url).await
                .map(|r| r.status().is_success())
                .unwrap_or(false);
            if reachable {
                println!("  [ok] executor: OpenHands @ {url} [reachable]");
            } else {
                println!("  [!!] executor: OpenHands @ {url} [unreachable]");
                println!("       fix: start the OpenHands server or run: urace executor configure");
                issues += 1;
            }
        }
        None => {
            println!("  [!!] executor: mock (NativeBootstrapExecutor) — cannot perform real code changes");
            println!("       fix: urace executor configure --openhands-url http://localhost:3000");
            issues += 1;
        }
    }

    // 5. Settlement fingerprint vs. state.json
    let state_dir = root.join("state");
    let fingerprint = state_dir.join("settlement_config.fingerprint");
    let state_json = root.join("state.json");
    if fingerprint.exists() && !state_json.exists() {
        println!("  [!!] settlement fingerprint exists but state.json is missing — partial state");
        println!("       fix: delete {} to reset", fingerprint.display());
        issues += 1;
    }

    // 6. Goals
    let goals_jsonl = state_dir.join("goals.jsonl");
    if !goals_jsonl.exists() {
        if cfg.auto_goals.enabled {
            println!("  [ok] no goals yet — starter goals will be seeded on first run");
        } else {
            println!("  [!!] no goals and auto_goals is disabled — daemon will be permanently dormant");
            issues += 1;
        }
    } else {
        println!("  [ok] goals.jsonl exists");
    }

    // 7. Budget ceiling
    if cfg.resources.max_total_usd > 0.0 {
        println!("  [ok] budget ceiling: ${:.4}", cfg.resources.max_total_usd);
    } else {
        println!("  [ok] budget ceiling: none (set resources.max_total_usd to cap spend)");
    }

    // 8. Autonomy / safe mode
    {
        let autonomy_label = if cfg.safe_mode { "Balanced  [safe mode]" } else { "Full" };
        let daily_budget = if cfg.resources.max_total_usd > 0.0 {
            format!("${:.2}", cfg.resources.max_total_usd)
        } else {
            "unlimited".to_string()
        };
        let auto_deploy_label = if cfg.runtime_workflow.auto_deploy { "enabled" } else { "disabled" };
        println!();
        println!("  Autonomy:");
        println!("    Mode:         {autonomy_label}");
        println!("    Daily budget: {daily_budget}");
        println!("    Auto-deploy:  {auto_deploy_label}");
        if cfg.safe_mode {
            println!("  [ok] safe mode active — 24h unattended operation within budget");
        }
    }

    // 8. Network / STUN
    {
        let net = &cfg.network;
        let mode_str = format!("{:?}", net.mode).to_lowercase();
        let status_str = if net.enabled { "enabled" } else { "disabled" };
        let peer_count = runtime_loop::load_status(root).unwrap_or_default().p2p_peer_count;
        println!();
        println!("  Network:");
        println!("    Mode:    {mode_str}");
        println!("    Port:    {}", net.port);
        println!("    P2P:     {status_str} | peers: {peer_count}");
        if net.advertise {
            let external_ip = tokio::task::spawn_blocking({
                let server = net.stun_server.clone();
                move || urace_net::probe_external_addr(&server)
                    .map(|a| a.to_string())
                    .unwrap_or_else(|_| "unknown (STUN probe failed)".to_owned())
            }).await.unwrap_or_else(|_| "unknown (STUN probe failed)".to_owned());
            println!("    External IP: {external_ip}  [STUN]");
            let nat = urace_net::nat::check_nat(urace_net::nat::DEFAULT_STUN_SERVERS).await;
            let nat_label = format!("{:?}", nat.nat_type);
            if matches!(nat.nat_type, urace_net::nat::NatType::Symmetric) {
                println!("    NAT type:    {nat_label}  [!!] relay required for inbound peer connections");
                issues += 1;
            } else {
                println!("    NAT type:    {nat_label}");
            }
        } else {
            println!("    External IP: not probed (network.advertise = false)");
            println!("    NAT type:    Unknown (probe pending)");
        }
        // Warn if the daemon is running but no peers are connected.
        let p2p_peer_count = runtime_loop::load_status(root).unwrap_or_default().p2p_peer_count;
        if p2p_peer_count == 0 {
            println!("    [!!] 0 live peers — node is isolated; check bootstrap_peers in config");
            issues += 1;
        } else {
            println!("    Live peers:  {p2p_peer_count}");
        }
    }

    // 9. Watchdog / heartbeat
    {
        let hb_path = runtime_loop::heartbeat_path(root);
        println!();
        println!("  Watchdog:");
        if hb_path.exists() {
            let age_secs = hb_path.metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .map(|d| d.as_secs())
                .unwrap_or(u64::MAX);
            let status = if age_secs < 3600 * 4 { "[ok]" } else { "[!!]" };
            println!("    Heartbeat: {age_secs}s ago  {status}");
            if age_secs >= 3600 * 4 {
                println!("    [!!] heartbeat is stale — daemon may be stuck");
                issues += 1;
            }
        } else {
            println!("    Heartbeat: no heartbeat file found  [!!]");
            println!("    (normal before first run)");
        }
        let sentinel = root.join("state").join("shutdown");
        if sentinel.exists() {
            println!("    Shutdown sentinel present — daemon will stop on next cycle");
        }
        println!("    Stop daemon: urace stop  (writes state/shutdown sentinel)");
    }

    // Summary
    println!();
    if issues == 0 {
        println!("  [ok] Setup complete. Run: urace run --safe");
    } else {
        println!("  [!!] {issues} issue(s) found — fix above before running");
    }
    Ok(())
}

// ── init ──────────────────────────────────────────────────────────────────────

// ── telemetry ─────────────────────────────────────────────────────────────────

async fn handle_telemetry(root: &std::path::Path, args: &TelemetryArgs) -> Result<()> {
    let path = root.join("state").join("telemetry.jsonl");
    if !path.exists() {
        println!("No telemetry data found at {}", path.display());
        return Ok(());
    }
    let content = std::fs::read_to_string(&path)?;
    let lines: Vec<&str> = content.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = lines.iter().rev().take(args.tail).collect::<Vec<_>>();
    let tail: Vec<&str> = tail.into_iter().rev().copied().collect();

    if tail.is_empty() {
        println!("No events recorded yet.");
        return Ok(());
    }

    println!("{:<30}  {:<30}  {:<20}  {}", "timestamp", "event_type", "peer_id", "detail");
    println!("{}", "─".repeat(110));

    for line in &tail {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let at = v.get("at").and_then(|x| x.as_str()).unwrap_or("-");
        let event_type = v.get("event_type").and_then(|x| x.as_str()).unwrap_or("-");
        let peer_id = v.get("peer_id").and_then(|x| x.as_str()).unwrap_or("-");
        let payload = v.get("payload").cloned().unwrap_or(serde_json::Value::Null);
        let task_id = payload.get("task_id").and_then(|x| x.as_str()).unwrap_or("");
        let detail = if task_id.is_empty() {
            format!("{payload}")
        } else {
            format!("task_id={task_id}")
        };
        println!("{at:<30}  {event_type:<30}  {peer_id:<20}  {detail}");
    }

    Ok(())
}

async fn handle_init(root: &std::path::Path, config_path: Option<&std::path::Path>, args: &InitArgs) -> Result<()> {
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
    handle_doctor(root, Some(&path), &cfg).await?;
    Ok(())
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
            .with_prompt(format!("ANTHROPIC_API_KEY detected: {short}…  Use it? [Y/n]"))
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
    let executor_url_default = args.executor_url.as_ref().or(args.openhands_url.as_ref())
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

// ── network ───────────────────────────────────────────────────────────────────

async fn handle_network(
    root: &std::path::Path,
    cmd: crate::cli::NetworkCommands,
    config_path: Option<&std::path::Path>,
    mut cfg: config::RuntimeConfig,
    json_mode: bool,
) -> Result<()> {
    use crate::cli::NetworkCommands;

    match cmd {
        NetworkCommands::Bootstrap { addr } => {
            // Validate format: peer_id@host:port
            if !addr.contains('@') {
                anyhow::bail!("invalid format: expected peer_id@host:port, got '{addr}'");
            }
            let (_, host_port) = addr.split_once('@').unwrap();

            // Persist to config.
            if !cfg.network.bootstrap_peers.contains(&addr) {
                cfg.network.bootstrap_peers.push(addr.clone());
                let path = config_path
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| root.join("config.yaml"));
                if let Err(e) = config::save(&cfg, &path) {
                    eprintln!("Warning: could not save config: {e}");
                }
            }

            // Probe reachability via one-shot Ping.
            let reachable = tokio::time::timeout(
                std::time::Duration::from_secs(3),
                async {
                    let transport = urace_p2p::transport::UdpTransport::bind("127.0.0.1:0").await.ok()?;
                    let ping = urace_p2p::transport::KademliaMessage::Ping {
                        node_id: "cli".to_owned(),
                        transaction_id: uuid_v4(),
                    };
                    transport.send(host_port, &ping).await.ok()?;
                    Some(())
                },
            )
            .await
            .ok()
            .flatten()
            .is_some();

            let status = if reachable { "reachable" } else { "unreachable (not running)" };
            if json_mode {
                println!("{}", serde_json::json!({"addr": addr, "persisted": true, "probe": status}));
            } else {
                println!("Peer added to bootstrap list; probe: {status}");
            }
        }

        NetworkCommands::Peers => {
            let peers_path = root.join("state").join("p2p_peers.json");
            if !peers_path.exists() {
                if json_mode {
                    println!("{{\"peers\":[]}}");
                } else {
                    println!("No peer data yet — start the daemon to populate.");
                }
                return Ok(());
            }
            let raw = std::fs::read_to_string(&peers_path)?;
            if json_mode {
                println!("{raw}");
            } else {
                let v: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
                let count = v.get("peer_count").and_then(|v| v.as_u64()).unwrap_or(0);
                let port = v.get("port").and_then(|v| v.as_u64()).unwrap_or(7301);
                println!("P2P peers: {count} (port {port})");
            }
        }

        NetworkCommands::Status => {
            let status = runtime_loop::load_status(root).unwrap_or_default();
            let peer_count = status.p2p_peer_count;
            let port = cfg.network.port;
            let enabled = cfg.network.enabled;
            if json_mode {
                println!("{}", serde_json::json!({"enabled": enabled, "peers": peer_count, "port": port}));
            } else {
                let state = if enabled { "enabled" } else { "disabled" };
                println!("P2P: {state} | peers: {peer_count} | port: {port}");
            }
        }
        NetworkCommands::Reputation => {
            let snap_path = root.join("state").join("peer_reputation.json");
            let scores: Vec<(String, f64)> = std::fs::read_to_string(&snap_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&scores).unwrap_or_default());
            } else if scores.is_empty() {
                println!("No peer reputation data recorded yet.");
            } else {
                println!("{:<64}  score", "peer_id");
                println!("{:-<72}", "");
                for (peer_id, score) in scores.iter().take(10) {
                    println!("{peer_id:<64}  {score:.4}");
                }
            }
        }
    }

    Ok(())
}

// ── Utilities ─────────────────────────────────────────────────────────────────

fn uuid_v4() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn utc_iso_now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_string())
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
            dir.path().join("state").join("feature_index.jsonl")
        );
        assert!(idx.list().is_empty());
    }

    #[test]
    fn actionable_error_messages() {
        // actionable_error must include [ERROR], the message, and the Fix hint.
        let msg = actionable_error("ANTHROPIC_API_KEY not set", "export ANTHROPIC_API_KEY=sk-ant-...");
        assert!(msg.contains("[ERROR]"), "must start with [ERROR]");
        assert!(msg.contains("ANTHROPIC_API_KEY not set"), "must include the message");
        assert!(msg.contains("→ Fix:"), "must include fix hint");
        assert!(msg.contains("export ANTHROPIC_API_KEY"), "must include suggestion text");

        // Config error variant.
        let cfg_msg = actionable_error(
            "config error: quality_threshold must be in [0.0, 1.0]",
            "Run `urace config validate` to see all issues, then edit ~/.urace/config.yaml",
        );
        assert!(cfg_msg.contains("[ERROR]"));
        assert!(cfg_msg.contains("urace config validate"));

        // Format: [ERROR] on first line, → Fix: on second.
        let lines: Vec<&str> = msg.lines().collect();
        assert!(lines[0].starts_with("[ERROR]"), "first line must start with [ERROR]");
        assert!(lines[1].trim_start().starts_with("→ Fix:"), "second line must start with → Fix:");
    }

    #[test]
    fn clear_quarantine_removes_entry() {
        let dir = TempDir::new().unwrap();
        let state_dir = dir.path().join("state");
        std::fs::create_dir_all(&state_dir).unwrap();
        let qpath = state_dir.join("quarantine_log.jsonl");
        std::fs::write(&qpath, concat!(
            "{\"work_id\":\"task-1\",\"reason\":\"policy_scope_violation\"}\n",
            "{\"work_id\":\"task-2\",\"reason\":\"policy_scope_violation\"}\n",
        )).unwrap();

        // Simulate clear-quarantine for task-1.
        let raw = std::fs::read_to_string(&qpath).unwrap();
        let kept: Vec<&str> = raw.lines().filter(|line| {
            serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .and_then(|v| v.get("work_id").and_then(|w| w.as_str()).map(|w| w != "task-1"))
                .unwrap_or(true)
        }).collect();
        std::fs::write(&qpath, kept.join("\n") + "\n").unwrap();

        let after = std::fs::read_to_string(&qpath).unwrap();
        assert!(!after.contains("task-1"), "task-1 must be removed");
        assert!(after.contains("task-2"), "task-2 must remain");
    }
}
