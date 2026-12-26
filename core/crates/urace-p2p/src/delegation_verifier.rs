//! Verifies delegation credentials on inbound P2P application messages.
//!
//! Called from the message dispatch path before any application logic runs.
//! Fail-closed: any error — revoked credential, invalid signature, expired,
//! or stale epoch — rejects the message.

use ed25519_dalek::VerifyingKey;
use urace_authority::{DelegationCredential, DelegationError, RevocationRegistry};

/// Verifies delegation credentials on inbound P2P messages against a
/// `RevocationRegistry`. Clone-cheap: the registry is already `Arc`-backed.
#[derive(Clone)]
pub struct DelegationVerifier {
    revocation_registry: RevocationRegistry,
}

impl DelegationVerifier {
    pub fn new(registry: RevocationRegistry) -> Self {
        Self {
            revocation_registry: registry,
        }
    }

    /// Verify a delegation credential presented with an inbound message.
    ///
    /// Returns `Ok(())` iff all of the following hold:
    /// - the credential's `cid` is not in the revocation registry
    /// - the credential's issuer principal epoch (currently tracked at 0) is
    ///   still valid
    /// - the credential's signature verifies under `issuer_key` and the
    ///   credential has not expired
    pub fn verify_inbound_credential(
        &self,
        credential: &DelegationCredential,
        issuer_key: &VerifyingKey,
    ) -> Result<(), DelegationVerificationError> {
        if self.revocation_registry.is_revoked(&credential.cid) {
            return Err(DelegationVerificationError::Revoked);
        }
        if !self
            .revocation_registry
            .is_epoch_valid(&credential.iss, 0)
        {
            return Err(DelegationVerificationError::EpochInvalid);
        }
        credential
            .verify(issuer_key)
            .map_err(DelegationVerificationError::DelegationError)?;
        Ok(())
    }

    /// Revoke a credential by `cid` (called on governance revocation events).
    pub fn revoke(&self, cid: &str) {
        self.revocation_registry.revoke_credential(cid);
    }

    /// Bump a principal's epoch, invalidating all previously issued credentials.
    pub fn revoke_principal(&self, principal_id: &str) {
        self.revocation_registry
            .revoke_principal_epoch(principal_id);
    }
}

#[derive(Debug, PartialEq)]
pub enum DelegationVerificationError {
    Revoked,
    EpochInvalid,
    DelegationError(DelegationError),
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use rand::rngs::OsRng;
    use urace_authority::{CapabilityAttenuation, DelegationCredential, RevocationRegistry};

    fn make_credential(
        issuer: &SigningKey,
        subject: &SigningKey,
        ttl: u64,
    ) -> DelegationCredential {
        DelegationCredential::issue(
            issuer,
            &subject.verifying_key(),
            "*",
            vec![CapabilityAttenuation {
                with: "urace:product".to_owned(),
                can: vec!["read".to_owned()],
                caveats: vec![],
            }],
            None,
            ttl,
        )
        .expect("issue credential")
    }

    #[test]
    fn test_valid_credential_accepted() {
        let issuer = SigningKey::generate(&mut OsRng);
        let subject = SigningKey::generate(&mut OsRng);
        let cred = make_credential(&issuer, &subject, 3600);
        let verifier = DelegationVerifier::new(RevocationRegistry::new());
        assert!(verifier
            .verify_inbound_credential(&cred, &issuer.verifying_key())
            .is_ok());
    }

    #[test]
    fn test_revoked_credential_rejected() {
        let issuer = SigningKey::generate(&mut OsRng);
        let subject = SigningKey::generate(&mut OsRng);
        let cred = make_credential(&issuer, &subject, 3600);
        let verifier = DelegationVerifier::new(RevocationRegistry::new());
        verifier.revoke(&cred.cid);
        assert_eq!(
            verifier.verify_inbound_credential(&cred, &issuer.verifying_key()),
            Err(DelegationVerificationError::Revoked)
        );
    }

    #[test]
    fn test_expired_credential_rejected() {
        let issuer = SigningKey::generate(&mut OsRng);
        let subject = SigningKey::generate(&mut OsRng);
        let mut cred = make_credential(&issuer, &subject, 3600);
        // Force expiry and re-sign so signature stays valid but exp is past.
        cred.exp = 1;
        cred.sig = String::new();
        let payload = serde_json::to_vec(&cred).unwrap();
        cred.sig = hex::encode(issuer.sign(&payload).to_bytes());
        let verifier = DelegationVerifier::new(RevocationRegistry::new());
        assert!(verifier
            .verify_inbound_credential(&cred, &issuer.verifying_key())
            .is_err());
    }

    #[test]
    fn test_wrong_issuer_key_rejected() {
        let issuer = SigningKey::generate(&mut OsRng);
        let other = SigningKey::generate(&mut OsRng);
        let subject = SigningKey::generate(&mut OsRng);
        let cred = make_credential(&issuer, &subject, 3600);
        let verifier = DelegationVerifier::new(RevocationRegistry::new());
        assert!(verifier
            .verify_inbound_credential(&cred, &other.verifying_key())
            .is_err());
    }

    #[test]
    fn test_principal_epoch_revocation() {
        let issuer = SigningKey::generate(&mut OsRng);
        let subject = SigningKey::generate(&mut OsRng);
        let cred = make_credential(&issuer, &subject, 3600);
        let verifier = DelegationVerifier::new(RevocationRegistry::new());
        // The credential's `iss` field is the hex-encoded issuer pubkey, so
        // we revoke on the same principal id.
        verifier.revoke_principal(&cred.iss);
        assert_eq!(
            verifier.verify_inbound_credential(&cred, &issuer.verifying_key()),
            Err(DelegationVerificationError::EpochInvalid)
        );
    }
}
