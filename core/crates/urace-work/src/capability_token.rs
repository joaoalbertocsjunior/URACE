//! Signed Ed25519 CapabilityToken for gap-bridge authority verification.
//!
//! Prevents forgery of the authority reference used to dispatch gap-closing
//! executor tasks — a caller must hold a valid, unexpired, correctly-signed
//! token to submit a BridgeRequest.

use ed25519_dalek::{Signature, Verifier, VerifyingKey};

/// A signed authority token that must accompany every `BridgeRequest`.
///
/// The token covers `subject`, `resource`, `expires_at_unix`, and
/// `issuer_pubkey_hex` under an Ed25519 signature so that none of those
/// fields can be tampered with after issuance.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CapabilityToken {
    pub subject: String,
    pub resource: String,
    pub expires_at_unix: u64,
    pub issuer_pubkey_hex: String,
    /// Ed25519 signature (hex) over the canonical JSON of the first four fields.
    pub signature_hex: String,
}

impl CapabilityToken {
    /// Verify the token against the current wall-clock time.
    ///
    /// Returns `Err` if the token has expired or if the signature does not
    /// verify against `issuer_pubkey_hex`.
    pub fn verify(&self, now_unix: u64) -> Result<(), String> {
        if now_unix > self.expires_at_unix {
            return Err("capability token expired".into());
        }
        let pk_bytes = hex::decode(&self.issuer_pubkey_hex).map_err(|e| e.to_string())?;
        let pk_arr: [u8; 32] = pk_bytes
            .try_into()
            .map_err(|_| "bad pubkey length".to_string())?;
        let vk = VerifyingKey::from_bytes(&pk_arr).map_err(|e| e.to_string())?;
        let payload = serde_json::json!({
            "subject": self.subject,
            "resource": self.resource,
            "expires_at_unix": self.expires_at_unix,
            "issuer_pubkey_hex": self.issuer_pubkey_hex,
        });
        let payload_bytes = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
        let sig_bytes = hex::decode(&self.signature_hex).map_err(|e| e.to_string())?;
        let sig_arr: [u8; 64] = sig_bytes
            .try_into()
            .map_err(|_| "bad signature length".to_string())?;
        let sig = Signature::from_bytes(&sig_arr);
        vk.verify(&payload_bytes, &sig).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_request_rejects_expired_token() {
        let token = CapabilityToken {
            subject: "executor".into(),
            resource: "task:1".into(),
            expires_at_unix: 0, // already expired
            issuer_pubkey_hex: "a".repeat(64),
            signature_hex: "b".repeat(128),
        };
        assert!(token.verify(1_000_000).is_err());
    }

    #[test]
    fn bridge_request_rejects_wrong_signature() {
        // Generate two distinct keypairs; sign with one, embed pubkey from the other.
        use ed25519_dalek::{Signer, SigningKey};

        let mut rng_a = rand::thread_rng();
        let key_a = SigningKey::generate(&mut rng_a);
        let mut rng_b = rand::thread_rng();
        let key_b = SigningKey::generate(&mut rng_b);

        let pubkey_b_hex = hex::encode(key_b.verifying_key().as_bytes());

        let expires_at_unix: u64 = u64::MAX;
        let payload = serde_json::json!({
            "subject": "executor",
            "resource": "task:42",
            "expires_at_unix": expires_at_unix,
            "issuer_pubkey_hex": pubkey_b_hex,
        });
        let payload_bytes = serde_json::to_vec(&payload).unwrap();
        // Sign with key_a but embed key_b's pubkey → verification must fail.
        let sig_a = key_a.sign(&payload_bytes);
        let token = CapabilityToken {
            subject: "executor".into(),
            resource: "task:42".into(),
            expires_at_unix,
            issuer_pubkey_hex: pubkey_b_hex,
            signature_hex: hex::encode(sig_a.to_bytes()),
        };
        assert!(
            token.verify(0).is_err(),
            "wrong-key signature must be rejected"
        );
    }
}
