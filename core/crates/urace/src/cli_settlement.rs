//! Settlement subcommand handlers for the `urace` CLI.
//!
//! Covers: settle, settle status, balance.

use anyhow::Result;
use std::path::Path;

use crate::cli::{LightningSettleSubcmd, SettleArgs, SettleSubcmd};
use crate::config;
use crate::runtime_loop;

// ── settle ────────────────────────────────────────────────────────────────────

pub async fn handle_settle(
    root: &Path,
    args: SettleArgs,
    cfg: config::RuntimeConfig,
    json_mode: bool,
) -> Result<()> {
    use urace_settlement::settlement_manager::{SettlementConfig, SettlementManager};
    use urace_settlement::SettlementRail;
    use std::collections::HashMap;

    match &args.cmd {
        Some(SettleSubcmd::Status) => return handle_settle_status(root, json_mode).await,
        Some(SettleSubcmd::Lightning(la)) => {
            return handle_settle_lightning(&la.cmd, &cfg).await;
        }
        Some(SettleSubcmd::Configure { rail, credential }) => {
            return handle_settle_configure(root, rail.as_deref(), credential.as_deref()).await;
        }
        None => {}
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

// ── settle lightning ──────────────────────────────────────────────────────────

async fn handle_settle_lightning(
    cmd: &LightningSettleSubcmd,
    _cfg: &config::RuntimeConfig,
) -> Result<()> {
    // §62z gate: settlement is a financial scope; requires financial_operations delegation.
    use urace_authority::authority::{resolve_with_config, AuthorityConfig, Objective};
    use urace_types::AuthorityOutcome;
    let authority_config = AuthorityConfig::default();
    let obj = Objective {
        id: Some("cli-lightning-settle".into()),
        scope: "settlement".into(),
        title: "operator-initiated Lightning settlement via CLI".into(),
        reason: Some("direct CLI invocation".into()),
        necessity_evidence: None,
        lower_impact_route_sufficient: Some(false),
        subset_ref: None,
    };
    let budget = urace_authority::BudgetWindow::from_autonomy(&authority_config.autonomy);
    let auth = resolve_with_config(&obj, &authority_config, None, &[], &budget);
    if !matches!(auth.outcome, AuthorityOutcome::AutonomouslyAuthorized) {
        anyhow::bail!(
            "§62z: settlement requires financial_operations delegation — outcome: {:?}",
            auth.outcome
        );
    }

    // ldk-node state directory — operators may override via config in future.
    let node_dir = ".lightning-node";

    use urace_settlement::lightning::LightningSettlementAdapter;
    match cmd {
        LightningSettleSubcmd::GenerateInvoice { amount_sats, description } => {
            let adapter = LightningSettlementAdapter::new(node_dir)
                .map_err(|e| anyhow::anyhow!("failed to start ldk-node: {e}"))?;
            let invoice = adapter
                .create_invoice(*amount_sats, description)
                .map_err(|e| anyhow::anyhow!("generate_invoice failed: {e}"))?;
            println!("{invoice}");
        }
        LightningSettleSubcmd::Pay { bolt11 } => {
            let adapter = LightningSettlementAdapter::new(node_dir)
                .map_err(|e| anyhow::anyhow!("failed to start ldk-node: {e}"))?;
            let payment_id = adapter
                .pay_invoice(bolt11)
                .map_err(|e| anyhow::anyhow!("pay_invoice failed: {e}"))?;
            println!("submitted: {payment_id}");

            // Poll for confirmation — 500 ms intervals, 60 s timeout.
            // Strike sandbox can take up to 45s on first payment in a session.
            const POLL_INTERVAL_MS: u64 = 500;
            const TIMEOUT_SECS: u64 = 60;
            let deadline = std::time::Instant::now()
                + std::time::Duration::from_secs(TIMEOUT_SECS);
            loop {
                if adapter.check_payment(&payment_id) {
                    println!("confirmed: {payment_id}");
                    break;
                }
                if std::time::Instant::now() >= deadline {
                    anyhow::bail!(
                        "payment confirmation timed out after {TIMEOUT_SECS}s (id: {payment_id})"
                    );
                }
                tokio::time::sleep(std::time::Duration::from_millis(POLL_INTERVAL_MS)).await;
            }
        }
    }
    Ok(())
}

// ── settle status ─────────────────────────────────────────────────────────────

pub async fn handle_settle_status(root: &Path, json_mode: bool) -> Result<()> {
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

// ── settle configure ──────────────────────────────────────────────────────────

/// Write `settlement_rail = <rail>` to the operator config and print fingerprint
/// acknowledgement instructions. When `rail` is `None`, prompts interactively.
pub async fn handle_settle_configure(
    root: &Path,
    rail: Option<&str>,
    credential: Option<&str>,
) -> Result<()> {
    let selected_rail = match rail {
        Some(r) => r.to_owned(),
        None => {
            // Interactive prompt — read from stdin.
            println!("Current settlement rail: (run `urace settle status` to check)");
            println!("Select rail [lightning/evm/none]: ");
            let mut input = String::new();
            std::io::stdin().read_line(&mut input)?;
            input.trim().to_owned()
        }
    };

    let valid_rails = ["lightning", "evm", "none", "managed_lightning"];
    if !valid_rails.contains(&selected_rail.as_str()) {
        anyhow::bail!(
            "unknown rail '{}'. Valid values: lightning, evm, none",
            selected_rail
        );
    }

    // For lightning: validate credential if provided.
    if selected_rail == "lightning" {
        if let Some(key) = credential {
            #[cfg(feature = "lightning")]
            {
                use urace_settlement::lightning::LightningSettlementAdapter;
                LightningSettlementAdapter::connect_testnet(key)
                    .await
                    .map_err(|e| anyhow::anyhow!("lightning credential validation failed: {e}"))?;
                println!("Lightning credential validated.");
            }
            #[cfg(not(feature = "lightning"))]
            {
                let _ = key;
                println!("note: lightning feature not compiled in; credential not validated");
            }
        }
    }

    // For evm: validate RPC URL if provided.
    if selected_rail == "evm" {
        if let Some(rpc_url) = credential {
            let client = reqwest::Client::new();
            let probe = client
                .post(rpc_url)
                .json(&serde_json::json!({
                    "jsonrpc": "2.0", "method": "eth_blockNumber", "params": [], "id": 1
                }))
                .send()
                .await;
            match probe {
                Ok(r) if r.status().is_success() => println!("EVM RPC reachable."),
                Ok(r) => println!("warning: EVM RPC returned HTTP {}", r.status()),
                Err(e) => println!("warning: EVM RPC unreachable: {e}"),
            }
        }
    }

    // Load, update, and save the config.
    let config_path = crate::config::default_config_path();
    let mut cfg = if config_path.exists() {
        crate::config::load(&config_path)?
    } else {
        crate::config::RuntimeConfig::default()
    };
    cfg.settlement_rail = selected_rail.clone();

    if let Some(parent) = config_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::config::save(&cfg, &config_path)?;
    println!("Settlement rail set to '{}' in {}.", selected_rail, config_path.display());
    println!();
    println!(
        "Config updated. Settlement fingerprint must be acknowledged: \
         delete state/settlement_config.fingerprint to proceed."
    );

    let _ = root;
    Ok(())
}

/// Non-interactive version for tests: writes config to an explicit path.
pub fn configure_settlement_rail_to_file(
    config_path: &Path,
    rail: &str,
) -> anyhow::Result<()> {
    let valid_rails = ["lightning", "evm", "none", "managed_lightning"];
    if !valid_rails.contains(&rail) {
        anyhow::bail!("unknown rail '{rail}'");
    }
    let mut cfg = if config_path.exists() {
        crate::config::load(config_path)?
    } else {
        crate::config::RuntimeConfig::default()
    };
    cfg.settlement_rail = rail.to_owned();
    if let Some(parent) = config_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::config::save(&cfg, config_path)
}

// ── balance ───────────────────────────────────────────────────────────────────

pub fn handle_balance(root: &Path, json_mode: bool) -> Result<()> {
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
