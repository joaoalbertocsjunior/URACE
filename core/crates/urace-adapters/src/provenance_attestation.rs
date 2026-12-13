//! in-toto style attestation generator for URACE work artifacts.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// An in-toto style attestation for a completed work artifact.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkAttestation {
    pub statement_type: String, // "https://in-toto.io/Statement/v0.1"
    pub subject: Vec<AttestationSubject>,
    pub predicate_type: String,
    pub predicate: AttestationPredicate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttestationSubject {
    pub name: String,
    pub digest: HashMap<String, String>, // {"sha256": "<hex>"}
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttestationPredicate {
    pub builder_id: String,
    pub build_type: String,
    pub invocation: HashMap<String, String>,
    pub materials: Vec<AttestationSubject>,
}

pub struct AttestationGenerator;

impl AttestationGenerator {
    /// Generate a WorkAttestation for a completed work item.
    pub fn generate(
        work_id: &str,
        artifact_path: &str,
        artifact_sha256: &str,
        builder_id: &str,
    ) -> WorkAttestation {
        let subject = AttestationSubject {
            name: artifact_path.to_owned(),
            digest: [("sha256".to_owned(), artifact_sha256.to_owned())].into(),
        };
        WorkAttestation {
            statement_type: "https://in-toto.io/Statement/v0.1".to_owned(),
            subject: vec![subject],
            predicate_type: "https://slsa.dev/provenance/v0.2".to_owned(),
            predicate: AttestationPredicate {
                builder_id: builder_id.to_owned(),
                build_type: "urace/work-executor/v1".to_owned(),
                invocation: [("work_id".to_owned(), work_id.to_owned())].into(),
                materials: vec![],
            },
        }
    }

    /// Serialize attestation to canonical JSON.
    pub fn to_json(att: &WorkAttestation) -> String {
        serde_json::to_string(att).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generator_produces_valid_json() {
        let att = AttestationGenerator::generate("wid-1", "/out/artifact", "deadbeef", "builder-1");
        let json = AttestationGenerator::to_json(&att);
        assert!(!json.is_empty());
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(parsed.is_object());
    }

    #[test]
    fn generator_has_correct_statement_type() {
        let att = AttestationGenerator::generate("wid-1", "/out/artifact", "deadbeef", "builder-1");
        assert_eq!(att.statement_type, "https://in-toto.io/Statement/v0.1");
    }
}
