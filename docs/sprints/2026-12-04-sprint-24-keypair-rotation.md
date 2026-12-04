# URACE Sprint 24 — Operator Keypair Rotation

**Sprint start:** 2026-12-04
**Objective:** Complete the operator identity lifecycle started in Sprint 23. The operator keypair at `state/operator.key` currently has no rotation path — if an operator wants to roll the key they must delete the file and lose all prior token provenance. This sprint adds: (1) `urace governance rotate-keypair` that uses `urace_identity::build_migration_claim` to sign the new key with the old one (proving continuity), replaces `state/operator.key`, and appends a `MigrationClaim` record to `state/operator_migration.jsonl`; (2) `urace governance show-keypair` that prints the current public key hex and its file mtime as a proxy age.

---

## Context: What Sprint 23 Left Unfinished

| Gap | Location | Impact |
|---|---|---|
| No rotation path for `state/operator.key` | `cli_governance.rs` | Key must be deleted (losing provenance) or never rotated |
| Key identity opaque to operator | — | No CLI command to inspect which key is active |

`urace_identity::build_migration_claim(old_kp, old_key_id, new_key_id, timestamp_secs)` and `verify_migration(claim)` are already implemented in `urace-identity`. Key IDs for the operator key will be the first 16 hex chars of the public key bytes.

---

## Phase 1: `show-keypair` action

In `handle_governance`, add:

```rust
"show-keypair" => {
    let state_dir = root.join("state");
    let key_path = state_dir.join("operator.key");
    if !key_path.exists() {
        if json_mode {
            println!("{}", serde_json::json!({"status": "no_key", "note": "run issue-token to generate"}));
        } else {
            println!("No operator key found. Run `urace governance issue-token` to generate one.");
        }
        return Ok(());
    }
    let kp = load_or_generate_operator_keypair(&state_dir)?;
    let pubkey_hex = hex::encode(kp.public_key_bytes());
    let key_id = &pubkey_hex[..16];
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
        let age_str = age_secs.map(|s| format!("{}s", s)).unwrap_or_else(|| "unknown".into());
        println!("key_id:     {key_id}");
        println!("pubkey:     {pubkey_hex}");
        println!("age:        {age_str}");
    }
}
```

---

## Phase 2: `rotate-keypair` action

```rust
"rotate-keypair" => {
    let state_dir = root.join("state");
    let key_path = state_dir.join("operator.key");
    if !key_path.exists() {
        anyhow::bail!("no operator key to rotate — run `urace governance issue-token` first");
    }
    let old_kp = load_or_generate_operator_keypair(&state_dir)?;
    let old_pubkey_hex = hex::encode(old_kp.public_key_bytes());
    let old_key_id = old_pubkey_hex[..16].to_string();

    // Generate new keypair.
    let mut rng = rand::rngs::StdRng::from_entropy();
    let new_kp = urace_crypto::Keypair::generate(&mut rng);
    let new_pubkey_hex = hex::encode(new_kp.public_key_bytes());
    let new_key_id = new_pubkey_hex[..16].to_string();

    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    // Build signed migration claim.
    let claim = urace_identity::build_migration_claim(
        &old_kp, &old_key_id, &new_key_id, now_secs,
    );

    // Verify the claim before committing — fail fast on any signing bug.
    urace_identity::verify_migration(&claim)
        .map_err(|e| anyhow::anyhow!("migration claim failed self-check: {e}"))?;

    // Persist new key atomically.
    let new_seed = new_kp.to_seed();
    let new_hex = hex::encode(*new_seed);
    let tmp = key_path.with_extension("key.tmp");
    std::fs::write(&tmp, new_hex.as_bytes())?;
    std::fs::rename(&tmp, &key_path)?;

    // Append migration claim to audit log.
    let migration_log = state_dir.join("operator_migration.jsonl");
    let line = serde_json::to_string(&claim)? + "\n";
    use std::io::Write;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&migration_log)?
        .write_all(line.as_bytes())?;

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
```

**Why self-check before commit:** `verify_migration` runs the full verification path; if `build_migration_claim` ever has a signing bug, the rotation aborts before overwriting the key file.

---

## Phase 3: Update `GovernanceArgs` for new actions

Add `show-keypair` and `rotate-keypair` to the docstring for `action`:

```rust
/// Sub-action: issue-token | list-protected-paths | show-keypair | rotate-keypair
#[arg(default_value = "list-protected-paths")]
pub action: String,
```

---

## Phase 4: Tests

### 4.1 — `rotate_keypair_produces_valid_migration_claim`

```rust
#[tokio::test]
async fn rotate_keypair_produces_valid_migration_claim() {
    let dir = TempDir::new().unwrap();
    // Bootstrap: generate initial key via issue-token.
    handle_governance(dir.path(), &GovernanceArgs {
        action: "issue-token".into(),
        path: Some("intent".into()),
        ttl: 300,
    }, false).await.unwrap();

    let old_kp = load_or_generate_operator_keypair(&dir.path().join("state")).unwrap();
    let old_pub = old_kp.public_key_bytes();

    // Rotate.
    handle_governance(dir.path(), &GovernanceArgs {
        action: "rotate-keypair".into(),
        path: None,
        ttl: 300,
    }, false).await.unwrap();

    // New key must differ from old.
    let new_kp = load_or_generate_operator_keypair(&dir.path().join("state")).unwrap();
    assert_ne!(old_pub, new_kp.public_key_bytes(), "new key must differ from old");

    // Migration log must exist and contain a valid claim.
    let log_path = dir.path().join("state").join("operator_migration.jsonl");
    assert!(log_path.exists());
    let line = std::fs::read_to_string(&log_path).unwrap();
    let claim: urace_identity::MigrationClaim = serde_json::from_str(line.trim()).unwrap();
    urace_identity::verify_migration(&claim).expect("migration claim must verify");
}
```

### 4.2 — `show_keypair_prints_pubkey`

```rust
#[tokio::test]
async fn show_keypair_prints_pubkey() {
    let dir = TempDir::new().unwrap();
    handle_governance(dir.path(), &GovernanceArgs {
        action: "issue-token".into(),
        path: Some("intent".into()),
        ttl: 300,
    }, false).await.unwrap();

    // Should not error.
    handle_governance(dir.path(), &GovernanceArgs {
        action: "show-keypair".into(),
        path: None,
        ttl: 300,
    }, true).await.unwrap();
}
```

### 4.3 — `rotate_keypair_appends_to_existing_log`

```rust
#[tokio::test]
async fn rotate_keypair_appends_to_existing_log() {
    let dir = TempDir::new().unwrap();
    handle_governance(dir.path(), &GovernanceArgs {
        action: "issue-token".into(), path: Some("intent".into()), ttl: 300,
    }, false).await.unwrap();

    // Two rotations.
    for _ in 0..2 {
        handle_governance(dir.path(), &GovernanceArgs {
            action: "rotate-keypair".into(), path: None, ttl: 300,
        }, false).await.unwrap();
    }

    let log = std::fs::read_to_string(
        dir.path().join("state").join("operator_migration.jsonl")
    ).unwrap();
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines.len(), 2, "two rotations must produce two log entries");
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

## Definition of Done — Sprint 24

1. `urace governance show-keypair` prints key ID (first 16 hex chars of pubkey), full pubkey hex, and age.
2. `urace governance rotate-keypair` generates a new keypair, self-checks the migration claim via `verify_migration`, atomically replaces `state/operator.key`, and appends the `MigrationClaim` to `state/operator_migration.jsonl`.
3. Three new tests pass: `rotate_keypair_produces_valid_migration_claim`, `show_keypair_prints_pubkey`, `rotate_keypair_appends_to_existing_log`.
4. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 25

| Item | Reason |
|---|---|
| `IndependentValidator` attestation from second peer | Design not settled |
| Cold-reset path (`urace governance reset-keypair`) | Out of scope — delete `state/operator.key` manually |
| Cedar / OPA policy wiring | No policy corpus defined |

---

## Archive — Sprint 24 Completed

**Completed:** 2026-12-04  **Commit:** e768f8c

All 4 DoD criteria met. `rotate-keypair` generates a fresh Ed25519 keypair, self-checks the `MigrationClaim` via `verify_migration`, atomically replaces `state/operator.key`, and appends the signed claim to `state/operator_migration.jsonl`. `show-keypair` prints key ID, full pubkey hex, and file mtime age. 171 tests pass.
