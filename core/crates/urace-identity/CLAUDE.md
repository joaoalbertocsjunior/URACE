# urace-identity

## Role
Identity and key management: key lifecycle, mesh identity, session DEK, Shamir delivery, crypto wallet, HSM/TPM wrappers, EVM keypair, multisig, key ceremony, identity continuity.

## Entry points
- src/lib.rs — module exports.
- src/key_lifecycle.rs, src/key_ceremony.rs — key creation and rotation.
- src/mesh_identity.rs, src/identity_continuity.rs — peer identity continuity across rotations.
- src/session_dek.rs, src/shamir_delivery.rs — session key encryption and delivery.
- src/crypto_wallet.rs, src/evm_keypair.rs, src/multisig.rs — wallets and multisig.
- src/hsm.rs, src/tpm.rs — hardware-backed key stores.

## Local commands
cd core && cargo build -p urace-identity -j1
cd core && cargo test --lib -p urace-identity -j1

## Pitfalls
- Secret material uses zeroize; never clone key bytes into a Vec you drop without zeroizing.
- HSM/TPM paths are feature-gated stubs by default — verify backend is wired before trusting attestation.
- Mesh identity continuity requires old-to-new signature chain; never issue a new identity without it.
