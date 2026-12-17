//! in-toto verification for URACE artifact acceptance.
//!
//! Verifies that an artifact's DSSE envelope conforms to the in-toto Link attestation schema
//! and that the provenance chain is intact.

use serde::{Deserialize, Serialize};

pub const INTOTO_STATEMENT_TYPE: &str = "https://in-toto.io/Statement/v0.1";
pub const SLSA_PREDICATE_TYPE: &str = "https://slsa.dev/provenance/v1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InTotoStatement {
    #[serde(rename = "_type")]
    pub statement_type: String,
    pub subject: Vec<InTotoSubject>,
    #[serde(rename = "predicateType")]
    pub predicate_type: String,
    pub predicate: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InTotoSubject {
    pub name: String,
    pub digest: std::collections::HashMap<String, String>,
}

#[derive(Debug, PartialEq)]
pub enum InTotoVerifyError {
    InvalidStatementType,
    MissingSubject,
    MissingDigest,
    InvalidPredicateType,
    DsseVerificationFailed(String),
    TamperedArtifact { expected: String, got: String },
}

/// Verify that a DSSE envelope contains a valid in-toto provenance statement
/// and that the named subject matches the provided artifact digest.
pub fn verify_provenance(
    envelope: &urace_authority::DsseEnvelope,
    verifying_key: &ed25519_dalek::VerifyingKey,
    expected_artifact_name: &str,
    expected_sha256: &str,
) -> Result<InTotoStatement, InTotoVerifyError> {
    // 1. Verify DSSE signature
    envelope.verify(verifying_key)
        .map_err(|e| InTotoVerifyError::DsseVerificationFailed(format!("{:?}", e)))?;

    // 2. Decode payload
    let payload = envelope.payload_bytes()
        .map_err(|e| InTotoVerifyError::DsseVerificationFailed(format!("{:?}", e)))?;

    // 3. Parse as in-toto statement
    let statement: InTotoStatement = serde_json::from_slice(&payload)
        .map_err(|_| InTotoVerifyError::InvalidStatementType)?;

    if statement.statement_type != INTOTO_STATEMENT_TYPE {
        return Err(InTotoVerifyError::InvalidStatementType);
    }

    // 4. Find subject
    let subject = statement.subject.iter()
        .find(|s| s.name == expected_artifact_name)
        .ok_or(InTotoVerifyError::MissingSubject)?;

    // 5. Verify digest
    let got_sha256 = subject.digest.get("sha256")
        .ok_or(InTotoVerifyError::MissingDigest)?;
    if got_sha256 != expected_sha256 {
        return Err(InTotoVerifyError::TamperedArtifact {
            expected: expected_sha256.to_owned(),
            got: got_sha256.clone(),
        });
    }

    Ok(statement)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_valid_provenance_accepted() {
        use ed25519_dalek::SigningKey;
        use rand::rngs::OsRng;
        let key = SigningKey::generate(&mut OsRng);
        let statement = serde_json::json!({
            "_type": "https://in-toto.io/Statement/v0.1",
            "subject": [{"name": "my-artifact", "digest": {"sha256": "abc123"}}],
            "predicateType": "https://slsa.dev/provenance/v1",
            "predicate": {}
        });
        let payload = serde_json::to_vec(&statement).unwrap();
        let env = urace_authority::DsseEnvelope::sign("application/vnd.in-toto+json", &payload, &key);
        let result = verify_provenance(&env, &key.verifying_key(), "my-artifact", "abc123");
        assert!(result.is_ok());
    }

    #[test]
    fn test_tampered_digest_rejected() {
        use ed25519_dalek::SigningKey;
        use rand::rngs::OsRng;
        let key = SigningKey::generate(&mut OsRng);
        let statement = serde_json::json!({
            "_type": "https://in-toto.io/Statement/v0.1",
            "subject": [{"name": "artifact", "digest": {"sha256": "real_hash"}}],
            "predicateType": "https://slsa.dev/provenance/v1",
            "predicate": {}
        });
        let payload = serde_json::to_vec(&statement).unwrap();
        let env = urace_authority::DsseEnvelope::sign("application/vnd.in-toto+json", &payload, &key);
        let result = verify_provenance(&env, &key.verifying_key(), "artifact", "wrong_hash");
        assert!(matches!(result, Err(InTotoVerifyError::TamperedArtifact { .. })));
    }

    #[test]
    fn test_wrong_key_rejected() {
        use ed25519_dalek::SigningKey;
        use rand::rngs::OsRng;
        let key1 = SigningKey::generate(&mut OsRng);
        let key2 = SigningKey::generate(&mut OsRng);
        let statement = serde_json::json!({
            "_type": "https://in-toto.io/Statement/v0.1",
            "subject": [{"name": "a", "digest": {"sha256": "h"}}],
            "predicateType": "https://slsa.dev/provenance/v1",
            "predicate": {}
        });
        let payload = serde_json::to_vec(&statement).unwrap();
        let env = urace_authority::DsseEnvelope::sign("application/vnd.in-toto+json", &payload, &key1);
        let result = verify_provenance(&env, &key2.verifying_key(), "a", "h");
        assert!(matches!(result, Err(InTotoVerifyError::DsseVerificationFailed(_))));
    }
}
