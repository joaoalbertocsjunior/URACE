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
        let sig_bytes =
            hex::decode(&self.signature).map_err(|_| FederationError::SignatureInvalid)?;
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
    /// CHAIN-3: the grant's issuing federation is not in the trust registry.
    UnknownFederation,
    /// CHAIN-3: the grant's signing key does not match the registered authority key.
    KeyMismatch,
}

// ---------------------------------------------------------------------------
// CHAIN-3 Wave 11: FederationTrustRegistry
// ---------------------------------------------------------------------------

/// Registry of known federations. Grants are verified against registered authority keys.
#[derive(Debug, Default)]
pub struct FederationTrustRegistry {
    federations: std::collections::HashMap<String, FederationIdentity>,
}

impl FederationTrustRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a known federation so its grants can later be verified.
    pub fn register_federation(&mut self, identity: FederationIdentity) {
        self.federations
            .insert(identity.federation_id.clone(), identity);
    }

    /// Verify a cross-federation grant:
    /// 1. Issuing federation must be registered.
    /// 2. The registered authority key must match the key used to sign the grant.
    /// 3. The grant must not be expired (checked against `now_ms`).
    /// 4. The Ed25519 signature must be valid.
    pub fn verify_cross_federation_grant(
        &self,
        grant: &CrossFederationGrant,
        now_ms: u64,
    ) -> Result<(), FederationError> {
        // 1. federation must be registered
        let registered = self
            .federations
            .get(&grant.issuing_federation)
            .ok_or(FederationError::UnknownFederation)?;

        // 2. check not expired
        if now_ms > grant.expiration_ms {
            return Err(FederationError::Expired);
        }

        // 3. verify signature — reuse CrossFederationGrant::verify which also checks key match
        //    If the registered key differs from what signed the grant, verify returns
        //    SignatureInvalid; we map that to KeyMismatch for the registry-level API.
        grant.verify(registered, now_ms).map_err(|e| match e {
            FederationError::SignatureInvalid => FederationError::KeyMismatch,
            other => other,
        })
    }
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

    // -----------------------------------------------------------------------
    // CHAIN-3 Wave 11: FederationTrustRegistry
    // -----------------------------------------------------------------------

    fn make_registry_with(key: &SigningKey) -> (FederationTrustRegistry, FederationIdentity) {
        let fed = make_federation(key);
        let mut registry = FederationTrustRegistry::new();
        registry.register_federation(fed.clone());
        (registry, fed)
    }

    fn issue_grant(
        fed: &FederationIdentity,
        key: &SigningKey,
        ttl_ms: u64,
    ) -> CrossFederationGrant {
        let key_b = SigningKey::generate(&mut OsRng);
        let recipient_pubkey = hex::encode(key_b.verifying_key().to_bytes());
        CrossFederationGrant::issue(
            &fed.federation_id,
            "fed-b",
            &recipient_pubkey,
            vec!["read".to_owned()],
            ttl_ms,
            key,
        )
    }

    #[test]
    fn test_registry_valid_grant_passes() {
        let key = SigningKey::generate(&mut OsRng);
        let (registry, fed) = make_registry_with(&key);
        let grant = issue_grant(&fed, &key, 60_000);
        assert!(registry
            .verify_cross_federation_grant(&grant, now_ms())
            .is_ok());
    }

    #[test]
    fn test_registry_unknown_federation_fails() {
        let key = SigningKey::generate(&mut OsRng);
        let fed = make_federation(&key);
        // do NOT register — registry is empty
        let registry = FederationTrustRegistry::new();
        let grant = issue_grant(&fed, &key, 60_000);
        assert_eq!(
            registry.verify_cross_federation_grant(&grant, now_ms()),
            Err(FederationError::UnknownFederation)
        );
    }

    #[test]
    fn test_registry_tampered_signature_fails() {
        let key = SigningKey::generate(&mut OsRng);
        let (registry, fed) = make_registry_with(&key);
        let mut grant = issue_grant(&fed, &key, 60_000);
        // corrupt signature
        let mut sig_bytes = hex::decode(&grant.signature).unwrap();
        sig_bytes[0] ^= 0xff;
        grant.signature = hex::encode(sig_bytes);
        assert_eq!(
            registry.verify_cross_federation_grant(&grant, now_ms()),
            Err(FederationError::KeyMismatch)
        );
    }

    #[test]
    fn test_registry_expired_grant_fails() {
        let key = SigningKey::generate(&mut OsRng);
        let (registry, fed) = make_registry_with(&key);
        let grant = issue_grant(&fed, &key, 0);
        let future = grant.expiration_ms + 1;
        assert_eq!(
            registry.verify_cross_federation_grant(&grant, future),
            Err(FederationError::Expired)
        );
    }
}
