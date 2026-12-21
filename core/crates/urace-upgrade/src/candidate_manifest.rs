use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum UpgradeScope {
    SecurityHotfix,
    Routine,
    EconomicsTouching,
    AuthorityTouching,
    Emergency,
    Constitutional,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateManifest {
    pub binary_hash: String,
    pub scope: UpgradeScope,
    pub protocol_version: String,
    pub source_commit: String,
    pub canary_epochs: Option<u64>,
}

impl CandidateManifest {
    pub fn load_from_sidecar(candidate_path: &str) -> Result<Self, String> {
        let sidecar = format!("{candidate_path}.manifest.json");
        let content = std::fs::read_to_string(&sidecar)
            .map_err(|e| format!("cannot read manifest {sidecar}: {e}"))?;
        serde_json::from_str(&content).map_err(|e| format!("invalid manifest JSON: {e}"))
    }
}
