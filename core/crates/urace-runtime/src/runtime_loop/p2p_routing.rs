use super::LoopContext;
use serde_json::Value;
use std::sync::Arc;
use tracing::{debug, info, warn};
use urace_authority::authority::{resolve_with_config, Objective};
use urace_executor::{ExecutionRequest, ResourceLimits};

// ── Standalone task inbox ─────────────────────────────────────────────────────

/// Read all JSONL lines from `path`; silently skips missing or corrupt entries.
fn read_jsonl_lines(path: &std::path::Path) -> Vec<Value> {
    if !path.exists() {
        return vec![];
    }
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// Process pending tasks from `state/task_inbox.jsonl`.
///
/// Each cycle the daemon reads tasks submitted by the web API, runs the §62z
/// authority check per task scope, executes approved tasks via the executor pool,
/// and appends results to `state/task_results.jsonl`.  Processed task IDs are
/// tracked via the results file so entries are never processed twice.
pub(crate) async fn process_task_inbox(ctx: &Arc<LoopContext>) {
    use std::collections::HashSet;
    use std::io::Write as _;
    use urace_types::AuthorityOutcome;

    let inbox_path = ctx.root.join("state").join("task_inbox.jsonl");
    let results_path = ctx.root.join("state").join("task_results.jsonl");

    if !inbox_path.exists() {
        return;
    }

    let processed: HashSet<String> = read_jsonl_lines(&results_path)
        .into_iter()
        .filter_map(|v| {
            v.get("task_id")
                .and_then(|id| id.as_str())
                .map(|s| s.to_string())
        })
        .collect();

    let inbox = read_jsonl_lines(&inbox_path);
    if inbox.is_empty() {
        return;
    }

    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    for entry in inbox {
        let task_id = match entry.get("task_id").and_then(|v| v.as_str()) {
            Some(id) => id.to_string(),
            None => continue,
        };
        if processed.contains(&task_id) {
            continue;
        }

        let scope = entry
            .get("scope")
            .and_then(|v| v.as_str())
            .unwrap_or("executor")
            .to_string();
        let description = entry
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let code = entry
            .get("code")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let required_capabilities: Vec<String> = entry
            .get("required_capabilities")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();

        // §62z authority check
        let obj = Objective {
            id: Some(task_id.clone()),
            scope: scope.clone(),
            title: description.clone(),
            reason: Some("standalone task injection".into()),
            necessity_evidence: None,
            lower_impact_route_sufficient: Some(true),
            subset_ref: None,
        };
        let resolution = resolve_with_config(
            &obj,
            &ctx.authority_config,
            Some(&ctx.self_evolution_policy),
            &[],
            &ctx.budget_window,
        );
        let authority_outcome = format!("{:?}", resolution.outcome);

        let result_entry = if matches!(resolution.outcome, AuthorityOutcome::AutonomouslyAuthorized)
        {
            let capability = required_capabilities
                .first()
                .cloned()
                .unwrap_or_else(|| "general".into());
            let request = ExecutionRequest {
                executor_id: task_id.clone(),
                scope: capability,
                code: code.clone(),
                resource_limits: ResourceLimits::default(),
                context_source: None,
            };

            let input_tokens = urace_executor::estimate_tokens(&code);
            let baseline = urace_cost::DirectCallBaseline::new();
            let direct_usd = baseline.estimate_direct_cost("claude-sonnet-4-6", input_tokens, 0);

            let exec_result = match ctx.executor_pool.lock() {
                Ok(pool) => pool.submit(request),
                Err(_) => Err(urace_executor::ExecutorError::Execution(
                    "executor pool lock poisoned".into(),
                )),
            };
            ctx.cost_ledger.record_call_with_baseline(
                "local",
                "claude-sonnet-4-6",
                &task_id,
                "daemon",
                input_tokens,
                0,
                0,
                0,
                0.0,
                direct_usd,
                Some(scope.as_str()),
            );

            match exec_result {
                Ok(result) => {
                    let status = if result.success {
                        "completed"
                    } else {
                        "failed"
                    };
                    serde_json::json!({
                        "task_id": task_id,
                        "processed_at": now_secs,
                        "status": status,
                        "output": result.output,
                        "error": result.error,
                        "authority_outcome": authority_outcome,
                        "cost_usd": direct_usd,
                    })
                }
                Err(e) => serde_json::json!({
                    "task_id": task_id,
                    "processed_at": now_secs,
                    "status": "error",
                    "output": null,
                    "error": e.to_string(),
                    "authority_outcome": authority_outcome,
                    "cost_usd": 0.0,
                }),
            }
        } else {
            debug!(
                task_id = %task_id,
                outcome = %authority_outcome,
                "inbox task denied by §62z authority gate"
            );
            serde_json::json!({
                "task_id": task_id,
                "processed_at": now_secs,
                "status": "denied",
                "output": null,
                "error": null,
                "authority_outcome": authority_outcome,
                "cost_usd": 0.0,
            })
        };

        let append_result = (|| -> std::io::Result<()> {
            if let Some(parent) = results_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let line = serde_json::to_string(&result_entry).map_err(std::io::Error::other)?;
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&results_path)?;
            writeln!(file, "{line}")?;
            Ok(())
        })();

        match append_result {
            Ok(()) => info!(
                task_id = %task_id,
                status = result_entry["status"].as_str().unwrap_or("?"),
                "inbox task processed"
            ),
            Err(e) => warn!(error = %e, task_id = %task_id, "failed to write task result"),
        }
    }
}
