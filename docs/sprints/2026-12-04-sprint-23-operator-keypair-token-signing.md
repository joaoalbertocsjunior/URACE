# URACE Sprint 23 — Persistent Operator Keypair + Ed25519 Token Signing

**Sprint start:** 2026-12-04
**Objective:** Close the unsigned-token gap from Sprint 22. `HumanOverrideToken` carries a `signature_hex` field and `GovernanceGuard::check_path()` has a fourth `operator_pubkey` parameter — but Sprint 22 left both wired to empty string / `None`. This sprint: (1) generates a persistent Ed25519 operator keypair at `state/operator.key` on first use; (2) signs tokens in `urace governance issue-token`; (3) loads the public key into `LoopContext` at startup and passes it to `check_path()`, enabling real signature verification.

---

## Context: What Sprint 22 Left Unfinished

| Gap | Location | Impact |
|---|---|---|
| `signature_hex: String::new()` in `issue-token` | `cli_governance.rs` | Tokens are unsigned; forged tokens with any path/expiry will pass |
| `operator_pubkey: None` in `dispatch_work` | `runtime_loop.rs` | Signature verification is entirely bypassed; `check_path` only checks expiry + path |

Keypair API (`urace-crypto`): `Keypair::generate(rng)`, `Keypair::from_seed(&[u8;32])`, `Keypair::to_seed() -> Zeroizing<[u8;32]>`, `Keypair::sign(msg) -> [u8;64]`, `Keypair::public_key_bytes() -> [u8;32]`. Seed is stored as lowercase hex in `state/operator.key` (covered by `state/*.key` gitignore).

---

## Phase 1: Operator keypair helpers in `cli_governance.rs`

### 1.1 — `load_or_generate_operator_keypair`

```rust
/// Load the operator Ed25519 keypair from `<state_dir>/operator.key` (hex seed).
/// Generates and persists a new keypair if the file does not exist.
fn load_or_generate_operator_keypair(state_dir: &std::path::Path) -> anyhow::Result<urace_crypto::Keypair> {
    use rand::SeedableRng;
    let key_path = state_dir.join("operator.key");
    if key_path.exists() {
        let hex = std::fs::read_to_string(&key_path)
            .map_err(|e| anyhow::anyhow!("reading operator.key: {e}"))?;
        let hex = hex.trim();
        let bytes = hex::decode(hex)
            .map_err(|e| anyhow::anyhow!("decoding operator.key hex: {e}"))?;
        let seed: [u8; 32] = bytes.try_into()
            .map_err(|_| anyhow::anyhow!("operator.key must be 32 bytes (64 hex chars)"))?;
        Ok(urace_crypto::Keypair::from_seed(&seed))
    } else {
        std::fs::create_dir_all(state_dir)?;
        let mut rng = rand::rngs::StdRng::from_entropy();
        let kp = urace_crypto::Keypair::generate(&mut rng);
        let seed = kp.to_seed();
        let hex = hex::encode(*seed);
        // Atomic write: tmp then rename.
        let tmp = key_path.with_extension("key.tmp");
        std::fs::write(&tmp, hex.as_bytes())?;
        std::fs::rename(&tmp, &key_path)?;
        Ok(kp)
    }
}
```

### 1.2 — Sign token in `handle_governance issue-token`

Replace `signature_hex: String::new()` with:

```rust
let state_dir = root.join("state");
let kp = load_or_generate_operator_keypair(&state_dir)?;
let msg = format!("{}|{}|{}|{}", token_id_str, path, now_secs, expires_at_secs);
let sig = kp.sign(msg.as_bytes());
let signature_hex = hex::encode(sig);
```

Where `token_id_str` is set before the token struct is constructed so it can be used in the message.

Full revised `issue-token` arm:

```rust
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
    // … write token_path as before …
}
```

---

## Phase 2: Load pubkey into `LoopContext`

### 2.1 — Add `operator_pubkey` field

In `LoopContext` struct:
```rust
/// Operator Ed25519 public key — used to verify HumanOverrideToken signatures.
/// `None` when no operator.key exists yet (new install).
pub operator_pubkey: Option<[u8; 32]>,
```

### 2.2 — Populate in `LoopContext::new()`

After `state_dir` is established:
```rust
let operator_pubkey: Option<[u8; 32]> = {
    let key_path = state_dir.join("operator.key");
    std::fs::read_to_string(&key_path).ok()
        .and_then(|s| hex::decode(s.trim()).ok())
        .and_then(|b| b.try_into().ok())
        .map(|seed: [u8; 32]| urace_crypto::Keypair::from_seed(&seed).public_key_bytes())
};
```

### 2.3 — Pass pubkey to `check_path` in `dispatch_work`

Replace:
```rust
if let Err(e) = GovernanceGuard::check_path(
    &capability,
    governance_token.as_ref(),
    now_dispatch_secs,
    None,
) {
```
with:
```rust
if let Err(e) = GovernanceGuard::check_path(
    &capability,
    governance_token.as_ref(),
    now_dispatch_secs,
    ctx.operator_pubkey.as_ref(),
) {
```

---

## Phase 3: Tests

### 3.1 — `operator_keypair_generates_and_reloads` (in `cli_governance.rs` tests)

```rust
#[test]
fn operator_keypair_generates_and_reloads() {
    let dir = TempDir::new().unwrap();
    let state_dir = dir.path().join("state");
    // First call: generates.
    let kp1 = load_or_generate_operator_keypair(&state_dir).unwrap();
    // Second call: reloads same key.
    let kp2 = load_or_generate_operator_keypair(&state_dir).unwrap();
    assert_eq!(kp1.public_key_bytes(), kp2.public_key_bytes(),
        "reloaded keypair must match generated one");
}
```

### 3.2 — `issue_token_signature_verifies` (in `cli_governance.rs` tests)

```rust
#[tokio::test]
async fn issue_token_signature_verifies() {
    let dir = TempDir::new().unwrap();
    let args = GovernanceArgs {
        action: "issue-token".into(),
        path: Some("intent".into()),
        ttl: 600,
    };
    handle_governance(dir.path(), &args, false).await.unwrap();

    let raw = std::fs::read_to_string(
        dir.path().join("state").join("governance_token.json")
    ).unwrap();
    let token: urace_authority::HumanOverrideToken = serde_json::from_str(&raw).unwrap();

    // Verify the signature independently.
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
```

### 3.3 — `dispatch_uses_operator_pubkey` (in `runtime_loop.rs` tests)

```rust
#[test]
fn governance_check_path_with_signed_token() {
    use urace_authority::{GovernanceGuard, HumanOverrideToken};
    use rand::SeedableRng;

    let mut rng = rand::rngs::StdRng::seed_from_u64(1);
    let kp = urace_crypto::Keypair::generate(&mut rng);
    let pubkey = kp.public_key_bytes();
    let now = 1000u64;
    let token_id = "tok-1".to_string();
    let path = "intent";
    let issued = now;
    let expires = now + 300;
    let msg = format!("{}|{}|{}|{}", token_id, path, issued, expires);
    let sig = kp.sign(msg.as_bytes());

    let token = HumanOverrideToken {
        token_id,
        path: path.into(),
        issued_at_secs: issued,
        expires_at_secs: expires,
        signature_hex: hex::encode(sig),
    };

    // Valid sig + pubkey: must pass.
    assert!(GovernanceGuard::check_path(path, Some(&token), now + 1, Some(&pubkey)).is_ok());
    // Forged sig: different key's pubkey must fail.
    let mut rng2 = rand::rngs::StdRng::seed_from_u64(2);
    let other_pubkey = urace_crypto::Keypair::generate(&mut rng2).public_key_bytes();
    assert!(GovernanceGuard::check_path(path, Some(&token), now + 1, Some(&other_pubkey)).is_err());
}
```

---

## Phase 4: DoD Regression Pass

```sh
cd core
cargo test -p urace -- 2>&1 | grep -E "^running|^test result|FAILED"
cargo build 2>&1 | tail -3
```

---

## Definition of Done — Sprint 23

1. `load_or_generate_operator_keypair(state_dir)` generates + persists or reloads seed from `state/operator.key`.
2. `urace governance issue-token` produces a token with a valid Ed25519 `signature_hex`.
3. `LoopContext.operator_pubkey: Option<[u8;32]>` populated from `state/operator.key` at startup.
4. `dispatch_work` passes `ctx.operator_pubkey.as_ref()` to `check_path()`.
5. Three new tests pass: `operator_keypair_generates_and_reloads`, `issue_token_signature_verifies`, `governance_check_path_with_signed_token`.
6. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 24

| Item | Reason |
|---|---|
| `IndependentValidator` attestation from second peer | Design not settled |
| Keypair rotation / revocation CLI | Low priority until network is live |
| Cedar / OPA policy wiring | No policy corpus defined |

---

## Archive — Sprint 23 Completed

**Completed:** 2026-12-04  **Commit:** d8fdd8d

All 6 DoD criteria met. `load_or_generate_operator_keypair` persists Ed25519 seed to `state/operator.key`; `issue-token` produces real signatures; `LoopContext.operator_pubkey` loaded at startup and passed to `check_path()` — forged tokens now rejected. 168 tests pass.
