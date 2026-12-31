# urace-credential-broker

Peer of `urace-authority` (not above / below). Owns the resource (plaintext credential bytes under ChaCha20Poly1305 seal, Argon2id-derived master key); authority owns the policy decision. The broker is a PEP — it never decides, it enforces.

## Role

- At-rest encrypted credential store (ChaCha20Poly1305).
- Argon2id passphrase KDF → 32-byte `MasterKey` (zeroized in memory).
- Authority-gated lease / revoke / rotate / ingest.
- HMAC-chained audit for every state transition.
- Declarative hooks (never fn pointers or operator scripts) via `HookSpec` + `HookDispatcher` trait.
- Credential detector for freeform-prompt intake: redacts + fingerprints OpenAI / Anthropic / AWS / GitHub / Bearer / PEM / JWT / Slack / high-entropy-hex spans.

## Entry points

- `src/lib.rs` — module declarations + re-exports.
- `src/broker.rs` — `CredentialBroker` public API (`ingest`, `lease`, `revoke`, `rotate`, `register_hook`, `install_policy`, `ingest_from_intake`).
- `src/bootstrap.rs` — `derive_master_key` + `SealedRoot` persistence shell.
- `src/detector.rs` — regex-based credential detector; `scan` + `redact` (deterministic).
- `src/audit.rs` — `HmacChainedAuditSink` with `verify()` replay.
- `src/hook.rs` — `HookSpec` + `HookDispatcher` trait + `NullHookDispatcher` for tests.
- `src/policy.rs` — `PolicyRegistry` (fail-closed on missing entry).
- `src/store.rs` — `EncryptedStore` (BTreeMap for deterministic iteration).
- `src/errors.rs` — `BrokerError` thiserror enum.

## Local commands

```sh
cd core
cargo check -p urace-credential-broker -j1
cargo clippy -p urace-credential-broker --all-targets -j1 -- -D warnings
cargo test --lib -p urace-credential-broker -j1
cargo clean -p urace-credential-broker   # after chain finishes
```

## Owned invariants

- **Fail-closed policy:** missing `PolicyRegistry` entry → `BrokerError::PolicyMissing`, never a silent pass-through.
- **Authority gate first:** every public API runs `require_allow(decision)` before touching store / policy. `Allow` + `AllowBounded` pass; `Deny` + `Escalate` reject with `AuthorityDenied`.
- **Plaintext never leaves zeroize guards:** `Lease.plaintext: Zeroizing<Vec<u8>>`, `MasterKey.0: Zeroizing<[u8;32]>`; `Debug` impls redact.
- **Audit journal:** every lease / revoke / rotate / ingest / policy-update emits one HMAC-chained `AuditEvent`. Replay must be byte-identical (`HmacChainedAuditSink::verify()`).
- **Hook URLs must be `https://`:** `HookSpec::validate()` rejects any non-TLS URL. Governance-signed allowlist is layered on by the consumer runtime.
- **Rate limiting per epoch:** `enforce_rate(cred_id, epoch, policy.lease_rate_limit_per_epoch)`; `0` = unlimited.
- **Intake replay dedup:** `(prompt_hash_hex, fingerprint_hex)` seen before → `BrokerError::IngestReplay`.
- **Determinism:** `BTreeMap` / `BTreeSet` for every container; `ids()` yields sorted keys. No `HashMap` on canonical paths.
- **Serialization versioned:** `EncryptedRecord`, `HookSpec`, `SealedRoot`, `CredentialPolicy` all carry `version: u32`.

## Pitfalls

- Argon2id `m_cost` default is 64 MiB — on this 5.3 GB host, do not run multiple derivations in parallel; tests use `m_cost: 8192` deliberately.
- `bootstrap()` must be called before any `ingest` / `lease` / `rotate` — missing master key returns `NotBootstrapped`.
- `rotate` and `revoke` require the cred_id's policy to still be installed; dropping the policy first produces `PolicyMissing`, not `NotFound`.
- Networked hook dispatch is NOT wired by this crate — consumers implement `HookDispatcher` with real HTTP + mTLS; the shipped `NullHookDispatcher` only counts fires.
- Shamir M-of-N operator-share recovery is planned for Phase 7, not yet implemented.
