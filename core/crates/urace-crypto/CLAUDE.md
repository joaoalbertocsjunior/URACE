# urace-crypto

## Role
Cryptographic primitives: GF(256)/0x11D arithmetic, Shamir (legacy), HMAC-SHA256 signing, Ed25519, AES-256-GCM, PQ migration plan/phases.

## Entry points
- src/lib.rs — re-exports.
- src/hmac_signing.rs — sign/verify, SignedRecord, SigningError (used across ledger chain).
- src/ed25519.rs — Keypair, ed25519_verify.
- src/aes_gcm.rs — EncryptingKey, encrypt/decrypt, MAX_ENCRYPTIONS_PER_KEY.
- src/gf256.rs — GF(256) arithmetic.
- src/shamir.rs — retained GF(256) Shamir library (no longer used for feature-ownership; superseded by urace-artifacts encrypted store).
- src/pq_migration.rs — KeyAlgorithm, MigrationPhase, FleetMigrationSummary.

## Local commands
cd core && cargo build -p urace-crypto -j1
cd core && cargo test --lib -p urace-crypto -j1

## Pitfalls
- Do not use shamir.rs for new feature-ownership code — use urace-artifacts::encrypted_store (ChaCha20Poly1305).
- Respect MAX_ENCRYPTIONS_PER_KEY; rotate AES-GCM keys before exhaustion to avoid nonce reuse.
- Zeroize all key material; do not log key bytes even in debug.
