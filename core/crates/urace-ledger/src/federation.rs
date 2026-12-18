//! Cross-federation authority grants: delegation from one federation that peers in another can verify.

use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};
use uuid::Uuid;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FederationIdentity {
    pub federation_id: String,
    pub authority_root_pubkey: String,
    pub known_peer_pubkeys: Vec<String>,
    pub created_at_ms: u64,
}

impl FederationIdentity {
    pub fn new(authority_root_pubkey: &str) -> Self {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        Self {
            federation_id: Uuid::now_v7().to_string(),
            authority_root_pubkey: authority_root_pubkey.to_owned(),
            known_peer_pubkeys: Vec::new(),
            created_at_ms: now_ms,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CrossFederationGrant {
    pub grant_id: String,
    pub issuing_federation: String,
    pub recipient_federation: String,
    pub recipient_pubkey: String,
    pub allowed_operations: Vec<String>,
    pub expiration_ms: u64,
    pub signature: String,
}

impl CrossFederationGrant {
    pub fn issue(
        fed_id: &str,
        recipient_fed: &str,
        recipient_pubkey: &str,
        ops: Vec<String>,
        ttl_ms: u64,
        signing_key: &SigningKey,
    ) -> Self {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let mut grant = Self {
            grant_id: Uuid::now_v7().to_string(),
            issuing_federation: fed_id.to_owned(),
            recipient_federation: recipient_fed.to_owned(),
            recipient_pubkey: recipient_pubkey.to_owned(),
            allowed_operations: ops,
            expiration_ms: now_ms + ttl_ms,
            signature: String::new(),
        };
        let canonical = grant.canonical_bytes();
        let sig: ed25519_dalek::Signature = signing_key.sign(&canonical);
        grant.signature = hex::encode(sig.to_bytes());
        grant
    }

    pub fn verify(
        &self,
        issuing_federation: &FederationIdentity,
        now_ms: u64,
    ) -> Result<(), FederationError> {
        if issuing_federation.federation_id != self.issuing_federation {
            return Err(FederationError::FederationMismatch);
        }
        if now_ms > self.expiration_ms {
            return Err(FederationError::Expired);
        }
        let pubkey_bytes = hex::decode(&issuing_federation.authority_root_pubkey)
            .map_err(|_| FederationError::SignatureInvalid)?;
        let pubkey_arr: [u8; 32] = pubkey_bytes
            .try_into()
            .map_err(|_| FederationError::SignatureInvalid)?;
        let verifying_key =
            VerifyingKey::from_bytes(&pubkey_arr).map_err(|_| FederationError::SignatureInvalid)?;
        let sig_bytes = hex::decode(&self.signature).map_err(|_| FederationError::SignatureInvalid)?;
        let sig_arr: [u8; 64] = sig_bytes
            .try_into()
            .map_err(|_| FederationError::SignatureInvalid)?;
        let sig = ed25519_dalek::Signature::from_bytes(&sig_arr);
        let canonical = self.canonical_bytes();
        verifying_key
            .verify(&canonical, &sig)
            .map_err(|_| FederationError::SignatureInvalid)
    }

    fn canonical_bytes(&self) -> Vec<u8> {
        let mut c = self.clone();
        c.signature = String::new();
        serde_json::to_vec(&c).unwrap_or_default()
    }
}

#[derive(Debug, PartialEq)]
pub enum FederationError {
    Expired,
    SignatureInvalid,
    FederationMismatch,
    RecipientMismatch,
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;
    use rand::rngs::OsRng;

    fn make_federation(key: &SigningKey) -> FederationIdentity {
        let pubkey_hex = hex::encode(key.verifying_key().to_bytes());
        FederationIdentity::new(&pubkey_hex)
    }

    fn now_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    }

    #[test]
    fn test_cross_federation_grant_roundtrip() {
        let key = SigningKey::generate(&mut OsRng);
        let fed_a = make_federation(&key);
        let key_b = SigningKey::generate(&mut OsRng);
        let recipient_pubkey = hex::encode(key_b.verifying_key().to_bytes());
        let grant = CrossFederationGrant::issue(
            &fed_a.federation_id,
            "fed-b",
            &recipient_pubkey,
            vec!["read".to_owned()],
            60_000,
            &key,
        );
        assert!(grant.verify(&fed_a, now_ms()).is_ok());
    }

    #[test]
    fn test_expired_grant_rejected() {
        let key = SigningKey::generate(&mut OsRng);
        let fed_a = make_federation(&key);
        let key_b = SigningKey::generate(&mut OsRng);
        let recipient_pubkey = hex::encode(key_b.verifying_key().to_bytes());
        // issue with ttl=0 so expiration_ms = now; then verify with now+1
        let grant = CrossFederationGrant::issue(
            &fed_a.federation_id,
            "fed-b",
            &recipient_pubkey,
            vec!["read".to_owned()],
            0,
            &key,
        );
        let future = grant.expiration_ms + 1;
        assert_eq!(grant.verify(&fed_a, future), Err(FederationError::Expired));
    }

    #[test]
    fn test_wrong_federation_key_rejected() {
        let key_a = SigningKey::generate(&mut OsRng);
        let key_wrong = SigningKey::generate(&mut OsRng);
        let fed_a = make_federation(&key_a);
        let mut fed_a_wrong = fed_a.clone();
        // same federation_id but wrong key
        fed_a_wrong.authority_root_pubkey = hex::encode(key_wrong.verifying_key().to_bytes());

        let key_b = SigningKey::generate(&mut OsRng);
        let recipient_pubkey = hex::encode(key_b.verifying_key().to_bytes());
        let grant = CrossFederationGrant::issue(
            &fed_a.federation_id,
            "fed-b",
            &recipient_pubkey,
            vec!["read".to_owned()],
            60_000,
            &key_a,
        );
        assert!(grant.verify(&fed_a_wrong, now_ms()).is_err());
    }

    #[test]
    fn test_federation_mismatch_rejected() {
        let key = SigningKey::generate(&mut OsRng);
        let fed_a = make_federation(&key);
        let mut fed_other = make_federation(&key);
        // different federation_id
        fed_other.federation_id = "completely-different-id".to_owned();

        let key_b = SigningKey::generate(&mut OsRng);
        let recipient_pubkey = hex::encode(key_b.verifying_key().to_bytes());
        let grant = CrossFederationGrant::issue(
            &fed_a.federation_id,
            "fed-b",
            &recipient_pubkey,
            vec!["read".to_owned()],
            60_000,
            &key,
        );
        assert_eq!(
            grant.verify(&fed_other, now_ms()),
            Err(FederationError::FederationMismatch)
        );
    }
}
