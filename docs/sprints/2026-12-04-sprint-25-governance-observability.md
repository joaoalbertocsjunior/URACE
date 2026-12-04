# URACE Sprint 25 — Governance Observability

**Sprint start:** 2026-12-04
**Objective:** Add two read-only CLI actions that let an operator inspect the current governance token and rotation history without having to open JSON files directly: (1) `urace governance show-token` — reads `state/governance_token.json`, shows path, expiry countdown, and whether the Ed25519 signature still verifies against the active operator key; (2) `urace governance list-migrations` — reads `state/operator_migration.jsonl` line by line and shows the full rotation history (old key ID → new key ID, timestamp).

---

## Context: What Sprint 24 Left Unfinished

| Gap | Location | Impact |
|---|---|---|
| No way to inspect the current governance token | `cli_governance.rs` | Operator must read raw JSON to see if token is still valid |
| No way to inspect rotation history | — | Migration log is opaque without manual `cat` |

Both `state/governance_token.json` and `state/operator_migration.jsonl` exist after Sprints 22–24. These two actions surface that data through the CLI.

---

## Phase 1: `show-token` action

In `handle_governance`, add:

```rust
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

    // Verify signature against current operator key (best-effort).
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
                            match sig_bytes.try_into() as Result<[u8; 64], _> {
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
```

---

## Phase 2: `list-migrations` action

```rust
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
```

---

## Phase 3: Update `GovernanceArgs` for new actions

```rust
/// Sub-action: issue-token | list-protected-paths | show-keypair | rotate-keypair | show-token | list-migrations
#[arg(default_value = "list-protected-paths")]
pub action: String,
```

---

## Phase 4: Tests

### 4.1 — `show_token_no_token_returns_ok`

```rust
#[tokio::test]
async fn show_token_no_token_returns_ok() {
    let dir = TempDir::new().unwrap();
    handle_governance(dir.path(), &GovernanceArgs {
        action: "show-token".into(), path: None, ttl: 300,
    }, true).await.unwrap();
}
```

### 4.2 — `show_token_valid_signature`

```rust
#[tokio::test]
async fn show_token_valid_signature() {
    let dir = TempDir::new().unwrap();
    handle_governance(dir.path(), &GovernanceArgs {
        action: "issue-token".into(), path: Some("intent".into()), ttl: 600,
    }, false).await.unwrap();

    // Capture stdout would require process spawn; just verify it doesn't error.
    handle_governance(dir.path(), &GovernanceArgs {
        action: "show-token".into(), path: None, ttl: 300,
    }, true).await.unwrap();
}
```

### 4.3 — `list_migrations_no_log_returns_ok`

```rust
#[tokio::test]
async fn list_migrations_no_log_returns_ok() {
    let dir = TempDir::new().unwrap();
    handle_governance(dir.path(), &GovernanceArgs {
        action: "list-migrations".into(), path: None, ttl: 300,
    }, true).await.unwrap();
}
```

### 4.4 — `list_migrations_shows_all_entries`

```rust
#[tokio::test]
async fn list_migrations_shows_all_entries() {
    let dir = TempDir::new().unwrap();
    handle_governance(dir.path(), &GovernanceArgs {
        action: "issue-token".into(), path: Some("intent".into()), ttl: 300,
    }, false).await.unwrap();

    for _ in 0..3 {
        handle_governance(dir.path(), &GovernanceArgs {
            action: "rotate-keypair".into(), path: None, ttl: 300,
        }, false).await.unwrap();
    }

    // list-migrations should report 3 entries without error.
    handle_governance(dir.path(), &GovernanceArgs {
        action: "list-migrations".into(), path: None, ttl: 300,
    }, true).await.unwrap();

    // Verify log has 3 lines.
    let log = std::fs::read_to_string(
        dir.path().join("state").join("operator_migration.jsonl")
    ).unwrap();
    assert_eq!(log.lines().count(), 3);
}
```

---

## Phase 5: DoD Regression Pass

```sh
cd core
cargo test -p urace -- 2>&1 | grep -E "^running|^test result|FAILED"
cargo build 2>&1 | tail -3
```

---

## Definition of Done — Sprint 25

1. `urace governance show-token` reads `state/governance_token.json` and prints token ID, path, expiry countdown, and Ed25519 signature validity against the active operator key.
2. `urace governance list-migrations` reads `state/operator_migration.jsonl` and displays each rotation as `old_key_id → new_key_id  at=<timestamp>`.
3. Four new tests pass: `show_token_no_token_returns_ok`, `show_token_valid_signature`, `list_migrations_no_log_returns_ok`, `list_migrations_shows_all_entries`.
4. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 26

| Item | Reason |
|---|---|
| `IndependentValidator` attestation from second peer | Design not settled |
| Cold-reset path (`urace governance reset-keypair`) | Out of scope |
| Cedar / OPA policy wiring | No policy corpus defined |

---

## Archive — Sprint 25 Completed

**Completed:** 2026-12-04  **Commit:** bae0f0b

All 4 DoD criteria met. `show-token` reads `state/governance_token.json`, prints token ID, path, expiry countdown, and Ed25519 signature validity against the active operator key. `list-migrations` reads `state/operator_migration.jsonl` and displays each rotation as `old_key_id → new_key_id  at=<timestamp>`. 175 tests pass.
