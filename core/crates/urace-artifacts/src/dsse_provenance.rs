//! DSSE/in-toto provenance attestations for URACE artifacts.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// in-toto style provenance statement wrapped in DSSE.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProvenanceStatement {
    /// Subject: artifacts being attested.
    pub subject: Vec<ProvenanceSubject>,
    /// Predicate type URI.
    pub predicate_type: String,
    /// Predicate payload.
    pub predicate: ProvenancePredicate,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProvenanceSubject {
    pub name: String,
    /// Digest map, e.g. `{"sha256": "<hex>"}`.
    pub digest: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProvenancePredicate {
    pub builder: BuilderInfo,
    pub build_type: String,
    pub invocation: InvocationInfo,
    pub materials: Vec<MaterialInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct BuilderInfo {
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct InvocationInfo {
    pub config_source: String,
    pub parameters: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct MaterialInfo {
    pub uri: String,
    pub digest: HashMap<String, String>,
}

impl ProvenanceStatement {
    pub fn new_slsa(subject_name: &str, subject_sha256: &str, builder_id: &str) -> Self {
        Self {
            subject: vec![ProvenanceSubject {
                name: subject_name.to_owned(),
                digest: [("sha256".to_owned(), subject_sha256.to_owned())].into(),
            }],
            predicate_type: "https://slsa.dev/provenance/v1".to_owned(),
            predicate: ProvenancePredicate {
                builder: BuilderInfo {
                    id: builder_id.to_owned(),
                },
                build_type: "https://urace.dev/build/v1".to_owned(),
                invocation: InvocationInfo::default(),
                materials: vec![],
            },
        }
    }

    /// Sign this statement as a DSSE envelope.
    pub fn sign_as_dsse(
        &self,
        signing_key: &ed25519_dalek::SigningKey,
    ) -> Result<dsse::Envelope, String> {
        let payload = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        Ok(crate::provenance::sign_dsse(
            &payload,
            "application/vnd.in-toto+json",
            signing_key,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;
    use rand::rngs::OsRng;

    #[test]
    fn test_provenance_statement_roundtrip() {
        let stmt = ProvenanceStatement::new_slsa("artifact.wasm", "abcdef01", "urace-builder-v1");
        let bytes = serde_json::to_vec(&stmt).unwrap();
        let restored: ProvenanceStatement = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(stmt, restored);
    }

    #[test]
    fn test_provenance_sign_verify() {
        let key = SigningKey::generate(&mut OsRng);
        let stmt = ProvenanceStatement::new_slsa("artifact.wasm", "deadbeef", "builder-1");
        let envelope = stmt.sign_as_dsse(&key).expect("sign failed");
        assert!(
            crate::provenance::verify_dsse(&envelope, &key.verifying_key()).is_ok(),
            "signed envelope must verify"
        );
    }

    #[test]
    fn test_provenance_subject_has_sha256() {
        let stmt = ProvenanceStatement::new_slsa("cap.wasm", "cafebabe", "b");
        assert_eq!(stmt.subject.len(), 1);
        assert!(
            stmt.subject[0].digest.contains_key("sha256"),
            "subject digest must contain sha256 key"
        );
    }
}
