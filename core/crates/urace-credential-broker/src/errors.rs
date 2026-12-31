//! Typed broker errors. All failures are fail-closed — a missing policy entry
//! or an unknown credential is a `Denied`, never a silent pass-through.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum BrokerError {
    #[error("credential id not found: {0}")]
    NotFound(String),

    #[error("policy denies access for cred_id={cred_id} subject={subject}")]
    Denied { cred_id: String, subject: String },

    #[error("authority rejected: {0}")]
    AuthorityDenied(String),

    #[error("no policy registered for cred_id={0} — fail-closed")]
    PolicyMissing(String),

    #[error("master key not initialized — bootstrap required before use")]
    NotBootstrapped,

    #[error("seal/unseal failed — ciphertext corrupt or wrong key")]
    SealFailure,

    #[error("passphrase derivation failed: {0}")]
    KdfFailure(String),

    #[error("rotation cadence not reached for cred_id={0}")]
    RotationTooEarly(String),

    #[error("lease rate-limit exceeded for cred_id={cred_id} (epoch={epoch})")]
    RateLimited { cred_id: String, epoch: u64 },

    #[error("hook rejected: {0}")]
    HookError(String),

    #[error("intake credential ingest denied by policy")]
    IngestDenied,

    #[error("intake credential ingest replay — same (prompt_hash, span) seen before")]
    IngestReplay,

    #[error("ambient dependency unavailable: {0}")]
    Unavailable(String),

    #[error("serialization: {0}")]
    Serde(#[from] serde_json::Error),
}
