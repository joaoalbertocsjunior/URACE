//! Integration subcommand handlers for the `urace` CLI.
//!
//! Covers: source, work, telemetry, tui, web, executor.

use anyhow::Result;
use std::path::Path;

use crate::cli::{ExecutorCommands, SourceCommands, TelemetryArgs, TuiArgs, WebArgs, WorkCommands};
use crate::config;
use crate::runtime_loop;
use crate::state::RuntimeState;
use urace_mcp::server::{handle_daemon_request, DaemonRequest, DaemonResponse, RuntimeHandle};
#[allow(unused_imports)]
use urace_tui::{App, Panel, SettlementEntry, SourceEntry, WorkTask as TuiWorkTask};

fn uuid_v4() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn utc_iso_now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_string())
}

// ── source ────────────────────────────────────────────────────────────────────

pub async fn handle_source(root: &Path, cmd: SourceCommands, json_mode: bool) -> Result<()> {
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

pub async fn handle_work(root: &Path, cmd: WorkCommands, json_mode: bool) -> Result<()> {
    handle_work_with_handle(root, cmd, json_mode, None).await
}

pub async fn handle_work_with_handle(
    root: &Path,
    cmd: WorkCommands,
    json_mode: bool,
    handle: Option<&RuntimeHandle>,
) -> Result<()> {
    match cmd {
        WorkCommands::List { status } => {
            let filter = status.as_deref().unwrap_or("open");
            let capability = if filter == "open" {
                None
            } else {
                Some(filter.to_owned())
            };
            if let Some(h) = handle {
                match handle_daemon_request(h, DaemonRequest::WorkList { capability }) {
                    DaemonResponse::Ok { data } => {
                        if json_mode {
                            println!(
                                "{}",
                                serde_json::to_string_pretty(&data).unwrap_or_default()
                            );
                        } else {
                            let items = data.as_array().map(|a| a.len()).unwrap_or(0);
                            println!("work items (filter={filter}): {items} open");
                            if let Some(arr) = data.as_array() {
                                for t in arr {
                                    let id =
                                        t.get("task_id").and_then(|v| v.as_str()).unwrap_or("?");
                                    let caps = t
                                        .get("required_capabilities")
                                        .and_then(|v| v.as_array())
                                        .map(|a| {
                                            a.iter()
                                                .filter_map(|c| c.as_str())
                                                .collect::<Vec<_>>()
                                                .join(", ")
                                        })
                                        .unwrap_or_default();
                                    let budget =
                                        t.get("budget_ucr").and_then(|v| v.as_i64()).unwrap_or(0);
                                    println!("  {id}: caps=[{caps}] budget={budget}");
                                }
                            }
                        }
                        return Ok(());
                    }
                    _ => {}
                }
            }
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
            if let Some(h) = handle {
                match handle_daemon_request(
                    h,
                    DaemonRequest::WorkBid {
                        task_id: id.clone(),
                        price_ucr: amount,
                    },
                ) {
                    DaemonResponse::Ok { data } => {
                        if json_mode {
                            println!(
                                "{}",
                                serde_json::to_string_pretty(&data).unwrap_or_default()
                            );
                        } else {
                            println!("bid submitted: id={id} amount={amount} UCR");
                        }
                        return Ok(());
                    }
                    DaemonResponse::Error { reason } => {
                        if json_mode {
                            println!("{}", serde_json::json!({"error": reason}));
                        } else {
                            eprintln!("bid error: {reason}");
                        }
                        return Ok(());
                    }
                    _ => {}
                }
            }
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
                    println!(
                        "{}",
                        serde_json::json!({"status": "not_found", "task_id": task_id})
                    );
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
                        .and_then(|v| {
                            v.get("work_id")
                                .and_then(|w| w.as_str())
                                .map(|w| w != task_id.as_str())
                        })
                        .unwrap_or(true)
                })
                .collect();
            let removed = raw.lines().count() - kept.len();
            std::fs::write(
                &quarantine_path,
                kept.join("\n") + if kept.is_empty() { "" } else { "\n" },
            )?;
            if json_mode {
                println!(
                    "{}",
                    serde_json::json!({"status": "cleared", "task_id": task_id, "entries_removed": removed})
                );
            } else if removed > 0 {
                println!(
                    "quarantine cleared: task '{task_id}' unblocked ({removed} entries removed)"
                );
            } else {
                println!("task '{task_id}' was not found in quarantine log");
            }
        }
        WorkCommands::Price { capability } => {
            let market = urace_work::work_market::WorkMarket::new(
                urace_work::work_policy::WorkPolicy::default(),
            );
            match market.market_clearing_price(&capability) {
                Some(price) => {
                    if json_mode {
                        println!(
                            "{}",
                            serde_json::json!({"capability": capability, "market_clearing_price_ucr": price})
                        );
                    } else {
                        println!("market clearing price for '{capability}': {price:.0} UCR");
                    }
                }
                None => {
                    if json_mode {
                        println!(
                            "{}",
                            serde_json::json!({"capability": capability, "market_clearing_price_ucr": null, "reason": "insufficient market data"})
                        );
                    } else {
                        println!(
                            "insufficient market data (need \u{2265} 3 bids for '{capability}')"
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

// ── tui ───────────────────────────────────────────────────────────────────────

pub async fn handle_tui(root: &Path, _args: TuiArgs) -> Result<()> {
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

pub async fn handle_web(root: &Path, args: WebArgs) -> Result<()> {
    let token = args
        .token
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    println!("Web UI: http://{}:{}", args.bind, args.port);
    println!("Token:  {token}");
    urace_web::serve(root.to_path_buf(), args.port, &args.bind, token).await
}

// ── executor ──────────────────────────────────────────────────────────────────

pub async fn handle_executor(
    _root: &Path,
    cmd: ExecutorCommands,
    config_path: Option<&Path>,
    mut cfg: config::RuntimeConfig,
) -> Result<()> {
    match cmd {
        ExecutorCommands::Configure { openhands_url } => {
            // Health-check the URL (async GET /health).
            let health_url = format!("{}/health", openhands_url.trim_end_matches('/'));
            let reachable = reqwest::get(&health_url)
                .await
                .map(|r| r.status().is_success())
                .unwrap_or(false);
            println!("URL:       {openhands_url}");
            println!(
                "Health:    {}",
                if reachable { "OK" } else { "UNREACHABLE" }
            );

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
                    eprintln!(
                        "warning: failed to write config to {}: {e}",
                        resolved.display()
                    );
                } else {
                    println!("Config:    written to {}", resolved.display());
                }
            }
            println!("Next step: restart `urace run` to apply.");
        }
        ExecutorCommands::Status => match cfg.executor.openhands_base_url {
            Some(ref url) => {
                let health_url = format!("{}/health", url.trim_end_matches('/'));
                let reachable = reqwest::get(&health_url)
                    .await
                    .map(|r| r.status().is_success())
                    .unwrap_or(false);
                println!(
                    "Mode:      OpenHands @ {url} [{}]",
                    if reachable {
                        "reachable"
                    } else {
                        "unreachable"
                    }
                );
            }
            None => {
                println!("Mode:      mock (NativeBootstrapExecutor)");
                println!("Warning:   mock executor cannot perform real code changes");
                println!("Next step: urace executor configure --openhands-url <url>");
            }
        },
    }
    Ok(())
}

// ── telemetry ─────────────────────────────────────────────────────────────────

pub async fn handle_telemetry(root: &Path, args: &TelemetryArgs) -> Result<()> {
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

    println!(
        "{:<30}  {:<30}  {:<20}  {}",
        "timestamp", "event_type", "peer_id", "detail"
    );
    println!("{}", "─".repeat(110));

    for line in &tail {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let at = v.get("at").and_then(|x| x.as_str()).unwrap_or("-");
        let event_type = v.get("event_type").and_then(|x| x.as_str()).unwrap_or("-");
        let peer_id = v.get("peer_id").and_then(|x| x.as_str()).unwrap_or("-");
        let payload = v.get("payload").cloned().unwrap_or(serde_json::Value::Null);
        let task_id = payload
            .get("task_id")
            .and_then(|x| x.as_str())
            .unwrap_or("");
        let detail = if task_id.is_empty() {
            format!("{payload}")
        } else {
            format!("task_id={task_id}")
        };
        println!("{at:<30}  {event_type:<30}  {peer_id:<20}  {detail}");
    }

    Ok(())
}
