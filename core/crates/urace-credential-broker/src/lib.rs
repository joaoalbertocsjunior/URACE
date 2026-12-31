//! Credential broker — authority-gated, at-rest-encrypted credential store.
//!
//! # Role
//!
//! Peer of `urace-authority`, not above or below. Owns the resource (plaintext
//! credential bytes under ChaCha20Poly1305 seal, Argon2id-derived master key);
//! `urace-authority` owns the policy (every non-bootstrap access flows through
//! `AuthorizationPipeline::resolve()`). The broker is a PEP — it never decides,
//! it enforces.
//!
//! # Threat model
//!
//! - On-disk state is at-rest encrypted; losing the sealed file alone does not
//!   leak plaintext without the Argon2id passphrase (or the Shamir operator
//!   shares planned in Phase 7).
//! - In-memory plaintext is `zeroize::Zeroizing`-wrapped; `Debug` is redacted.
//! - Every lease / revoke / rotate / ingest emits an HMAC-chained audit event,
//!   so a compromised broker leaves tamper-evident fingerprints.
//! - Hooks are **declarative only** — no operator-supplied code runs inside the
//!   broker. Webhook URLs must be governance-approved and allowlisted.
//!
//! # Scope
//!
//! This crate is intentionally leaf-ish: it depends on `urace-authority` and
//! `urace-ledger`, nothing else runtime-heavy. Networked hook dispatch is wired
//! by consumers via the `HookDispatcher` trait.

#![forbid(unsafe_code)]

pub mod audit;
pub mod bootstrap;
pub mod broker;
pub mod detector;
pub mod errors;
pub mod hook;
pub mod policy;
pub mod store;

pub use audit::{AuditEvent, AuditSink, HmacChainedAuditSink};
pub use bootstrap::{derive_master_key, Argon2Params, MasterKey, SealedRoot};
pub use broker::{CredentialBroker, CredentialId, Lease, LeaseHandle};
pub use detector::{CredentialDetector, DetectedSpan, DetectorHit};
pub use errors::BrokerError;
pub use hook::{HookDispatcher, HookEvent, HookSpec, NullHookDispatcher};
pub use policy::{CredentialPolicy, PolicyRegistry};
pub use store::{EncryptedRecord, EncryptedStore};
