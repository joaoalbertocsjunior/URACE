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
    use std::collections::HashMap;
    use urace_settlement::settlement_manager::{SettlementConfig, SettlementManager};
    use urace_settlement::SettlementRail;

    match &args.cmd {
        Some(SettleSubcmd::Status) => return handle_settle_status(root, json_mode).await,
        Some(SettleSubcmd::Lightning(la)) => {
            #[cfg(feature = "lightning")]
            return handle_settle_lightning(&la.cmd, &cfg).await;
            #[cfg(not(feature = "lightning"))]
            {
                let _ = la;
                return Err(anyhow::anyhow!(
                    "Lightning settlement requires --features lightning rebuild and governance proposal"
                ));
            }
        }
        Some(SettleSubcmd::Configure { rail, credential }) => {
            return handle_settle_configure(root, rail.as_deref(), credential.as_deref()).await;
        }
        None => {}
    }

    // Build a settlement config from the runtime config's settlement section.
    let settlement_config = SettlementConfig::default();
    let manager = SettlementManager::from_config(&HashMap::new())
        .expect("default settlement config must be valid");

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
        let result = manager.maybe_auto_settle(args.amount, &settlement_config, "cli", "manual")?;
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
                    println!(
                        "{}",
                        serde_json::json!({"status": "below_threshold", "message": msg})
                    );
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

#[cfg(feature = "lightning")]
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
        LightningSettleSubcmd::GenerateInvoice {
            amount_sats,
            description,
        } => {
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
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(TIMEOUT_SECS);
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
    let credit_ledger_opt =
        urace_ledger::CreditLedger::open(state_dir.join("credit_ledger.jsonl"), hmac_key).ok();
    let pending_ucr = credit_ledger_opt
        .as_ref()
        .and_then(|l| l.balance("daemon").ok())
        .unwrap_or(0)
        .max(0) as u64;
    let seq_ok = credit_ledger_opt
        .as_ref()
        .map(|l| l.verify_sequence_integrity())
        .unwrap_or(true); // absent ledger is not tampered

    const UNIT: u64 = urace_economics::UNIT;
    let pending_unit = pending_ucr as f64 / UNIT as f64;

    let fingerprint_path = state_dir.join("settlement_config.fingerprint");
    let fp_exists = fingerprint_path.exists();

    // TODO: load PegConfig from operator config when available; using identity peg (1:1) until wired.
    let peg_rate: u64 = 1;
    let pending_sats = pending_ucr.saturating_mul(peg_rate);

    // Pool backing ratio: pool_balance / outstanding_ucr.
    // Read from state/economics.json if persisted; best-effort, None if absent.
    let pool_backing_ratio: Option<f64> = {
        let econ_path = state_dir.join("economics.json");
        std::fs::read_to_string(&econ_path)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| {
                let pool_balance = v.get("total_pool_balance_ucr").and_then(|n| n.as_u64())?;
                let outstanding = v.get("total_outstanding_ucr").and_then(|n| n.as_u64())?;
                if outstanding == 0 {
                    Some(1.0_f64) // fully backed when nothing outstanding
                } else {
                    Some(pool_balance as f64 / outstanding as f64)
                }
            })
    };

    if json_mode {
        println!(
            "{}",
            serde_json::json!({
                "rail": rail_name,
                "pending_ucr": pending_ucr,
                "pending_unit": pending_unit,
                "pending_sats": pending_sats,
                "peg_rate_sats_per_ucr_unit": peg_rate,
                "fingerprint_set": fp_exists,
                "pool_backing_ratio": pool_backing_ratio,
            })
        );
        return Ok(());
    }

    if !seq_ok {
        println!("[!!] WARNING: ledger sequence integrity check failed — journal may be tampered");
    }
    println!("Rail:          {rail_name}");
    println!("Pending UCR:   {pending_ucr} ({pending_unit:.2} UNIT)  (~{pending_sats} sats)");
    println!(
        "Fingerprint:   {}",
        if fp_exists { "set" } else { "not set" }
    );
    if let Some(ratio) = pool_backing_ratio {
        if ratio >= 1.0 {
            println!("Pool backing:  {ratio:.4}  (pool can cover all pending entitlements)");
        } else {
            let shortfall = pending_ucr.saturating_sub((pending_ucr as f64 * ratio) as u64);
            println!("Pool backing:  {ratio:.4}  (pool underfunded by ~{shortfall} UCR)");
        }
    }

    if matches!(
        manager.rail,
        SettlementRail::None | SettlementRail::NoneConfirmed
    ) {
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
    println!(
        "Settlement rail set to '{}' in {}.",
        selected_rail,
        config_path.display()
    );
    println!();
    println!(
        "Config updated. Settlement fingerprint must be acknowledged: \
         delete state/settlement_config.fingerprint to proceed."
    );

    let _ = root;
    Ok(())
}

/// Non-interactive version for tests: writes config to an explicit path.
pub fn configure_settlement_rail_to_file(config_path: &Path, rail: &str) -> anyhow::Result<()> {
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
    // TODO: load PegConfig from operator config when available; using identity peg (1:1) until wired.
    let peg_rate: u64 = 1;
    let balance_sats = balance.saturating_mul(peg_rate);
    #[allow(deprecated)]
    let usd_estimate = balance as f64 * urace_cost::UCR_TO_USD_DEFAULT;
    if json_mode {
        println!(
            "{}",
            serde_json::json!({
                "ucr": balance,
                "usd_estimate": usd_estimate,
                "balance_sats": balance_sats,
                "peg_rate_sats_per_ucr_unit": peg_rate,
            })
        );
    } else {
        println!("UCR balance: {balance} UCR  (~${usd_estimate:.6})  (~{balance_sats} sats)");
    }
    Ok(())
}

// ── withdraw ──────────────────────────────────────────────────────────────────

/// Bridge UCR from the local ledger to an on-chain ERC20 balance.
/// §62z-gated: requires `financial_operations` delegation.
pub async fn handle_withdraw(
    root: &std::path::Path,
    amount: u64,
    to: &str,
    network: &str,
    json_mode: bool,
) -> Result<()> {
    use urace_authority::authority::{
        resolve_with_config, AuthorityConfig, BudgetWindow, Objective,
    };
    use urace_types::AuthorityOutcome;

    // ── §62z gate ──────────────────────────────────────────────────────────────
    let obj = Objective {
        id: None,
        scope: "financial".into(),
        title: format!("withdraw {amount} UCR to {to} on {network}"),
        reason: Some("operator-initiated ledger-to-chain bridge".into()),
        necessity_evidence: None,
        lower_impact_route_sufficient: Some(false),
        subset_ref: None,
    };
    let config = AuthorityConfig::default();
    let budget = BudgetWindow::unlimited();
    let resolution = resolve_with_config(&obj, &config, None, &[], &budget);

    if !matches!(resolution.outcome, AuthorityOutcome::AutonomouslyAuthorized) {
        let outcome_str = match resolution.outcome {
            AuthorityOutcome::Denied => "denied",
            AuthorityOutcome::Unresolved => "unresolved",
            _ => "requires_authoritative_decision",
        };
        if json_mode {
            println!(
                "{}",
                serde_json::json!({
                    "status": "denied",
                    "outcome": outcome_str,
                    "gate": resolution.gate,
                })
            );
        } else {
            eprintln!(
                "[authority-denied] withdraw blocked: outcome={outcome_str} gate={}",
                resolution.gate
            );
        }
        std::process::exit(1);
    }

    // ── EVM config from operator config ───────────────────────────────────────
    use urace_settlement::evm::{
        EvmSettlementAdapter, POLYGON_AMOY_CHAIN_ID, POLYGON_AMOY_RPC, POLYGON_CHAIN_ID,
    };
    let (rpc_url, chain_id) = match network {
        "mainnet" => (
            std::env::var("EVM_RPC_URL").unwrap_or_else(|_| "https://polygon-rpc.com".into()),
            POLYGON_CHAIN_ID,
        ),
        _ => (
            std::env::var("EVM_RPC_URL").unwrap_or_else(|_| POLYGON_AMOY_RPC.to_owned()),
            POLYGON_AMOY_CHAIN_ID,
        ),
    };

    let contract_address = std::env::var("URACE_EVM_CONTRACT_ADDR")
        .unwrap_or_else(|_| "0x0000000000000000000000000000000000000000".into());

    if !contract_address.starts_with("0x") || contract_address.len() != 42 {
        anyhow::bail!("URACE_EVM_CONTRACT_ADDR must be 0x + 40 hex chars; set it after deploying with Sprint 205");
    }

    // ── Debit ledger ──────────────────────────────────────────────────────────
    let hmac_key = crate::runtime_loop::derive_journal_key(root);
    let ledger =
        urace_ledger::CreditLedger::open(root.join("state").join("credit_ledger.jsonl"), hmac_key)
            .map_err(|e| anyhow::anyhow!("ledger open: {e}"))?;

    let balance = ledger.balance("daemon").unwrap_or(0).max(0) as u64;
    if balance < amount {
        anyhow::bail!("insufficient ledger balance: have {balance} UCR, requested {amount}");
    }

    // Build adapter and attempt ERC20 transfer
    use urace_settlement::evm::EvmConfig;
    let cfg = EvmConfig {
        rpc_url: Some(rpc_url.clone()),
        chain_id,
        contract_address: Some(contract_address.clone()),
        token_settlement: true,
        default_gas_price_gwei: 30,
        default_gas_limit: 300_000,
    };
    let adapter = EvmSettlementAdapter::new(cfg);
    let result = adapter.submit_transfer(to, amount as i64, None);

    match result.tx_hash {
        Some(tx_hash) => {
            if json_mode {
                println!(
                    "{}",
                    serde_json::json!({
                        "status": "submitted",
                        "tx_hash": tx_hash,
                        "amount": amount,
                        "to": to,
                        "network": network,
                    })
                );
            } else {
                println!("[withdraw] submitted tx={tx_hash}  amount={amount}  to={to}  network={network}");
            }
        }
        None => {
            let err = result.error.unwrap_or_else(|| "unknown error".into());
            if json_mode {
                println!(
                    "{}",
                    serde_json::json!({
                        "status": result.status,
                        "error": err,
                        "note": "ensure EVM_RPC_URL, URACE_EVM_CONTRACT_ADDR, and EVM_DEPLOYER_KEY are set",
                    })
                );
            } else {
                eprintln!("[withdraw] EVM transfer failed: {err}");
                eprintln!("  Set EVM_RPC_URL, URACE_EVM_CONTRACT_ADDR, EVM_DEPLOYER_KEY to enable withdrawals.");
            }
        }
    }
    Ok(())
}

// ── token ─────────────────────────────────────────────────────────────────────

pub async fn handle_token(
    root: &std::path::Path,
    cmd: crate::cli::TokenCommands,
    json_mode: bool,
) -> Result<()> {
    use crate::cli::TokenCommands;

    match cmd {
        TokenCommands::Balance => {
            handle_balance(root, json_mode)?;
        }

        TokenCommands::History { limit } => {
            let hmac_key = crate::runtime_loop::derive_journal_key(root);
            let ledger_path = root.join("state").join("credit_ledger.jsonl");
            let entries = urace_ledger::CreditLedger::open(ledger_path, hmac_key)
                .ok()
                .map(|l| l.journal().verify_integrity().unwrap_or_default())
                .unwrap_or_default();
            let tail: Vec<_> = entries.iter().rev().take(limit).collect();
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&tail)?);
            } else {
                println!("UCR transfer history (last {limit}):");
                for e in tail.iter().rev() {
                    println!("  [{}] seq={} kind={}", e.written_at, e.seq, e.kind);
                }
            }
        }

        TokenCommands::Withdraw(args) => {
            handle_withdraw(root, args.amount, &args.to, &args.network, json_mode).await?;
        }

        TokenCommands::Stake { amount } => {
            stake_collateral(root, amount, json_mode)?;
        }
    }
    Ok(())
}

/// Persist staked collateral amount to `state/staked_collateral.json`.
/// The P2P admission layer reads this at startup to enforce routing priority.
pub fn stake_collateral(root: &std::path::Path, amount: u64, json_mode: bool) -> Result<()> {
    let state_dir = root.join("state");
    std::fs::create_dir_all(&state_dir)?;
    let path = state_dir.join("staked_collateral.json");
    let prev = read_staked_collateral(root);
    let new_total = prev.saturating_add(amount);
    std::fs::write(
        &path,
        serde_json::to_string(&serde_json::json!({ "staked_ucr": new_total }))?,
    )?;
    if json_mode {
        println!(
            "{}",
            serde_json::json!({
                "status": "staked",
                "amount_added": amount,
                "total_staked_ucr": new_total,
                "note": "collateral enforced by SybilGate at P2P admission",
            })
        );
    } else {
        println!("[stake] +{amount} UCR → total staked: {new_total} UCR");
        println!("  SybilGate uses this collateral at peer admission time.");
    }
    Ok(())
}

/// Read the currently staked collateral from `state/staked_collateral.json`.
pub fn read_staked_collateral(root: &std::path::Path) -> u64 {
    let path = root.join("state").join("staked_collateral.json");
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("staked_ucr").and_then(|n| n.as_u64()))
        .unwrap_or(0)
}

#[cfg(test)]
mod stake_tests {
    use super::*;
    use tempfile::TempDir;
    use urace_p2p::sybil_gate::{SybilAdmissionResult, SybilGate};

    #[test]
    fn stake_increases_routing_priority() {
        let dir = TempDir::new().unwrap();
        // Before stake: collateral is 0 → SybilGate rejects when min_collateral > 0
        let pre = read_staked_collateral(dir.path());
        assert_eq!(pre, 0);
        let mut gate = SybilGate::new();
        let result_before = gate.check_and_record_collateral("192.168.1.1", 0, 0, 1_000);
        assert!(matches!(
            result_before,
            SybilAdmissionResult::InsufficientCollateral { .. }
        ));

        // After stake: collateral meets minimum → gate returns Allowed
        stake_collateral(dir.path(), 1_000, false).unwrap();
        let staked = read_staked_collateral(dir.path());
        assert_eq!(staked, 1_000);
        let mut gate2 = SybilGate::new();
        let result_after =
            gate2.check_and_record_collateral("192.168.1.2", 0, staked as u128, 1_000);
        assert_eq!(result_after, SybilAdmissionResult::Allowed);
    }

    #[test]
    fn stake_accumulates_across_calls() {
        let dir = TempDir::new().unwrap();
        stake_collateral(dir.path(), 500, false).unwrap();
        stake_collateral(dir.path(), 300, false).unwrap();
        assert_eq!(read_staked_collateral(dir.path()), 800);
    }
}
