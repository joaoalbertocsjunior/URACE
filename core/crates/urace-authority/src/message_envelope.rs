use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

pub const MAX_ENVELOPE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageEnvelope {
    pub protocol_version: String,
    pub message_id: String,
    pub message_type: String,
    pub sender_identity: String, // Ed25519 pubkey hex
    pub audience: String,
    pub product_id: String,
    pub authority_ref: String,
    pub delegation_ref: String,
    pub timestamp_ms: u64,
    pub expiration_ms: u64,
    pub nonce: String,          // 16-byte hex
    pub payload_digest: String, // SHA-256 hex
    pub signature: String,      // Ed25519 hex, empty during signing
    #[serde(with = "serde_bytes")]
    pub payload: Vec<u8>,
}

impl MessageEnvelope {
    pub fn sign(
        message_type: &str,
        audience: &str,
        payload: Vec<u8>,
        signing_key: &SigningKey,
        ttl_ms: u64,
    ) -> Self {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let payload_digest = hex::encode(sha2::Sha256::digest(&payload));
        let mut env = MessageEnvelope {
            protocol_version: "urace/1.0".to_owned(),
            message_id: Uuid::now_v7().to_string(),
            message_type: message_type.to_owned(),
            sender_identity: hex::encode(signing_key.verifying_key().as_bytes()),
            audience: audience.to_owned(),
            product_id: String::new(),
            authority_ref: String::new(),
            delegation_ref: String::new(),
            timestamp_ms: now_ms,
            expiration_ms: now_ms + ttl_ms,
            nonce: hex::encode(Uuid::now_v7().as_bytes()),
            payload_digest,
            signature: String::new(),
            payload,
        };
        let signing_bytes = serde_json::to_vec(&env).unwrap_or_default();
        let sig: Signature = signing_key.sign(&signing_bytes);
        env.signature = hex::encode(sig.to_bytes());
        env
    }

    pub fn verify(&self) -> Result<(), EnvelopeError> {
        if self.payload.len() > MAX_ENVELOPE_BYTES {
            return Err(EnvelopeError::TooLarge);
        }
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        if now_ms > self.expiration_ms {
            return Err(EnvelopeError::Expired);
        }
        let computed = hex::encode(sha2::Sha256::digest(&self.payload));
        if computed != self.payload_digest {
            return Err(EnvelopeError::DigestMismatch);
        }
        let pubkey_bytes =
            hex::decode(&self.sender_identity).map_err(|_| EnvelopeError::InvalidPublicKey)?;
        let pubkey_arr: [u8; 32] = pubkey_bytes
            .try_into()
            .map_err(|_| EnvelopeError::InvalidPublicKey)?;
        let vk =
            VerifyingKey::from_bytes(&pubkey_arr).map_err(|_| EnvelopeError::InvalidPublicKey)?;
        let sig_bytes =
            hex::decode(&self.signature).map_err(|_| EnvelopeError::InvalidSignature)?;
        let sig_arr: [u8; 64] = sig_bytes
            .try_into()
            .map_err(|_| EnvelopeError::InvalidSignature)?;
        let sig = Signature::from_bytes(&sig_arr);
        // Build canonical bytes (signature field empty)
        let mut copy = self.clone();
        copy.signature = String::new();
        let canonical = serde_json::to_vec(&copy).unwrap_or_default();
        vk.verify(&canonical, &sig)
            .map_err(|_| EnvelopeError::SignatureInvalid)
    }
}

#[derive(Debug, PartialEq)]
pub enum EnvelopeError {
    TooLarge,
    Expired,
    DigestMismatch,
    InvalidPublicKey,
    InvalidSignature,
    SignatureInvalid,
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;
    use rand::rngs::OsRng;

    fn key() -> SigningKey {
        SigningKey::generate(&mut OsRng)
    }

    #[test]
    fn test_roundtrip() {
        let k = key();
        let e = MessageEnvelope::sign("BftVote", "*", b"hello".to_vec(), &k, 60_000);
        assert!(e.verify().is_ok());
    }
    #[test]
    fn test_tampered_payload() {
        let k = key();
        let mut e = MessageEnvelope::sign("T", "*", b"hello".to_vec(), &k, 60_000);
        e.payload = b"evil".to_vec();
        assert_eq!(e.verify(), Err(EnvelopeError::DigestMismatch));
    }
    #[test]
    fn test_tampered_signature() {
        let k = key();
        let mut e = MessageEnvelope::sign("T", "*", b"hello".to_vec(), &k, 60_000);
        e.signature = "aa".repeat(32);
        assert!(matches!(
            e.verify(),
            Err(EnvelopeError::SignatureInvalid) | Err(EnvelopeError::InvalidSignature)
        ));
    }
    #[test]
    fn test_expired() {
        let k = key();
        let mut e = MessageEnvelope::sign("T", "*", b"hello".to_vec(), &k, 60_000);
        e.expiration_ms = 1;
        // recompute digest so it doesn't fail on digest check
        e.payload_digest = hex::encode(sha2::Sha256::digest(&e.payload));
        // re-sign
        let mut copy = e.clone();
        copy.signature = String::new();
        let sig: Signature = k.sign(&serde_json::to_vec(&copy).unwrap());
        e.signature = hex::encode(sig.to_bytes());
        assert_eq!(e.verify(), Err(EnvelopeError::Expired));
    }
    #[test]
    fn test_message_id_uuid_v7() {
        let k = key();
        let e = MessageEnvelope::sign("T", "*", b"".to_vec(), &k, 60_000);
        assert_eq!(&e.message_id[14..15], "7");
    }
}
