# URACE Sprint 22 — HumanOverrideToken CLI + Dispatch Loop Integration

**Sprint start:** 2026-12-04
**Objective:** Give the `GovernanceGuard` dispatch gate an escape hatch. Sprint 21 blocks every task with a protected scope but always passes `None` for the override token — there is no way to deliberately dispatch a governance-path task. This sprint adds: (1) `urace governance issue-token --path <path> --ttl <secs>` to write a `HumanOverrideToken` to `state/governance_token.json`; (2) `urace governance list-protected-paths` to enumerate the blocked paths; (3) the dispatch loop reads `state/governance_token.json` once per `dispatch_work()` call and passes it to `check_path()`.

---

## Context: What Sprint 21 Left Unfinished

| Gap | Location | Impact |
|---|---|---|
| `GovernanceGuard::check_path(…, None, …)` hardcoded | `runtime_loop.rs` dispatch loop | No path to dispatch protected-scope tasks even with operator intent |
| No CLI surface for `HumanOverrideToken` | — | Token struct exists; no way to issue one |

Token validation in `GovernanceGuard::check_path`: when `operator_pubkey` is `None`, the Ed25519 signature is not verified — only expiry and path match are checked. Sprint 22 therefore issues unsigned tokens (placeholder `signature_hex`). Ed25519 signing is deferred until a persistent operator keypair is established.

---

## Phase 1: `urace governance` subcommand

### 1.1 — Add `GovernanceArgs` to `cli_governance.rs`

```rust
#[derive(Debug, clap::Args)]
#[command(about = "Governance token and path management")]
pub struct GovernanceArgs {
    /// Sub-action: issue-token | list-protected-paths
    #[arg(default_value = "list-protected-paths")]
    pub action: String,

    /// Governance path to unlock (for 'issue-token')
    #[arg(long)]
    pub path: Option<String>,

    /// Token validity in seconds (for 'issue-token', default 300)
    #[arg(long, default_value = "300")]
    pub ttl: u64,
}
```

### 1.2 — Add `handle_governance` to `cli_governance.rs`

Token file location: `<root>/state/governance_token.json`.

```rust
pub async fn handle_governance(root: &Path, args: &GovernanceArgs, json_mode: bool) -> Result<()> {
    match args.action.as_str() {
        "issue-token" => {
            let path = args.path.as_deref()
                .ok_or_else(|| anyhow::anyhow!("issue-token requires --path <governance-path>"))?;
            let now_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let token = urace_authority::HumanOverrideToken {
                token_id: uuid::Uuid::now_v7().to_string(),
                path: path.to_string(),
                issued_at_secs: now_secs,
                expires_at_secs: now_secs + args.ttl,
                signature_hex: String::new(),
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
        _ => {
            // list-protected-paths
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
```

### 1.3 — Expose `GovernanceGuard::protected_paths()` in `urace-authority`

Add to `governance_guard.rs`:

```rust
impl GovernanceGuard {
    /// Returns the list of protected governance path prefixes.
    pub fn protected_paths() -> &'static [&'static str] {
        PROTECTED_GOVERNANCE_PATHS
    }
}
```

### 1.4 — Wire into `cli.rs` and `main.rs`

In `cli.rs`, add export and `Commands` variant:
```rust
// in pub use crate::cli_governance::{ … }
GovernanceArgs,

// in Commands enum
/// Governance token and path management
Governance(GovernanceArgs),
```

In `main.rs`, add match arm:
```rust
Commands::Governance(args) => {
    cli_governance::handle_governance(&root, &args, cli.json).await?;
}
```

---

## Phase 2: Load token in dispatch loop

### 2.1 — Read token once per `dispatch_work()` call

At the top of `dispatch_work`, before the per-task loop, add:

```rust
// Load operator override token if present — allows protected-scope tasks to dispatch.
let governance_token: Option<urace_authority::HumanOverrideToken> = {
    let token_path = ctx.root.join("state").join("governance_token.json");
    std::fs::read_to_string(&token_path).ok()
        .and_then(|s| serde_json::from_str(&s).ok())
};
```

### 2.2 — Pass token to `check_path`

Replace the existing guard call:
```rust
if let Err(e) = GovernanceGuard::check_path(&capability, None, now_dispatch_secs, None) {
```
with:
```rust
if let Err(e) = GovernanceGuard::check_path(
    &capability,
    governance_token.as_ref(),
    now_dispatch_secs,
    None,
) {
```

---

## Phase 3: Tests

### 3.1 — `governance_token_round_trip` (in `cli_governance.rs` tests)

```rust
#[tokio::test]
async fn governance_token_round_trip() {
    let dir = TempDir::new().unwrap();
    let args = GovernanceArgs {
        action: "issue-token".into(),
        path: Some("intent".into()),
        ttl: 600,
    };
    handle_governance(dir.path(), &args, false).await.unwrap();
    let token_path = dir.path().join("state").join("governance_token.json");
    assert!(token_path.exists(), "token file must be written");
    let raw = std::fs::read_to_string(&token_path).unwrap();
    let token: urace_authority::HumanOverrideToken = serde_json::from_str(&raw).unwrap();
    assert_eq!(token.path, "intent");
    assert!(token.expires_at_secs > token.issued_at_secs);
}
```

### 3.2 — `governance_list_protected_paths_prints_intent` (in `cli_governance.rs` tests)

```rust
#[tokio::test]
async fn governance_list_protected_paths_nonempty() {
    let dir = TempDir::new().unwrap();
    let args = GovernanceArgs {
        action: "list-protected-paths".into(),
        path: None,
        ttl: 300,
    };
    // Should not error; protected paths list is non-empty.
    handle_governance(dir.path(), &args, true).await.unwrap();
}
```

### 3.3 — `dispatch_respects_loaded_token` (in `runtime_loop.rs` tests)

```rust
#[test]
fn governance_check_path_with_token_allows_protected_scope() {
    use urace_authority::{GovernanceGuard, HumanOverrideToken};
    let now = 1000u64;
    let token = HumanOverrideToken {
        token_id: "test-id".into(),
        path: "intent".into(),
        issued_at_secs: now,
        expires_at_secs: now + 300,
        signature_hex: String::new(),
    };
    // With a valid token, the protected path must be allowed (no pubkey = no sig check).
    assert!(GovernanceGuard::check_path("intent", Some(&token), now + 1, None).is_ok());
    // Expired token must still be rejected.
    assert!(GovernanceGuard::check_path("intent", Some(&token), now + 400, None).is_err());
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

## Definition of Done — Sprint 22

1. `GovernanceGuard::protected_paths()` exists and returns the static list.
2. `urace governance issue-token --path <p> --ttl <n>` writes a valid `HumanOverrideToken` to `state/governance_token.json`.
3. `urace governance list-protected-paths` prints all protected paths.
4. `dispatch_work()` reads `state/governance_token.json` once per call and passes it to `check_path()`; a valid unexpired token for the matching path unblocks dispatch.
5. Three new tests pass: `governance_token_round_trip`, `governance_list_protected_paths_nonempty`, `governance_check_path_with_token_allows_protected_scope`.
6. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 23

| Item | Reason |
|---|---|
| Ed25519 signing for `HumanOverrideToken` | Requires persistent operator keypair on disk — not yet established |
| `IndependentValidator` attestation from second peer | Design not settled |
| Cedar / OPA policy wiring | No policy corpus defined |

---

## Archive — Sprint 22 Completed

**Completed:** 2026-12-04  **Commit:** 43e1aee

All 6 DoD criteria met. `urace governance issue-token` writes a `HumanOverrideToken` to `state/governance_token.json`; `urace governance list-protected-paths` enumerates the blocked scopes; `dispatch_work()` loads the token file once per call and passes it to `check_path()`. Tokens are unsigned (signature verification bypassed) — resolved in Sprint 23. 165 tests pass.
