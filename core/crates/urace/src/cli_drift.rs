//! CLI handler for `urace drift <status|explain|set-profile|tune>` (Drift #H).
//!
//! All four subcommands run in-process on the loaded `RuntimeConfig` — they
//! never shell out and never touch an executor. `status` + `explain` are
//! read-only; `set-profile` rewrites the saved config after validating the new
//! `DriftGuardConfig`; `tune` prints a single-field `ConfigTune` proposal that
//! an operator can submit via the authority verb (authority gating happens
//! upstream — this command only builds the proposal body).

use crate::cli::{DriftExplainArgs, DriftSetProfileArgs, DriftStatusArgs, DriftTuneArgs};
use anyhow::{anyhow, Context, Result};
use serde_json::json;
use std::path::PathBuf;
use urace_config::drift_guard::{CapabilityClass, DriftGuardConfig, ProfileLabel};

/// `urace drift status` — print the active config + breaker state.
pub async fn handle_status(args: DriftStatusArgs, as_json: bool) -> Result<()> {
    let cfg = DriftGuardConfig::default();
    cfg.validate()
        .map_err(|e| anyhow!("loaded drift config invalid: {e}"))?;
    let state_path = args
        .state
        .unwrap_or_else(|| PathBuf::from("state/drift_breaker.json"));
    let breaker_state = if state_path.exists() {
        serde_json::from_slice(&std::fs::read(&state_path)?)
            .unwrap_or_else(|_| json!({"note": "unparseable"}))
    } else {
        json!({"note": "no breaker state file yet"})
    };

    let exec_warn = cfg
        .warn_threshold_bps
        .get(&CapabilityClass::Execution)
        .copied()
        .unwrap_or(0);
    let exec_deny = cfg
        .deny_threshold_bps
        .get(&CapabilityClass::Execution)
        .copied()
        .unwrap_or(0);
    let out = json!({
        "profile": format!("{:?}", cfg.profile),
        "realized_window_epochs": cfg.realized_window_epochs,
        "market_ema_alpha_bps": cfg.market_ema_alpha_bps,
        "hard_ceiling_axes_count": cfg.hard_ceiling_axes.len(),
        "execution_warn_bps": exec_warn,
        "execution_deny_bps": exec_deny,
        "breaker_state_path": state_path.display().to_string(),
        "breaker_state": breaker_state,
    });
    emit(out, as_json);
    Ok(())
}

/// `urace drift explain [--digest HEX]` — read the verdict for a digest from
/// the bonded-drift journal, if present, otherwise print the last entry.
pub async fn handle_explain(args: DriftExplainArgs, as_json: bool) -> Result<()> {
    let journal_path = PathBuf::from("state/drift_outcome.jsonl");
    if !journal_path.exists() {
        emit(
            json!({
                "note": "no bonded-drift journal yet; nothing to explain",
            }),
            as_json,
        );
        return Ok(());
    }
    let content = std::fs::read_to_string(&journal_path).context("read drift journal")?;
    let mut match_: Option<serde_json::Value> = None;
    for line in content.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let v: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if let Some(hex) = &args.digest {
            if v.get("bond_id")
                .is_some_and(|b| b.to_string().contains(hex))
            {
                match_ = Some(v);
            }
        } else {
            match_ = Some(v);
        }
    }
    let out = match_.unwrap_or_else(|| json!({"note": "no matching verdict found"}));
    emit(out, as_json);
    Ok(())
}

/// `urace drift set-profile --profile <name>` — replace the saved drift config
/// with a named preset. `--dry-run` prints the result without writing.
pub async fn handle_set_profile(args: DriftSetProfileArgs, as_json: bool) -> Result<()> {
    let label = parse_profile(&args.profile)?;
    let cfg = DriftGuardConfig::from_profile(label);
    cfg.validate()
        .map_err(|e| anyhow!("preset {:?} produced invalid config: {e}", label))?;
    let exec_warn = cfg
        .warn_threshold_bps
        .get(&CapabilityClass::Execution)
        .copied()
        .unwrap_or(0);
    let exec_deny = cfg
        .deny_threshold_bps
        .get(&CapabilityClass::Execution)
        .copied()
        .unwrap_or(0);
    let payload = json!({
        "profile": format!("{:?}", label),
        "dry_run": args.dry_run,
        "config_summary": {
            "realized_window_epochs": cfg.realized_window_epochs,
            "market_ema_alpha_bps": cfg.market_ema_alpha_bps,
            "hard_ceiling_axes_count": cfg.hard_ceiling_axes.len(),
            "execution_warn_bps": exec_warn,
            "execution_deny_bps": exec_deny,
        },
    });
    emit(payload, as_json);
    if args.dry_run {
        return Ok(());
    }
    let path = PathBuf::from("state/drift_guard.json");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    std::fs::write(&path, serde_json::to_vec_pretty(&cfg)?).context("write drift_guard.json")?;
    Ok(())
}

/// `urace drift tune --field <path> --value <n> --tier <t>` — build a single-
/// field `ConfigTune` proposal body. The actual proposal submission runs
/// through `urace-authority::config_tune`; this command just serializes the
/// payload so an operator can inspect it before submitting.
pub async fn handle_tune(args: DriftTuneArgs, as_json: bool) -> Result<()> {
    let tier = parse_tier(&args.tier)?;
    let out = json!({
        "proposal_kind": "config_tune",
        "field": args.field,
        "value": args.value,
        "tier": tier,
        "note": "submit via `urace authority config-tune submit` to apply",
    });
    emit(out, as_json);
    Ok(())
}

fn parse_profile(name: &str) -> Result<ProfileLabel> {
    match name.trim().to_ascii_lowercase().as_str() {
        "conservative" | "strict" => Ok(ProfileLabel::Conservative),
        "balanced" | "default" => Ok(ProfileLabel::Balanced),
        "exploratory" | "lenient" => Ok(ProfileLabel::Exploratory),
        "research" => Ok(ProfileLabel::Research),
        other => Err(anyhow!(
            "unknown profile {other:?}; expected one of: conservative, balanced, exploratory, research"
        )),
    }
}

fn parse_tier(name: &str) -> Result<&'static str> {
    match name.trim().to_ascii_lowercase().as_str() {
        "soft" => Ok("soft"),
        "hard" => Ok("hard"),
        "constitutional" => Ok("constitutional"),
        other => Err(anyhow!(
            "unknown tier {other:?}; expected: soft, hard, constitutional"
        )),
    }
}

fn emit(v: serde_json::Value, as_json: bool) {
    if as_json {
        println!("{}", serde_json::to_string(&v).unwrap_or_default());
    } else {
        println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_profile_accepts_aliases() {
        assert!(matches!(
            parse_profile("strict").unwrap(),
            ProfileLabel::Conservative
        ));
        assert!(matches!(
            parse_profile("Default").unwrap(),
            ProfileLabel::Balanced
        ));
        assert!(matches!(
            parse_profile("LENIENT").unwrap(),
            ProfileLabel::Exploratory
        ));
        assert!(matches!(
            parse_profile("research").unwrap(),
            ProfileLabel::Research
        ));
    }

    #[test]
    fn parse_profile_rejects_unknown() {
        let err = parse_profile("yolo").unwrap_err();
        assert!(err.to_string().contains("unknown profile"));
    }

    #[test]
    fn parse_tier_accepts_three_tiers() {
        assert_eq!(parse_tier("soft").unwrap(), "soft");
        assert_eq!(parse_tier("Hard").unwrap(), "hard");
        assert_eq!(parse_tier("CONSTITUTIONAL").unwrap(), "constitutional");
    }

    #[test]
    fn parse_tier_rejects_unknown() {
        let err = parse_tier("meta").unwrap_err();
        assert!(err.to_string().contains("unknown tier"));
    }
}
