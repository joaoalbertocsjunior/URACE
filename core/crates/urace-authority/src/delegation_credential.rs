use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey, Signature};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DelegationCredential {
    pub iss: String,   // issuer pubkey hex
    pub sub: String,   // subject pubkey hex
    pub aud: String,   // audience
    pub exp: u64,      // Unix seconds
    pub nbf: u64,
    pub nonce: String,
    pub att: Vec<CapabilityAttenuation>,
    pub prf: Vec<String>,  // parent credential IDs
    pub cid: String,
    pub sig: String,   // Ed25519 hex, empty during signing
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityAttenuation {
    pub with: String,
    pub can: Vec<String>,
    pub caveats: Vec<serde_json::Value>,
}

impl DelegationCredential {
    pub fn issue(
        signing_key: &SigningKey,
        sub_vk: &VerifyingKey,
        audience: &str,
        capabilities: Vec<CapabilityAttenuation>,
        parent_creds: Vec<String>,
        ttl_seconds: u64,
    ) -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let mut cred = DelegationCredential {
            iss: hex::encode(signing_key.verifying_key().as_bytes()),
            sub: hex::encode(sub_vk.as_bytes()),
            aud: audience.to_owned(),
            exp: now + ttl_seconds,
            nbf: now,
            nonce: hex::encode(Uuid::now_v7().as_bytes()),
            att: capabilities,
            prf: parent_creds,
            cid: Uuid::now_v7().to_string(),
            sig: String::new(),
        };
        let payload = serde_json::to_vec(&cred).unwrap_or_default();
        let sig: Signature = signing_key.sign(&payload);
        cred.sig = hex::encode(sig.to_bytes());
        cred
    }

    pub fn verify(&self, issuer_key: &VerifyingKey) -> Result<(), DelegationError> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        if now > self.exp { return Err(DelegationError::Expired); }
        if self.nbf > 0 && now < self.nbf { return Err(DelegationError::NotYetValid); }
        if self.iss != hex::encode(issuer_key.as_bytes()) { return Err(DelegationError::IssuerMismatch); }
        let sig_bytes = hex::decode(&self.sig).map_err(|_| DelegationError::InvalidSignature)?;
        let arr: [u8; 64] = sig_bytes.try_into().map_err(|_| DelegationError::InvalidSignature)?;
        let sig = Signature::from_bytes(&arr);
        let mut copy = self.clone(); copy.sig = String::new();
        let payload = serde_json::to_vec(&copy).unwrap_or_default();
        issuer_key.verify(&payload, &sig).map_err(|_| DelegationError::SignatureInvalid)
    }

    /// AUTH-002: child capabilities ⊆ parent capabilities.
    pub fn check_attenuation(parent: &[CapabilityAttenuation], child: &[CapabilityAttenuation]) -> Result<(), DelegationError> {
        for cc in child {
            match parent.iter().find(|p| p.with == cc.with) {
                None => return Err(DelegationError::AttenuationViolation(format!("resource '{}' not in parent", cc.with))),
                Some(pc) => {
                    for action in &cc.can {
                        if !pc.can.contains(action) {
                            return Err(DelegationError::AttenuationViolation(format!("action '{}' not in parent for '{}'", action, cc.with)));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq)]
pub enum DelegationError {
    Expired, NotYetValid, IssuerMismatch, InvalidSignature, SignatureInvalid,
    AttenuationViolation(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;
    use rand::rngs::OsRng;

    fn rk() -> SigningKey { SigningKey::generate(&mut OsRng) }
    fn read_cap() -> CapabilityAttenuation { CapabilityAttenuation { with: "urace:product".into(), can: vec!["read".into()], caveats: vec![] } }
    fn write_cap() -> CapabilityAttenuation { CapabilityAttenuation { with: "urace:product".into(), can: vec!["read".into(), "write".into()], caveats: vec![] } }

    #[test] fn test_roundtrip() {
        let iss = rk(); let sub = rk();
        let c = DelegationCredential::issue(&iss, &sub.verifying_key(), "*", vec![read_cap()], vec![], 3600);
        assert!(c.verify(&iss.verifying_key()).is_ok());
    }
    #[test] fn test_wrong_key() {
        let iss = rk(); let sub = rk(); let other = rk();
        let c = DelegationCredential::issue(&iss, &sub.verifying_key(), "*", vec![], vec![], 3600);
        assert!(c.verify(&other.verifying_key()).is_err());
    }
    #[test] fn test_attenuation_subset_ok() {
        assert!(DelegationCredential::check_attenuation(&[write_cap()], &[read_cap()]).is_ok());
    }
    #[test] fn test_attenuation_exceeds_parent_rejected() {
        // AUTH-002
        assert!(DelegationCredential::check_attenuation(&[read_cap()], &[write_cap()]).is_err());
    }
    #[test] fn test_attenuation_new_resource_rejected() {
        let other = CapabilityAttenuation { with: "urace:artifact".into(), can: vec!["read".into()], caveats: vec![] };
        assert!(DelegationCredential::check_attenuation(&[read_cap()], &[other]).is_err());
    }
}
