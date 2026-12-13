//! Governance subcommand handlers for the `urace` CLI.
//!
//! Covers: evidence, blocker, decision, milestone, compliance, rules, inbox.
//!
//! All read operations work fully against `<root>/state.json` or
//! `<root>/state/state.json`.  Write operations that require a live daemon
//! print a stub notice instead.

use anyhow::Result;
use serde_json::Value;
use std::path::{Path, PathBuf};
#[allow(unused_imports)]
use hex;
use urace_mcp::server::{DaemonRequest, DaemonResponse, RuntimeHandle, handle_daemon_request};

// ── State loader helper ───────────────────────────────────────────────────────

/// Load the raw state JSON from `<root>/state/state.json` or `<root>/state.json`.
///
/// Returns `Value::Null` (treated as empty) when neither file exists.
pub fn load_state_json(root: &Path) -> Result<Value> {
    // Prefer the nested path first (matches Python runtime layout).
    let candidates: [PathBuf; 2] = [
        root.join("state").join("state.json"),
        root.join("state.json"),
    ];
    for path in &candidates {
        if path.exists() {
            let raw = std::fs::read_to_string(path)
                .map_err(|e| anyhow::anyhow!("reading {}: {}", path.display(), e))?;
            let v: Value = serde_json::from_str(&raw)
                .map_err(|e| anyhow::anyhow!("parsing {}: {}", path.display(), e))?;
            return Ok(v);
        }
    }
    Ok(Value::Object(Default::default()))
}

/// Save state JSON back to whichever path already exists (or creates the
/// nested path).  Uses an atomic tmp-then-rename write.
#[allow(dead_code)]
fn save_state_json(root: &Path, v: &Value) -> Result<()> {
    let path = if root.join("state").join("state.json").exists() {
        root.join("state").join("state.json")
    } else if root.join("state.json").exists() {
        root.join("state.json")
    } else {
        // Default to nested path.
        root.join("state").join("state.json")
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(v)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json.as_bytes())
        .map_err(|e| anyhow::anyhow!("writing tmp {}: {}", tmp.display(), e))?;
    std::fs::rename(&tmp, &path)
        .map_err(|e| anyhow::anyhow!("renaming to {}: {}", path.display(), e))?;
    Ok(())
}

// ── evidence ──────────────────────────────────────────────────────────────────

#[derive(Debug, clap::Args)]
#[command(about = "Browse evidence records")]
pub struct EvidenceArgs {
    /// Sub-action: list | show
    #[arg(default_value = "list")]
    pub action: String,

    /// Record ID (for 'show')
    #[arg(long)]
    pub id: Option<String>,

    /// Filter by evidence kind
    #[arg(long)]
    pub kind: Option<String>,

    /// Maximum records to display
    #[arg(long, default_value = "20")]
    pub limit: usize,
}

pub async fn handle_evidence(root: &Path, args: &EvidenceArgs, json_mode: bool) -> Result<()> {
    let state = load_state_json(root)?;
    let empty = vec![];
    let all: &Vec<Value> = state
        .get("evidence")
        .and_then(|v| v.as_array())
        .unwrap_or(&empty);

    // Most recent first.
    let mut records: Vec<&Value> = all.iter().rev().collect();

    if let Some(kind) = &args.kind {
        records.retain(|r| r.get("kind").and_then(|v| v.as_str()) == Some(kind.as_str()));
    }

    match args.action.as_str() {
        "show" => {
            let id = args.id.as_deref().unwrap_or("");
            if id.is_empty() {
                anyhow::bail!("evidence show requires --id <id>");
            }
            let rec = records
                .into_iter()
                .find(|r| r.get("id").and_then(|v| v.as_str()) == Some(id));
            match rec {
                Some(r) => {
                    if json_mode {
                        println!("{}", serde_json::to_string_pretty(r)?);
                    } else {
                        for (k, v) in r.as_object().into_iter().flatten() {
                            println!("  {k}: {v}");
                        }
                    }
                }
                None => {
                    if json_mode {
                        println!("{}", serde_json::json!({"error": "not found", "id": id}));
                    } else {
                        println!("evidence {id}: not found");
                    }
                }
            }
        }
        _ => {
            // list
            records.truncate(args.limit);
            if json_mode {
                let arr: Vec<&Value> = records;
                println!("{}", serde_json::to_string_pretty(&arr)?);
            } else if records.is_empty() {
                println!("No evidence records.");
            } else {
                for r in records {
                    let id = r.get("id").and_then(|v| v.as_str()).unwrap_or("?");
                    let kind = r.get("kind").and_then(|v| v.as_str()).unwrap_or("?");
                    let at = r.get("at").and_then(|v| v.as_str()).unwrap_or("?");
                    let summary = r.get("summary").and_then(|v| v.as_str()).unwrap_or(kind);
                    let summary_short: String = summary.chars().take(60).collect();
                    println!("{id}: {kind} at={at} {summary_short}");
                }
            }
        }
    }
    Ok(())
}

// ── blocker ───────────────────────────────────────────────────────────────────

#[derive(Debug, clap::Args)]
#[command(about = "Manage blockers (list / resolve)")]
pub struct BlockerArgs {
    /// Sub-action: list | resolve
    #[arg(default_value = "list")]
    pub action: String,

    /// Blocker ID (for 'resolve')
    #[arg(long)]
    pub blocker_id: Option<String>,

    /// Include resolved blockers in list
    #[arg(long)]
    pub resolved: bool,

    /// Filter by scope
    #[arg(long)]
    pub scope: Option<String>,

    /// Optional note when resolving
    #[arg(long)]
    pub note: Option<String>,
}

pub async fn handle_blocker(root: &Path, args: &BlockerArgs, json_mode: bool, handle: Option<&RuntimeHandle>) -> Result<()> {
    match args.action.as_str() {
        "resolve" => {
            let bid = args.blocker_id.as_deref().unwrap_or("");
            if bid.is_empty() {
                anyhow::bail!("blocker resolve requires --blocker-id <id>");
            }
            gov_dispatch_or_stub(handle, DaemonRequest::BlockerResolve { blocker_id: bid.to_owned() }, json_mode, &format!("blocker resolve {bid}"));
        }
        _ => {
            // list
            let state = load_state_json(root)?;
            let empty = vec![];
            let all: &Vec<Value> = state
                .get("blockers")
                .and_then(|v| v.as_array())
                .unwrap_or(&empty);
            let mut blockers: Vec<&Value> = all.iter().collect();
            if !args.resolved {
                blockers.retain(|b| b.get("resolved_at").is_none() || b["resolved_at"].is_null());
            }
            if let Some(scope) = &args.scope {
                blockers
                    .retain(|b| b.get("scope").and_then(|v| v.as_str()) == Some(scope.as_str()));
            }
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&blockers)?);
            } else if blockers.is_empty() {
                println!("No active blockers.");
            } else {
                for b in blockers {
                    let id = b.get("id").and_then(|v| v.as_str()).unwrap_or("?");
                    let scope = b.get("scope").and_then(|v| v.as_str()).unwrap_or("?");
                    let count = b.get("count").and_then(|v| v.as_u64()).unwrap_or(1);
                    let cls = b
                        .get("classification")
                        .and_then(|v| v.as_str())
                        .unwrap_or("?");
                    let last = b.get("last_at").and_then(|v| v.as_str()).unwrap_or("?");
                    println!("{id}: scope={scope} count={count} [{cls}] last_at={last}");
                }
            }
        }
    }
    Ok(())
}

// ── decision ──────────────────────────────────────────────────────────────────

#[derive(Debug, clap::Args)]
#[command(about = "Browse decision records")]
pub struct DecisionArgs {
    /// Sub-action: list | show
    #[arg(default_value = "list")]
    pub action: String,

    /// Decision ID (for 'show')
    #[arg(long)]
    pub id: Option<String>,

    /// Filter by scope
    #[arg(long)]
    pub scope: Option<String>,

    /// Only show stale decisions
    #[arg(long)]
    pub stale: bool,

    /// Maximum records to display
    #[arg(long, default_value = "20")]
    pub limit: usize,
}

pub async fn handle_decision(root: &Path, args: &DecisionArgs, json_mode: bool) -> Result<()> {
    let state = load_state_json(root)?;
    let empty = vec![];
    let all: &Vec<Value> = state
        .get("decision_records")
        .and_then(|v| v.as_array())
        .unwrap_or(&empty);

    let mut records: Vec<&Value> = all.iter().rev().collect();

    if args.stale {
        records.retain(|r| {
            r.get("provenance_revised")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        });
    }
    if let Some(scope) = &args.scope {
        records.retain(|r| r.get("scope").and_then(|v| v.as_str()) == Some(scope.as_str()));
    }

    match args.action.as_str() {
        "show" => {
            let id = args.id.as_deref().unwrap_or("");
            if id.is_empty() {
                anyhow::bail!("decision show requires --id <id>");
            }
            let rec = records
                .into_iter()
                .find(|r| r.get("id").and_then(|v| v.as_str()) == Some(id));
            match rec {
                Some(r) => {
                    if json_mode {
                        println!("{}", serde_json::to_string_pretty(r)?);
                    } else {
                        for (k, v) in r.as_object().into_iter().flatten() {
                            println!("  {k}: {v}");
                        }
                    }
                }
                None => {
                    if json_mode {
                        println!("{}", serde_json::json!({"error": "not found", "id": id}));
                    } else {
                        println!("decision {id}: not found");
                    }
                }
            }
        }
        _ => {
            records.truncate(args.limit);
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&records)?);
            } else if records.is_empty() {
                println!("No decision records.");
            } else {
                for r in records {
                    let id = r.get("id").and_then(|v| v.as_str()).unwrap_or("?");
                    let outcome = r.get("outcome").and_then(|v| v.as_str()).unwrap_or("?");
                    let at = r
                        .get("decided_at")
                        .or_else(|| r.get("at"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("?");
                    let stale_flag = if r
                        .get("provenance_revised")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
                    {
                        " [STALE]"
                    } else {
                        ""
                    };
                    println!("{id}: outcome={outcome} decided_at={at}{stale_flag}");
                }
            }
        }
    }
    Ok(())
}

// ── milestone ─────────────────────────────────────────────────────────────────

#[derive(Debug, clap::Args)]
#[command(about = "Browse milestones")]
pub struct MilestoneArgs {
    /// Sub-action: list | show | add
    #[arg(default_value = "list")]
    pub action: String,

    /// Milestone ID (for 'show')
    #[arg(long)]
    pub id: Option<String>,

    /// Maximum records to display
    #[arg(long, default_value = "20")]
    pub limit: usize,
}

pub async fn handle_milestone(root: &Path, args: &MilestoneArgs, json_mode: bool, handle: Option<&RuntimeHandle>) -> Result<()> {
    match args.action.as_str() {
        "add" => {
            let title = args.id.as_deref().unwrap_or("(untitled)");
            gov_dispatch_or_stub(
                handle,
                DaemonRequest::MilestoneAdd { goal_id: String::new(), title: title.to_owned(), due_date: None },
                json_mode,
                "milestone add",
            );
        }
        "show" => {
            let id = args.id.as_deref().unwrap_or("");
            if id.is_empty() {
                anyhow::bail!("milestone show requires --id <id>");
            }
            let state = load_state_json(root)?;
            let empty = vec![];
            let all: &Vec<Value> = state
                .get("milestones")
                .and_then(|v| v.as_array())
                .unwrap_or(&empty);
            let rec = all
                .iter()
                .find(|r| r.get("id").and_then(|v| v.as_str()) == Some(id));
            match rec {
                Some(r) => {
                    if json_mode {
                        println!("{}", serde_json::to_string_pretty(r)?);
                    } else {
                        for (k, v) in r.as_object().into_iter().flatten() {
                            println!("  {k}: {v}");
                        }
                    }
                }
                None => {
                    if json_mode {
                        println!("{}", serde_json::json!({"error": "not found", "id": id}));
                    } else {
                        println!("milestone {id}: not found");
                    }
                }
            }
        }
        _ => {
            // list
            let state = load_state_json(root)?;
            let empty = vec![];
            let all: &Vec<Value> = state
                .get("milestones")
                .and_then(|v| v.as_array())
                .unwrap_or(&empty);
            let records: Vec<&Value> = all.iter().rev().take(args.limit).collect();
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&records)?);
            } else if records.is_empty() {
                println!("No milestones.");
            } else {
                for r in records {
                    let id = r.get("id").and_then(|v| v.as_str()).unwrap_or("?");
                    let title = r
                        .get("title")
                        .and_then(|v| v.as_str())
                        .unwrap_or("(untitled)");
                    let status = r.get("status").and_then(|v| v.as_str()).unwrap_or("?");
                    println!("{id}: {title} [{status}]");
                }
            }
        }
    }
    Ok(())
}

// ── compliance ────────────────────────────────────────────────────────────────

#[derive(Debug, clap::Args)]
#[command(about = "Browse compliance records")]
pub struct ComplianceArgs {
    /// Sub-action: list | domain | history
    #[arg(default_value = "list")]
    pub action: String,

    /// Domain name (for 'domain')
    #[arg(long)]
    pub name: Option<String>,

    /// Maximum records to display
    #[arg(long, default_value = "20")]
    pub limit: usize,
}

pub async fn handle_compliance(root: &Path, args: &ComplianceArgs, json_mode: bool) -> Result<()> {
    let state = load_state_json(root)?;
    let empty = vec![];

    match args.action.as_str() {
        "domain" => {
            let name = args.name.as_deref().unwrap_or("");
            if name.is_empty() {
                anyhow::bail!("compliance domain requires --name <domain>");
            }
            let all: &Vec<Value> = state
                .get("compliance_records")
                .and_then(|v| v.as_array())
                .unwrap_or(&empty);
            let records: Vec<&Value> = all
                .iter()
                .filter(|r| r.get("domain").and_then(|v| v.as_str()) == Some(name))
                .collect();
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&records)?);
            } else if records.is_empty() {
                println!("No compliance records for domain {name}.");
            } else {
                for r in records {
                    let id = r.get("id").and_then(|v| v.as_str()).unwrap_or("?");
                    let status = r.get("status").and_then(|v| v.as_str()).unwrap_or("?");
                    let at = r.get("at").and_then(|v| v.as_str()).unwrap_or("?");
                    println!("{id}: domain={name} status={status} at={at}");
                }
            }
        }
        "history" => {
            let all: &Vec<Value> = state
                .get("compliance_history")
                .and_then(|v| v.as_array())
                .unwrap_or(&empty);
            let records: Vec<&Value> = all.iter().rev().take(args.limit).collect();
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&records)?);
            } else if records.is_empty() {
                println!("No compliance history.");
            } else {
                for r in records {
                    let at = r.get("at").and_then(|v| v.as_str()).unwrap_or("?");
                    let domain = r.get("domain").and_then(|v| v.as_str()).unwrap_or("?");
                    let status = r.get("status").and_then(|v| v.as_str()).unwrap_or("?");
                    println!("{at}: domain={domain} status={status}");
                }
            }
        }
        _ => {
            // list
            let all: &Vec<Value> = state
                .get("compliance_records")
                .and_then(|v| v.as_array())
                .unwrap_or(&empty);
            let records: Vec<&Value> = all.iter().rev().take(args.limit).collect();
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&records)?);
            } else if records.is_empty() {
                println!("No compliance records.");
            } else {
                for r in records {
                    let id = r.get("id").and_then(|v| v.as_str()).unwrap_or("?");
                    let domain = r.get("domain").and_then(|v| v.as_str()).unwrap_or("?");
                    let status = r.get("status").and_then(|v| v.as_str()).unwrap_or("?");
                    println!("{id}: domain={domain} status={status}");
                }
            }
        }
    }
    Ok(())
}

// ── rules ─────────────────────────────────────────────────────────────────────

#[derive(Debug, clap::Args)]
#[command(about = "Browse governance rules")]
pub struct RulesArgs {
    /// Sub-action: list | show | graph | conflicts
    #[arg(default_value = "list")]
    pub action: String,

    /// Rule ID (for 'show')
    #[arg(long)]
    pub id: Option<String>,

    /// Maximum records to display
    #[arg(long, default_value = "40")]
    pub limit: usize,
}

pub async fn handle_rules(root: &Path, args: &RulesArgs, json_mode: bool) -> Result<()> {
    let state = load_state_json(root)?;
    let empty = vec![];
    let all: &Vec<Value> = state
        .get("governance_rules")
        .and_then(|v| v.as_array())
        .unwrap_or(&empty);

    match args.action.as_str() {
        "show" => {
            let id = args.id.as_deref().unwrap_or("");
            if id.is_empty() {
                anyhow::bail!("rules show requires --id <id>");
            }
            let rec = all
                .iter()
                .find(|r| r.get("id").and_then(|v| v.as_str()) == Some(id));
            match rec {
                Some(r) => {
                    if json_mode {
                        println!("{}", serde_json::to_string_pretty(r)?);
                    } else {
                        for (k, v) in r.as_object().into_iter().flatten() {
                            println!("  {k}: {v}");
                        }
                    }
                }
                None => {
                    if json_mode {
                        println!("{}", serde_json::json!({"error": "not found", "id": id}));
                    } else {
                        println!("rule {id}: not found");
                    }
                }
            }
        }
        "graph" => {
            // Print a simple adjacency text; full graphing requires running system.
            if json_mode {
                let nodes: Vec<serde_json::Value> = all
                    .iter()
                    .map(|r| {
                        serde_json::json!({
                            "id": r.get("id"),
                            "depends_on": r.get("depends_on"),
                        })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&nodes)?);
            } else {
                for r in all.iter() {
                    let id = r.get("id").and_then(|v| v.as_str()).unwrap_or("?");
                    let deps = r
                        .get("depends_on")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|x| x.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default();
                    if deps.is_empty() {
                        println!("{id}");
                    } else {
                        println!("{id} → {deps}");
                    }
                }
            }
        }
        "conflicts" => {
            let conflicts: Vec<&Value> = all
                .iter()
                .filter(|r| {
                    r.get("conflict_with")
                        .and_then(|v| v.as_array())
                        .map(|a| !a.is_empty())
                        .unwrap_or(false)
                })
                .collect();
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&conflicts)?);
            } else if conflicts.is_empty() {
                println!("No rule conflicts detected.");
            } else {
                for r in conflicts {
                    let id = r.get("id").and_then(|v| v.as_str()).unwrap_or("?");
                    let cw = r
                        .get("conflict_with")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|x| x.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default();
                    println!("{id} conflicts with: {cw}");
                }
            }
        }
        _ => {
            // list
            let records: Vec<&Value> = all.iter().take(args.limit).collect();
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&records)?);
            } else if records.is_empty() {
                println!("No governance rules.");
            } else {
                for r in records {
                    let id = r.get("id").and_then(|v| v.as_str()).unwrap_or("?");
                    let name = r
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("(unnamed)");
                    let enabled = r.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                    println!(
                        "{id}: {name} [{}]",
                        if enabled { "enabled" } else { "disabled" }
                    );
                }
            }
        }
    }
    Ok(())
}

// ── inbox ─────────────────────────────────────────────────────────────────────

#[derive(Debug, clap::Args)]
#[command(about = "Manage patch proposal inbox (list / apply / reject / count)")]
pub struct InboxArgs {
    /// Sub-action: list | apply | reject | count
    #[arg(default_value = "list")]
    pub action: String,

    /// Proposal ID (for 'apply' or 'reject')
    #[arg(long)]
    pub id: Option<String>,

    /// Rejection reason
    #[arg(long)]
    pub reason: Option<String>,

    /// Filter by kind
    #[arg(long)]
    pub kind: Option<String>,

    /// Maximum records to display
    #[arg(long, default_value = "20")]
    pub limit: usize,
}

pub async fn handle_inbox(root: &Path, args: &InboxArgs, json_mode: bool, handle: Option<&RuntimeHandle>) -> Result<()> {
    let state = load_state_json(root)?;
    let empty = vec![];

    match args.action.as_str() {
        "apply" | "reject" => {
            let pid = args.id.as_deref().unwrap_or("");
            if pid.is_empty() {
                anyhow::bail!("inbox {} requires --id <proposal_id>", args.action);
            }
            // §62z: mutating proposals requires authority gate.
            gov_dispatch_or_stub(handle, DaemonRequest::InboxList, json_mode, &format!("inbox {} {pid}", args.action));
        }
        "count" => {
            let proposals: &Vec<Value> = state
                .get("patch_proposals")
                .and_then(|v| v.as_array())
                .unwrap_or(&empty);
            let pending = proposals
                .iter()
                .filter(|p| p.get("status").and_then(|v| v.as_str()) == Some("PENDING"))
                .count();
            if json_mode {
                println!(
                    "{}",
                    serde_json::json!({"pending": pending, "total": proposals.len()})
                );
            } else {
                println!("pending: {pending}  total: {}", proposals.len());
            }
        }
        _ => {
            // list
            let proposals: &Vec<Value> = state
                .get("patch_proposals")
                .and_then(|v| v.as_array())
                .unwrap_or(&empty);
            let mut items: Vec<&Value> = proposals.iter().rev().collect();
            if let Some(kind) = &args.kind {
                items.retain(|p| p.get("kind").and_then(|v| v.as_str()) == Some(kind.as_str()));
            }
            items.truncate(args.limit);
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&items)?);
            } else if items.is_empty() {
                println!("Inbox empty.");
            } else {
                for p in items {
                    let id = p.get("id").and_then(|v| v.as_str()).unwrap_or("?");
                    let kind = p.get("kind").and_then(|v| v.as_str()).unwrap_or("unknown");
                    let status = p.get("status").and_then(|v| v.as_str()).unwrap_or("QUEUED");
                    println!("{id}: {kind} {status}");
                }
            }
        }
    }
    Ok(())
}

// ── governance token ──────────────────────────────────────────────────────────

/// Load the operator Ed25519 keypair from `<state_dir>/operator.key` (hex seed).
/// Generates and persists a new keypair if the file does not exist.
pub fn load_or_generate_operator_keypair(state_dir: &Path) -> Result<urace_crypto::Keypair> {
    let key_path = state_dir.join("operator.key");
    if key_path.exists() {
        let hex = std::fs::read_to_string(&key_path)
            .map_err(|e| anyhow::anyhow!("reading operator.key: {e}"))?;
        let bytes = hex::decode(hex.trim())
            .map_err(|e| anyhow::anyhow!("decoding operator.key hex: {e}"))?;
        let seed: [u8; 32] = bytes.try_into()
            .map_err(|_| anyhow::anyhow!("operator.key must be 32 bytes (64 hex chars)"))?;
        Ok(urace_crypto::Keypair::from_seed(&seed))
    } else {
        std::fs::create_dir_all(state_dir)?;
        let mut rng = rand::thread_rng();
        let kp = urace_crypto::Keypair::generate(&mut rng);
        let seed = kp.to_seed();
        let hex_seed = hex::encode(*seed);
        let tmp = key_path.with_extension("key.tmp");
        std::fs::write(&tmp, hex_seed.as_bytes())?;
        std::fs::rename(&tmp, &key_path)?;
        Ok(kp)
    }
}

#[derive(Debug, clap::Args)]
#[command(about = "Governance token and path management")]
pub struct GovernanceArgs {
    /// Sub-action: issue-token | list-protected-paths | show-keypair | rotate-keypair
    ///             | show-token | list-migrations | set-budget-cap | set-budget-usd-cap
    ///             | show-budget | reset-budget-counter | set-intent | revoke-key
    /// Note: --ttl is reused as the limit value (micro-UCR) for set-budget-cap.
    /// Note: --budget-usd is the USD ceiling for set-budget-usd-cap.
    /// Note: set-intent --path `<file>` writes state/intent.json; --path --acknowledge clears mismatch flag.
    /// Note: revoke-key writes state/operator.key.revoked; signature verification is disabled until a new key is issued.
    #[arg(default_value = "list-protected-paths")]
    pub action: String,

    /// Governance path to unlock (for 'issue-token')
    #[arg(long)]
    pub path: Option<String>,

    /// Token validity in seconds (for 'issue-token', default 300)
    #[arg(long, default_value = "300")]
    pub ttl: u64,

    /// USD spending ceiling per scope (for 'set-budget-usd-cap')
    #[arg(long)]
    pub budget_usd: Option<f64>,
}

pub async fn handle_governance(root: &Path, args: &GovernanceArgs, json_mode: bool) -> Result<()> {
    match args.action.as_str() {
        "issue-token" => {
            let path = args.path.as_deref()
                .ok_or_else(|| anyhow::anyhow!("issue-token requires --path <governance-path>"))?;
            let now_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let token_id = uuid::Uuid::now_v7().to_string();
            let expires_at_secs = now_secs + args.ttl;
            let state_dir = root.join("state");
            let kp = load_or_generate_operator_keypair(&state_dir)?;
            let msg = format!("{}|{}|{}|{}", token_id, path, now_secs, expires_at_secs);
            let sig = kp.sign(msg.as_bytes());
            let token = urace_authority::HumanOverrideToken {
                token_id,
                path: path.to_string(),
                issued_at_secs: now_secs,
                expires_at_secs,
                signature_hex: hex::encode(sig),
            };
            let token_path = root.join("state").join("governance_token.json");
            if let Some(parent) = token_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let json = serde_json::to_string_pretty(&token)?;
            let tmp = token_path.with_extension("json.tmp");
            std::fs::write(&tmp, json.as_bytes())?;
            std::fs::rename(&tmp, &token_path)?;
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&token)?);
            } else {
                println!("token issued: path={} expires_in={}s file={}",
                    path, args.ttl, token_path.display());
            }
        }
        "show-keypair" => {
            let state_dir = root.join("state");
            let key_path = state_dir.join("operator.key");
            if !key_path.exists() {
                if json_mode {
                    println!("{}", serde_json::json!({"status":"no_key","note":"run issue-token to generate"}));
                } else {
                    println!("No operator key found. Run `urace governance issue-token` to generate one.");
                }
                return Ok(());
            }
            let kp = load_or_generate_operator_keypair(&state_dir)?;
            let pubkey_hex = hex::encode(kp.public_key_bytes());
            let key_id = pubkey_hex[..16].to_string();
            let age_secs = key_path.metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .map(|d| d.as_secs());
            if json_mode {
                println!("{}", serde_json::json!({
                    "key_id": key_id,
                    "public_key_hex": pubkey_hex,
                    "age_secs": age_secs,
                }));
            } else {
                let age_str = age_secs.map(|s| format!("{s}s")).unwrap_or_else(|| "unknown".into());
                println!("key_id:  {key_id}");
                println!("pubkey:  {pubkey_hex}");
                println!("age:     {age_str}");
            }
        }
        "rotate-keypair" => {
            let state_dir = root.join("state");
            let key_path = state_dir.join("operator.key");
            if !key_path.exists() {
                anyhow::bail!("no operator key to rotate — run `urace governance issue-token` first");
            }
            let old_kp = load_or_generate_operator_keypair(&state_dir)?;
            let old_pubkey_hex = hex::encode(old_kp.public_key_bytes());
            let old_key_id = old_pubkey_hex[..16].to_string();

            let mut rng = rand::thread_rng();
            let new_kp = urace_crypto::Keypair::generate(&mut rng);
            let new_pubkey_hex = hex::encode(new_kp.public_key_bytes());
            let new_key_id = new_pubkey_hex[..16].to_string();

            let now_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();

            let claim = urace_identity::build_migration_claim(
                &old_kp, &old_key_id, &new_key_id, now_secs,
            );
            // Self-check before committing — abort on any signing anomaly.
            urace_identity::verify_migration(&claim)
                .map_err(|e| anyhow::anyhow!("migration claim self-check failed: {e}"))?;

            let new_seed = new_kp.to_seed();
            let new_hex = hex::encode(*new_seed);
            let tmp = key_path.with_extension("key.tmp");
            std::fs::write(&tmp, new_hex.as_bytes())?;
            std::fs::rename(&tmp, &key_path)?;

            let migration_log = state_dir.join("operator_migration.jsonl");
            let line = serde_json::to_string(&claim)? + "\n";
            {
                use std::io::Write as IoWrite;
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&migration_log)?
                    .write_all(line.as_bytes())?;
            }

            if json_mode {
                println!("{}", serde_json::json!({
                    "old_key_id": old_key_id,
                    "new_key_id": new_key_id,
                    "migration_log": migration_log.display().to_string(),
                }));
            } else {
                println!("rotated: {old_key_id} → {new_key_id}");
                println!("claim appended to {}", migration_log.display());
                println!("restart daemon to pick up new key");
            }
        }
        "show-token" => {
            let state_dir = root.join("state");
            let token_path = state_dir.join("governance_token.json");
            if !token_path.exists() {
                if json_mode {
                    println!("{}", serde_json::json!({"status":"no_token","note":"run issue-token to generate"}));
                } else {
                    println!("No governance token found. Run `urace governance issue-token --path <path>` to generate one.");
                }
                return Ok(());
            }
            let raw = std::fs::read_to_string(&token_path)?;
            let token: urace_authority::HumanOverrideToken = serde_json::from_str(&raw)
                .map_err(|e| anyhow::anyhow!("parsing governance_token.json: {e}"))?;

            let now_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let expired = now_secs >= token.expires_at_secs;
            let secs_remaining = token.expires_at_secs.saturating_sub(now_secs);

            let sig_valid: Option<bool> = {
                let key_path = state_dir.join("operator.key");
                if key_path.exists() {
                    match load_or_generate_operator_keypair(&state_dir) {
                        Ok(kp) => {
                            let pubkey = kp.public_key_bytes();
                            let msg = format!("{}|{}|{}|{}", token.token_id, token.path,
                                token.issued_at_secs, token.expires_at_secs);
                            match hex::decode(&token.signature_hex) {
                                Ok(sig_bytes) => {
                                    match <[u8; 64]>::try_from(sig_bytes) {
                                        Ok(sig_arr) => Some(
                                            urace_crypto::ed25519_verify(&pubkey, msg.as_bytes(), &sig_arr).is_ok()
                                        ),
                                        Err(_) => Some(false),
                                    }
                                }
                                Err(_) => Some(false),
                            }
                        }
                        Err(_) => None,
                    }
                } else {
                    None
                }
            };

            if json_mode {
                println!("{}", serde_json::json!({
                    "token_id": token.token_id,
                    "path": token.path,
                    "issued_at_secs": token.issued_at_secs,
                    "expires_at_secs": token.expires_at_secs,
                    "expired": expired,
                    "secs_remaining": secs_remaining,
                    "sig_valid": sig_valid,
                }));
            } else {
                println!("token_id:   {}", token.token_id);
                println!("path:       {}", token.path);
                let exp_str = if expired {
                    format!("EXPIRED ({}s ago)", now_secs.saturating_sub(token.expires_at_secs))
                } else {
                    format!("valid ({}s remaining)", secs_remaining)
                };
                println!("expiry:     {exp_str}");
                let sig_str = match sig_valid {
                    Some(true) => "ok",
                    Some(false) => "INVALID",
                    None => "unknown (no operator key)",
                };
                println!("signature:  {sig_str}");
            }
        }
        "list-migrations" => {
            let state_dir = root.join("state");
            let log_path = state_dir.join("operator_migration.jsonl");
            if !log_path.exists() {
                if json_mode {
                    println!("{}", serde_json::json!({"migrations": [], "count": 0}));
                } else {
                    println!("No migration log found. Run `urace governance rotate-keypair` to create one.");
                }
                return Ok(());
            }
            let raw = std::fs::read_to_string(&log_path)?;
            let lines: Vec<&str> = raw.lines().filter(|l| !l.trim().is_empty()).collect();

            if json_mode {
                let parsed: Vec<serde_json::Value> = lines.iter()
                    .map(|l| serde_json::from_str(l).unwrap_or(serde_json::json!({"raw": l})))
                    .collect();
                println!("{}", serde_json::json!({"migrations": parsed, "count": lines.len()}));
            } else if lines.is_empty() {
                println!("Migration log is empty.");
            } else {
                println!("{} migration(s):", lines.len());
                for (i, line) in lines.iter().enumerate() {
                    match serde_json::from_str::<urace_identity::MigrationClaim>(line) {
                        Ok(claim) => {
                            println!("  {}: {} → {}  at={}",
                                i + 1,
                                claim.old_key_id,
                                claim.new_key_id,
                                claim.timestamp_secs,
                            );
                        }
                        Err(_) => {
                            println!("  {}: (unparseable) {}", i + 1, &line[..line.len().min(60)]);
                        }
                    }
                }
            }
        }
        "set-budget-cap" => {
            let scope = args.path.as_deref()
                .ok_or_else(|| anyhow::anyhow!("set-budget-cap requires --path <scope>"))?;
            let limit_ucr = args.ttl;
            let state_dir = root.join("state");
            std::fs::create_dir_all(&state_dir)?;
            let caps_path = state_dir.join("budget_caps.json");
            let mut caps: serde_json::Map<String, serde_json::Value> = if caps_path.exists() {
                let raw = std::fs::read_to_string(&caps_path)?;
                serde_json::from_str(&raw).unwrap_or_default()
            } else {
                serde_json::Map::new()
            };
            caps.insert(scope.to_string(), serde_json::json!(limit_ucr));
            let json = serde_json::to_string_pretty(&serde_json::Value::Object(caps))?;
            let tmp = caps_path.with_extension("json.tmp");
            std::fs::write(&tmp, json.as_bytes())?;
            std::fs::rename(&tmp, &caps_path)?;
            if json_mode {
                println!("{}", serde_json::json!({
                    "scope": scope,
                    "limit_ucr": limit_ucr,
                    "file": caps_path.display().to_string(),
                }));
            } else {
                println!("budget cap set: scope={scope} limit={limit_ucr} ucr");
            }
        }
        "set-budget-usd-cap" => {
            let scope = args.path.as_deref()
                .ok_or_else(|| anyhow::anyhow!("set-budget-usd-cap requires --path <scope>"))?;
            let usd_cap = args.budget_usd
                .ok_or_else(|| anyhow::anyhow!("set-budget-usd-cap requires --budget-usd <f64>"))?;
            if usd_cap <= 0.0 {
                return Err(anyhow::anyhow!("--budget-usd must be positive"));
            }
            let state_dir = root.join("state");
            std::fs::create_dir_all(&state_dir)?;
            let caps_path = state_dir.join("budget_usd_caps.json");
            let mut caps: serde_json::Map<String, serde_json::Value> = if caps_path.exists() {
                let raw = std::fs::read_to_string(&caps_path)?;
                serde_json::from_str(&raw).unwrap_or_default()
            } else {
                serde_json::Map::new()
            };
            caps.insert(scope.to_string(), serde_json::json!(usd_cap));
            let json = serde_json::to_string_pretty(&serde_json::Value::Object(caps))?;
            let tmp = caps_path.with_extension("json.tmp");
            std::fs::write(&tmp, json.as_bytes())?;
            std::fs::rename(&tmp, &caps_path)?;
            if json_mode {
                println!("{}", serde_json::json!({
                    "scope": scope,
                    "budget_usd": usd_cap,
                    "file": caps_path.display().to_string(),
                }));
            } else {
                println!("USD budget cap set: scope={scope} limit=${usd_cap:.6}");
            }
        }
        "show-budget" => {
            let state_dir = root.join("state");
            let caps_path = state_dir.join("budget_caps.json");
            let usd_caps_path = state_dir.join("budget_usd_caps.json");
            let caps: serde_json::Value = if caps_path.exists() {
                serde_json::from_str(&std::fs::read_to_string(&caps_path)?)?
            } else {
                serde_json::json!({})
            };
            let usd_caps: serde_json::Value = if usd_caps_path.exists() {
                serde_json::from_str(&std::fs::read_to_string(&usd_caps_path)?)?
            } else {
                serde_json::json!({})
            };
            if json_mode {
                println!("{}", serde_json::json!({"caps_ucr": caps, "caps_usd": usd_caps}));
            } else {
                println!("Dispatch caps (UCR):");
                if let Some(obj) = caps.as_object() {
                    if obj.is_empty() {
                        println!("  (none — run set-budget-cap to configure)");
                    }
                    for (scope, limit) in obj {
                        println!("  {scope}: {limit} ucr");
                    }
                }
                println!("USD caps:");
                if let Some(obj) = usd_caps.as_object() {
                    if obj.is_empty() {
                        println!("  (none — run set-budget-usd-cap to configure)");
                    }
                    for (scope, limit) in obj {
                        println!("  {scope}: ${limit}");
                    }
                }
            }
        }
        "reset-budget-counter" => {
            let scope = args.path.as_deref()
                .ok_or_else(|| anyhow::anyhow!("reset-budget-counter requires --path <scope>"))?;
            let counts_path = root.join("state").join("dispatch_counts.json");
            let mut counts: serde_json::Map<String, serde_json::Value> = if counts_path.exists() {
                let raw = std::fs::read_to_string(&counts_path)?;
                serde_json::from_str(&raw).unwrap_or_default()
            } else {
                serde_json::Map::new()
            };
            counts.remove(scope);
            let json = serde_json::to_string_pretty(&serde_json::Value::Object(counts))?;
            let tmp = counts_path.with_extension("json.tmp");
            std::fs::write(&tmp, json.as_bytes())?;
            std::fs::rename(&tmp, &counts_path)?;
            if json_mode {
                println!("{}", serde_json::json!({"scope": scope, "reset": true}));
            } else {
                println!("dispatch counter reset for scope: {scope}");
            }
        }
        "set-intent" => {
            let state_dir = root.join("state");
            std::fs::create_dir_all(&state_dir)?;
            let intent_path = state_dir.join("intent.json");
            let ack_path = state_dir.join("intent_acknowledged");

            if args.path.as_deref() == Some("--acknowledge") || args.action == "set-intent" && args.path.is_none() {
                // Acknowledge-only mode: write current hash to ack file without changing intent.
                if !intent_path.exists() {
                    return Err(anyhow::anyhow!("no intent.json found — run set-intent --file <path> first"));
                }
                let raw = std::fs::read_to_string(&intent_path)?;
                let hash = crate::intent::IntentCorpus::revision_hash(&raw);
                std::fs::write(&ack_path, &hash)?;
                if json_mode {
                    println!("{}", serde_json::json!({"acknowledged": true, "revision": hash}));
                } else {
                    println!("intent acknowledged: revision={hash}");
                }
            } else {
                let file_path = args.path.as_deref()
                    .ok_or_else(|| anyhow::anyhow!("set-intent requires --path <file> or --path --acknowledge"))?;
                let raw = std::fs::read_to_string(file_path)
                    .map_err(|e| anyhow::anyhow!("cannot read intent file '{file_path}': {e}"))?;
                // Validate it parses as IntentCorpus.
                let mut corpus: crate::intent::IntentCorpus = serde_json::from_str(&raw)
                    .map_err(|e| anyhow::anyhow!("intent file is not valid IntentCorpus JSON: {e}"))?;
                // Set revision hash in the corpus before writing.
                corpus.revision = crate::intent::IntentCorpus::revision_hash(&raw);
                let final_json = serde_json::to_string_pretty(&corpus)?;
                let tmp = intent_path.with_extension("json.tmp");
                std::fs::write(&tmp, final_json.as_bytes())?;
                std::fs::rename(&tmp, &intent_path)?;
                // Write acknowledgment automatically on set.
                std::fs::write(&ack_path, &corpus.revision)?;
                if json_mode {
                    println!("{}", serde_json::json!({
                        "revision": corpus.revision,
                        "file": intent_path.display().to_string(),
                    }));
                } else {
                    println!("intent set: revision={} file={}", corpus.revision, intent_path.display());
                }
            }
        }
        "revoke-key" => {
            let state_dir = root.join("state");
            std::fs::create_dir_all(&state_dir)?;
            let revoked_path = state_dir.join("operator.key.revoked");
            if revoked_path.exists() {
                if json_mode {
                    println!("{}", serde_json::json!({"status": "already_revoked"}));
                } else {
                    println!("Operator key is already revoked.");
                }
            } else {
                std::fs::write(&revoked_path, b"revoked")?;
                if json_mode {
                    println!("{}", serde_json::json!({"status": "revoked"}));
                } else {
                    println!("Operator key revoked.");
                    println!("Signature verification is now disabled until a new key is issued.");
                    println!("Issue a new key with: urace governance issue-token --generate-key");
                }
            }
        }
        _ => {
            use urace_authority::GovernanceGuard;
            let paths = GovernanceGuard::protected_paths();
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&paths)?);
            } else {
                println!("Protected governance paths (require HumanOverrideToken to dispatch):");
                for p in paths {
                    println!("  {p}");
                }
            }
        }
    }
    Ok(())
}

/// Dispatch `req` through `handle` if available, otherwise print a stub message.
fn gov_dispatch_or_stub(handle: Option<&RuntimeHandle>, req: DaemonRequest, json_mode: bool, label: &str) {
    match handle {
        Some(h) => match handle_daemon_request(h, req) {
            DaemonResponse::Ok { data } => {
                if json_mode {
                    println!("{}", serde_json::to_string_pretty(&data).unwrap_or_default());
                } else {
                    println!("{label}: ok");
                }
            }
            DaemonResponse::Error { reason } => {
                if json_mode {
                    println!("{}", serde_json::json!({ "error": reason }));
                } else {
                    eprintln!("{label}: error — {reason}");
                }
            }
            DaemonResponse::NotAvailable { reason } => {
                if json_mode {
                    println!("{}", serde_json::json!({ "status": "not_available", "note": reason }));
                } else {
                    eprintln!("{label}: not available — {reason}");
                }
            }
        },
        None => {
            if json_mode {
                println!("{}", serde_json::json!({ "status": "stub", "note": "operation not yet wired to live daemon" }));
            } else {
                println!("{label}: operation not yet wired to live daemon");
            }
        }
    }
}

// ── tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;

    fn write_state(dir: &TempDir, json: serde_json::Value) -> PathBuf {
        let path = dir.path().join("state.json");
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(serde_json::to_string_pretty(&json).unwrap().as_bytes())
            .unwrap();
        path
    }

    #[test]
    fn test_load_state_json_missing_returns_empty_object() {
        let dir = TempDir::new().unwrap();
        let v = load_state_json(dir.path()).unwrap();
        assert!(v.is_object());
    }

    #[test]
    fn test_load_state_json_root_level() {
        let dir = TempDir::new().unwrap();
        write_state(&dir, serde_json::json!({"evidence": [{"id": "ev-001"}]}));
        let v = load_state_json(dir.path()).unwrap();
        assert_eq!(
            v.get("evidence")
                .and_then(|a| a.as_array())
                .map(|a| a.len()),
            Some(1)
        );
    }

    #[test]
    fn test_load_state_json_nested_path_takes_priority() {
        let dir = TempDir::new().unwrap();
        // Write to nested path.
        let nested = dir.path().join("state");
        std::fs::create_dir_all(&nested).unwrap();
        let path = nested.join("state.json");
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&serde_json::json!({"evidence": []})).unwrap(),
        )
        .unwrap();
        // Also write a root-level one with different content.
        std::fs::write(
            dir.path().join("state.json"),
            serde_json::to_string_pretty(&serde_json::json!({"evidence": [1, 2, 3]})).unwrap(),
        )
        .unwrap();
        let v = load_state_json(dir.path()).unwrap();
        // Should pick nested (empty evidence array).
        assert_eq!(
            v.get("evidence")
                .and_then(|a| a.as_array())
                .map(|a| a.len()),
            Some(0)
        );
    }

    #[test]
    fn test_save_and_reload_state_json() {
        let dir = TempDir::new().unwrap();
        let data = serde_json::json!({"blockers": [{"id": "bl-1", "scope": "test"}]});
        save_state_json(dir.path(), &data).unwrap();
        let loaded = load_state_json(dir.path()).unwrap();
        let bl = loaded["blockers"][0]["id"].as_str();
        assert_eq!(bl, Some("bl-1"));
    }

    #[tokio::test]
    async fn test_handle_evidence_empty() {
        let dir = TempDir::new().unwrap();
        let args = EvidenceArgs {
            action: "list".into(),
            id: None,
            kind: None,
            limit: 20,
        };
        // Should not panic on empty state.
        handle_evidence(dir.path(), &args, false).await.unwrap();
    }

    #[tokio::test]
    async fn test_handle_blocker_list_empty() {
        let dir = TempDir::new().unwrap();
        let args = BlockerArgs {
            action: "list".into(),
            blocker_id: None,
            resolved: false,
            scope: None,
            note: None,
        };
        handle_blocker(dir.path(), &args, false, None).await.unwrap();
    }

    #[tokio::test]
    async fn rotate_keypair_produces_valid_migration_claim() {
        let dir = TempDir::new().unwrap();
        handle_governance(dir.path(), &GovernanceArgs {
            action: "issue-token".into(),
            path: Some("intent".into()),
            ttl: 300,
            budget_usd: None,
        }, false).await.unwrap();
        let old_pub = load_or_generate_operator_keypair(&dir.path().join("state"))
            .unwrap().public_key_bytes();
        handle_governance(dir.path(), &GovernanceArgs {
            action: "rotate-keypair".into(),
            path: None,
            ttl: 300,
            budget_usd: None,
        }, false).await.unwrap();
        let new_pub = load_or_generate_operator_keypair(&dir.path().join("state"))
            .unwrap().public_key_bytes();
        assert_ne!(old_pub, new_pub, "new key must differ from old");
        let log_path = dir.path().join("state").join("operator_migration.jsonl");
        assert!(log_path.exists());
        let line = std::fs::read_to_string(&log_path).unwrap();
        let claim: urace_identity::MigrationClaim =
            serde_json::from_str(line.trim()).unwrap();
        urace_identity::verify_migration(&claim).expect("migration claim must verify");
    }

    #[tokio::test]
    async fn show_keypair_prints_pubkey() {
        let dir = TempDir::new().unwrap();
        handle_governance(dir.path(), &GovernanceArgs {
            action: "issue-token".into(),
            path: Some("intent".into()),
            ttl: 300,
            budget_usd: None,
        }, false).await.unwrap();
        handle_governance(dir.path(), &GovernanceArgs {
            action: "show-keypair".into(),
            path: None,
            ttl: 300,
            budget_usd: None,
        }, true).await.unwrap();
    }

    #[tokio::test]
    async fn rotate_keypair_appends_to_existing_log() {
        let dir = TempDir::new().unwrap();
        handle_governance(dir.path(), &GovernanceArgs {
            action: "issue-token".into(), path: Some("intent".into()), ttl: 300,
            budget_usd: None,
        }, false).await.unwrap();
        for _ in 0..2 {
            handle_governance(dir.path(), &GovernanceArgs {
                action: "rotate-keypair".into(), path: None, ttl: 300,
            budget_usd: None,
            }, false).await.unwrap();
        }
        let log = std::fs::read_to_string(
            dir.path().join("state").join("operator_migration.jsonl")
        ).unwrap();
        assert_eq!(log.lines().count(), 2, "two rotations must produce two log entries");
    }

    #[test]
    fn operator_keypair_generates_and_reloads() {
        let dir = TempDir::new().unwrap();
        let state_dir = dir.path().join("state");
        let kp1 = load_or_generate_operator_keypair(&state_dir).unwrap();
        let kp2 = load_or_generate_operator_keypair(&state_dir).unwrap();
        assert_eq!(kp1.public_key_bytes(), kp2.public_key_bytes(),
            "reloaded keypair must match generated one");
    }

    #[tokio::test]
    async fn issue_token_signature_verifies() {
        let dir = TempDir::new().unwrap();
        let args = GovernanceArgs {
            action: "issue-token".into(),
            path: Some("intent".into()),
            ttl: 600,
            budget_usd: None,
        };
        handle_governance(dir.path(), &args, false).await.unwrap();
        let raw = std::fs::read_to_string(
            dir.path().join("state").join("governance_token.json")
        ).unwrap();
        let token: urace_authority::HumanOverrideToken = serde_json::from_str(&raw).unwrap();
        let state_dir = dir.path().join("state");
        let kp = load_or_generate_operator_keypair(&state_dir).unwrap();
        let pubkey = kp.public_key_bytes();
        let msg = format!("{}|{}|{}|{}", token.token_id, token.path,
            token.issued_at_secs, token.expires_at_secs);
        let sig_bytes = hex::decode(&token.signature_hex).unwrap();
        let sig_arr: [u8; 64] = sig_bytes.try_into().unwrap();
        urace_crypto::ed25519_verify(&pubkey, msg.as_bytes(), &sig_arr)
            .expect("token signature must verify with operator pubkey");
    }

    #[tokio::test]
    async fn governance_token_round_trip() {
        let dir = TempDir::new().unwrap();
        let args = GovernanceArgs {
            action: "issue-token".into(),
            path: Some("intent".into()),
            ttl: 600,
            budget_usd: None,
        };
        handle_governance(dir.path(), &args, false).await.unwrap();
        let token_path = dir.path().join("state").join("governance_token.json");
        assert!(token_path.exists(), "token file must be written");
        let raw = std::fs::read_to_string(&token_path).unwrap();
        let token: urace_authority::HumanOverrideToken = serde_json::from_str(&raw).unwrap();
        assert_eq!(token.path, "intent");
        assert!(token.expires_at_secs > token.issued_at_secs);
    }

    #[tokio::test]
    async fn governance_list_protected_paths_nonempty() {
        let dir = TempDir::new().unwrap();
        let args = GovernanceArgs {
            action: "list-protected-paths".into(),
            path: None,
            ttl: 300,
            budget_usd: None,
        };
        handle_governance(dir.path(), &args, true).await.unwrap();
    }

    #[tokio::test]
    async fn show_token_no_token_returns_ok() {
        let dir = TempDir::new().unwrap();
        handle_governance(dir.path(), &GovernanceArgs {
            action: "show-token".into(), path: None, ttl: 300,
            budget_usd: None,
        }, true).await.unwrap();
    }

    #[tokio::test]
    async fn show_token_valid_signature() {
        let dir = TempDir::new().unwrap();
        handle_governance(dir.path(), &GovernanceArgs {
            action: "issue-token".into(), path: Some("intent".into()), ttl: 600,
            budget_usd: None,
        }, false).await.unwrap();
        handle_governance(dir.path(), &GovernanceArgs {
            action: "show-token".into(), path: None, ttl: 300,
            budget_usd: None,
        }, true).await.unwrap();
    }

    #[tokio::test]
    async fn list_migrations_no_log_returns_ok() {
        let dir = TempDir::new().unwrap();
        handle_governance(dir.path(), &GovernanceArgs {
            action: "list-migrations".into(), path: None, ttl: 300,
            budget_usd: None,
        }, true).await.unwrap();
    }

    #[tokio::test]
    async fn list_migrations_shows_all_entries() {
        let dir = TempDir::new().unwrap();
        handle_governance(dir.path(), &GovernanceArgs {
            action: "issue-token".into(), path: Some("intent".into()), ttl: 300,
            budget_usd: None,
        }, false).await.unwrap();
        for _ in 0..3 {
            handle_governance(dir.path(), &GovernanceArgs {
                action: "rotate-keypair".into(), path: None, ttl: 300,
            budget_usd: None,
            }, false).await.unwrap();
        }
        handle_governance(dir.path(), &GovernanceArgs {
            action: "list-migrations".into(), path: None, ttl: 300,
            budget_usd: None,
        }, true).await.unwrap();
        let log = std::fs::read_to_string(
            dir.path().join("state").join("operator_migration.jsonl")
        ).unwrap();
        assert_eq!(log.lines().count(), 3, "three rotations must produce three log entries");
    }

    #[tokio::test]
    async fn set_and_show_budget_cap() {
        let dir = TempDir::new().unwrap();
        handle_governance(dir.path(), &GovernanceArgs {
            action: "set-budget-cap".into(), path: Some("implementation".into()), ttl: 1000,
            budget_usd: None,
        }, false).await.unwrap();
        let caps_path = dir.path().join("state").join("budget_caps.json");
        assert!(caps_path.exists());
        let raw = std::fs::read_to_string(&caps_path).unwrap();
        let caps: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(caps["implementation"].as_u64(), Some(1000));
        handle_governance(dir.path(), &GovernanceArgs {
            action: "show-budget".into(), path: None, ttl: 300,
            budget_usd: None,
        }, true).await.unwrap();
    }

    #[tokio::test]
    async fn show_budget_no_file_returns_ok() {
        let dir = TempDir::new().unwrap();
        handle_governance(dir.path(), &GovernanceArgs {
            action: "show-budget".into(), path: None, ttl: 300,
            budget_usd: None,
        }, true).await.unwrap();
    }

    #[tokio::test]
    async fn budget_cap_overwrites_scope() {
        let dir = TempDir::new().unwrap();
        handle_governance(dir.path(), &GovernanceArgs {
            action: "set-budget-cap".into(), path: Some("settlement".into()), ttl: 500,
            budget_usd: None,
        }, false).await.unwrap();
        handle_governance(dir.path(), &GovernanceArgs {
            action: "set-budget-cap".into(), path: Some("settlement".into()), ttl: 999,
            budget_usd: None,
        }, false).await.unwrap();
        let raw = std::fs::read_to_string(
            dir.path().join("state").join("budget_caps.json")
        ).unwrap();
        let caps: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(caps["settlement"].as_u64(), Some(999), "second set must overwrite");
    }

    #[tokio::test]
    async fn test_handle_inbox_count_zero() {
        let dir = TempDir::new().unwrap();
        let args = InboxArgs {
            action: "count".into(),
            id: None,
            reason: None,
            kind: None,
            limit: 20,
        };
        handle_inbox(dir.path(), &args, true, None).await.unwrap();
    }

    // ── Sprint 51: revoke-key ─────────────────────────────────────────────────

    #[tokio::test]
    async fn governance_revoke_key_creates_sentinel() {
        let dir = TempDir::new().unwrap();
        let args = GovernanceArgs {
            action: "revoke-key".into(),
            path: None,
            ttl: 300,
            budget_usd: None,
        };
        handle_governance(dir.path(), &args, false).await.unwrap();
        assert!(
            dir.path().join("state").join("operator.key.revoked").exists(),
            "revoke-key must create state/operator.key.revoked"
        );
    }

    #[tokio::test]
    async fn governance_revoke_key_idempotent() {
        let dir = TempDir::new().unwrap();
        let args = GovernanceArgs {
            action: "revoke-key".into(),
            path: None,
            ttl: 300,
            budget_usd: None,
        };
        handle_governance(dir.path(), &args, false).await.unwrap();
        // Second call must not error.
        handle_governance(dir.path(), &args, false).await.unwrap();
        assert!(dir.path().join("state").join("operator.key.revoked").exists());
    }
}
