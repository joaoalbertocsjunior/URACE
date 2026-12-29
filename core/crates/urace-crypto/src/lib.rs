pub mod aes_gcm;
pub mod ed25519;
pub mod gf256;
pub mod hmac_signing;
pub mod pq_migration;
// Wave 6: SSS replaced by ChaCha20Poly1305 encrypted artifacts (urace-artifacts::encrypted_store).
// This module is retained as a low-level GF(256) library but is no longer used for
// feature-ownership enforcement.
pub mod shamir;

pub use aes_gcm::{
    decrypt as aes_decrypt, encrypt as aes_encrypt, EncryptingKey, MAX_ENCRYPTIONS_PER_KEY,
};
pub use ed25519::{verify as ed25519_verify, Keypair};
pub use gf256::GF;
pub use hmac_signing::{sign, verify, SignedRecord, SigningError};
// Retained for backward compatibility; new code must use urace-artifacts::encrypted_store.
pub use pq_migration::{
    fleet_summary, FleetMigrationSummary, KeyAlgorithm, MigrationPhase, PqMigrationError,
    PqMigrationPlan,
};
pub use shamir::{reconstruct, split, ShamirError, Share};
