//! in-toto attestation verification — checks DSSE envelope conforms to in-toto Link schema.

use serde::{Deserialize, Serialize};

pub const INTOTO_STATEMENT_TYPE: &str = "https://in-toto.io/Statement/v0.1";
pub const SLSA_PREDICATE_TYPE: &str = "https://slsa.dev/provenance/v1";
pub const SLSA_PROVENANCE_PREDICATE: &str = "https://slsa.dev/provenance/v1";

// ── Legacy verify_provenance (Wave 6) ────────────────────────────────────────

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
    envelope: &dsse::Envelope,
    verifying_key: &ed25519_dalek::VerifyingKey,
    expected_artifact_name: &str,
    expected_sha256: &str,
) -> Result<InTotoStatement, InTotoVerifyError> {
    // 1. Verify DSSE signature and decode payload via dsse crate
    let payload = crate::provenance::verify_dsse(envelope, verifying_key)
        .map_err(InTotoVerifyError::DsseVerificationFailed)?;

    // 2. Parse as in-toto statement
    let statement: InTotoStatement =
        serde_json::from_slice(&payload).map_err(|_| InTotoVerifyError::InvalidStatementType)?;

    if statement.statement_type != INTOTO_STATEMENT_TYPE {
        return Err(InTotoVerifyError::InvalidStatementType);
    }

    // 3. Find subject
    let subject = statement
        .subject
        .iter()
        .find(|s| s.name == expected_artifact_name)
        .ok_or(InTotoVerifyError::MissingSubject)?;

    // 4. Verify digest
    let got_sha256 = subject
        .digest
        .get("sha256")
        .ok_or(InTotoVerifyError::MissingDigest)?;
    if got_sha256 != expected_sha256 {
        return Err(InTotoVerifyError::TamperedArtifact {
            expected: expected_sha256.to_owned(),
            got: got_sha256.clone(),
        });
    }

    Ok(statement)
}

// ── Wave 10: verify_intoto_provenance (binary digest) ────────────────────────

#[derive(Debug, PartialEq)]
pub enum InTotoVerifyError2 {
    InvalidEnvelope(String),
    UnknownPredicateType(String),
    MissingSubject,
    TamperedArtifact { expected: [u8; 32], got: [u8; 32] },
}

/// Verify a DSSE envelope contains a valid in-toto statement and the artifact
/// digest matches the expected content digest.
pub fn verify_intoto_provenance(
    envelope: &dsse::Envelope,
    verifying_key: &ed25519_dalek::VerifyingKey,
    expected_digest: &[u8; 32],
) -> Result<(), InTotoVerifyError2> {
    // 1. Verify DSSE signature and get payload
    let payload = crate::provenance::verify_dsse(envelope, verifying_key)
        .map_err(InTotoVerifyError2::InvalidEnvelope)?;

    // 2. Parse JSON statement
    let stmt: serde_json::Value = serde_json::from_slice(&payload)
        .map_err(|e| InTotoVerifyError2::InvalidEnvelope(e.to_string()))?;

    // 3. Check predicateType
    let predicate_type = stmt["predicateType"].as_str().unwrap_or("");
    if predicate_type != SLSA_PROVENANCE_PREDICATE {
        return Err(InTotoVerifyError2::UnknownPredicateType(
            predicate_type.to_owned(),
        ));
    }

    // 4. Check subject digest
    let subjects = stmt["subject"]
        .as_array()
        .ok_or(InTotoVerifyError2::MissingSubject)?;
    if subjects.is_empty() {
        return Err(InTotoVerifyError2::MissingSubject);
    }

    // Extract first subject sha256 digest and compare
    if let Some(digest_hex) = subjects[0]["digest"]["sha256"].as_str() {
        let digest_bytes = hex::decode(digest_hex)
            .map_err(|e| InTotoVerifyError2::InvalidEnvelope(e.to_string()))?;
        if digest_bytes.len() != 32 {
            return Err(InTotoVerifyError2::InvalidEnvelope(
                "digest not 32 bytes".into(),
            ));
        }
        let mut got = [0u8; 32];
        got.copy_from_slice(&digest_bytes);
        if got != *expected_digest {
            return Err(InTotoVerifyError2::TamperedArtifact {
                expected: *expected_digest,
                got,
            });
        }
        Ok(())
    } else {
        Err(InTotoVerifyError2::MissingSubject)
    }
}

// ── Type alias so lib.rs can re-export under the spec name ───────────────────

/// Type alias exported as `InTotoVerifyError` from lib.rs for Wave 10 callers.
pub type InTotoProvVerifyError = InTotoVerifyError2;

// ── Tests ─────────────────────────────────────────────────────────────────────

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
        let env = crate::provenance::sign_dsse(&payload, "application/vnd.in-toto+json", &key);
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
        let env = crate::provenance::sign_dsse(&payload, "application/vnd.in-toto+json", &key);
        let result = verify_provenance(&env, &key.verifying_key(), "artifact", "wrong_hash");
        assert!(matches!(
            result,
            Err(InTotoVerifyError::TamperedArtifact { .. })
        ));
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
        let env = crate::provenance::sign_dsse(&payload, "application/vnd.in-toto+json", &key1);
        let result = verify_provenance(&env, &key2.verifying_key(), "a", "h");
        assert!(matches!(
            result,
            Err(InTotoVerifyError::DsseVerificationFailed(_))
        ));
    }

    // Wave 10 tests — verify_intoto_provenance

    fn make_key() -> ed25519_dalek::SigningKey {
        use rand::rngs::OsRng;
        ed25519_dalek::SigningKey::generate(&mut OsRng)
    }

    #[test]
    fn valid_provenance_accepts_matching_digest() {
        let key = make_key();
        let digest = [0xabu8; 32];
        let digest_hex = hex::encode(digest);

        let stmt = serde_json::json!({
            "type": INTOTO_STATEMENT_TYPE,
            "predicateType": SLSA_PROVENANCE_PREDICATE,
            "subject": [{"name": "artifact.wasm", "digest": {"sha256": digest_hex}}],
            "predicate": {"buildType": "urace/v1", "builder": {"id": "local"}}
        });
        let payload = serde_json::to_vec(&stmt).unwrap();
        let envelope = crate::provenance::sign_dsse(&payload, SLSA_PROVENANCE_PREDICATE, &key);

        let result = verify_intoto_provenance(&envelope, &key.verifying_key(), &digest);
        assert!(result.is_ok(), "valid provenance must pass: {result:?}");
    }

    #[test]
    fn tampered_digest_is_rejected() {
        let key = make_key();
        let real_digest = [0xabu8; 32];
        let tampered_digest = [0xcdu8; 32];
        let digest_hex = hex::encode(real_digest);

        let stmt = serde_json::json!({
            "type": INTOTO_STATEMENT_TYPE,
            "predicateType": SLSA_PROVENANCE_PREDICATE,
            "subject": [{"name": "artifact.wasm", "digest": {"sha256": digest_hex}}],
            "predicate": {}
        });
        let payload = serde_json::to_vec(&stmt).unwrap();
        let envelope = crate::provenance::sign_dsse(&payload, SLSA_PROVENANCE_PREDICATE, &key);

        let result = verify_intoto_provenance(&envelope, &key.verifying_key(), &tampered_digest);
        assert!(
            matches!(result, Err(InTotoVerifyError2::TamperedArtifact { .. })),
            "tampered digest must be rejected: {result:?}"
        );
    }

    #[test]
    fn wrong_predicate_type_is_rejected() {
        let key = make_key();
        let digest = [0x00u8; 32];
        let stmt = serde_json::json!({
            "predicateType": "https://unknown.example/v1",
            "subject": [{"name": "x", "digest": {"sha256": hex::encode(digest)}}],
            "predicate": {}
        });
        let payload = serde_json::to_vec(&stmt).unwrap();
        let envelope = crate::provenance::sign_dsse(&payload, "https://unknown.example/v1", &key);

        let result = verify_intoto_provenance(&envelope, &key.verifying_key(), &digest);
        assert!(matches!(
            result,
            Err(InTotoVerifyError2::UnknownPredicateType(_))
        ));
    }
}
