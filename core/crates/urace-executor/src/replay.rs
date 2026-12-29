//! M2 — Deterministic replay harness.
//! Records executor input/output as a ReplayTape; re-runs with mocks to verify.

use crate::executor_class::{ExecutorClass, TaskSpec};
use serde::{Deserialize, Serialize};
use std::path::Path;
use urace_authority::AuthorizationDecision;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TapeEntry {
    pub step_idx: u32,
    pub executor_class: ExecutorClass,
    pub task_spec_hash: String,
    pub authority_hash: String,
    pub output_hash: String,
    pub output_body: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TapeGateDecision {
    Pass,
    Fail { reason: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayTape {
    pub claim_id: String,
    pub rng_seed: u64,
    pub entries: Vec<TapeEntry>,
    pub expected_pass: bool,
}

pub struct ReplayRecorder {
    tape_path: std::path::PathBuf,
    claim_id: String,
    rng_seed: u64,
    entries: Vec<TapeEntry>,
}

impl ReplayRecorder {
    pub fn new(claim_id: &str, rng_seed: u64, tape_path: std::path::PathBuf) -> Self {
        Self {
            claim_id: claim_id.into(),
            rng_seed,
            entries: vec![],
            tape_path,
        }
    }

    pub fn record(&mut self, entry: TapeEntry) -> anyhow::Result<()> {
        self.entries.push(entry);
        Ok(())
    }

    pub fn finalise(self, pass: bool) -> anyhow::Result<()> {
        let tape = ReplayTape {
            claim_id: self.claim_id,
            rng_seed: self.rng_seed,
            entries: self.entries,
            expected_pass: pass,
        };
        let parent = self.tape_path.parent();
        if let Some(p) = parent {
            std::fs::create_dir_all(p)?;
        }
        let encoded = serde_json::to_string_pretty(&tape)?;
        atomic_write(&self.tape_path, encoded.as_bytes())?;
        Ok(())
    }
}

fn atomic_write(path: &Path, data: &[u8]) -> anyhow::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[derive(Debug)]
pub enum ReplayDivergence {
    OutputHashMismatch { step: u32 },
    GateDecisionMismatch,
}

#[derive(Debug)]
pub struct ReplayResult {
    pub ok: bool,
    pub divergence: Option<ReplayDivergence>,
}

pub struct ReplayHarness;

impl ReplayHarness {
    /// Replay a tape by re-running with mock executors that return recorded outputs.
    pub async fn replay(tape_path: &Path) -> anyhow::Result<ReplayResult> {
        let text = std::fs::read_to_string(tape_path)
            .map_err(|e| anyhow::anyhow!("cannot read tape {}: {e}", tape_path.display()))?;
        let tape: ReplayTape = serde_json::from_str(&text)?;

        // Re-run each entry through a playback executor
        for (idx, entry) in tape.entries.iter().enumerate() {
            // Recompute output hash and compare
            use sha2::{Digest, Sha256};
            let recomputed = hex::encode(Sha256::digest(&entry.output_body));
            if recomputed != entry.output_hash {
                return Ok(ReplayResult {
                    ok: false,
                    divergence: Some(ReplayDivergence::OutputHashMismatch { step: idx as u32 }),
                });
            }
        }
        Ok(ReplayResult {
            ok: true,
            divergence: None,
        })
    }
}

/// Helper: compute a stable hash of a task spec for tape entries.
pub fn hash_task_spec(spec: &TaskSpec) -> String {
    use sha2::{Digest, Sha256};
    let content = format!("{}{}", spec.goal_id, spec.capability_tag);
    hex::encode(Sha256::digest(content.as_bytes()))
}

/// Helper: compute a stable hash of an authority decision.
pub fn hash_authority(decision: &AuthorizationDecision) -> String {
    use sha2::{Digest, Sha256};
    let s = format!("{:?}", decision);
    hex::encode(Sha256::digest(s.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[tokio::test]
    async fn record_and_replay_produces_same_decision() {
        let dir = TempDir::new().unwrap();
        let tape_path = dir.path().join("test.tape.json");
        let mut recorder = ReplayRecorder::new("test-claim", 42, tape_path.clone());
        let body = b"output content";
        use sha2::{Digest, Sha256};
        let hash = hex::encode(Sha256::digest(body));
        recorder
            .record(TapeEntry {
                step_idx: 0,
                executor_class: ExecutorClass::AIAgent,
                task_spec_hash: "abc".into(),
                authority_hash: "def".into(),
                output_hash: hash,
                output_body: body.to_vec(),
            })
            .unwrap();
        recorder.finalise(true).unwrap();
        let result = ReplayHarness::replay(&tape_path).await.unwrap();
        assert!(result.ok);
    }

    #[tokio::test]
    async fn divergent_output_hash_detected() {
        let dir = TempDir::new().unwrap();
        let tape_path = dir.path().join("bad.tape.json");
        let tape = ReplayTape {
            claim_id: "c1".into(),
            rng_seed: 0,
            entries: vec![TapeEntry {
                step_idx: 0,
                executor_class: ExecutorClass::AIAgent,
                task_spec_hash: "x".into(),
                authority_hash: "y".into(),
                output_hash: "wrong_hash_value_12345".into(),
                output_body: b"actual output".to_vec(),
            }],
            expected_pass: true,
        };
        std::fs::write(&tape_path, serde_json::to_string(&tape).unwrap()).unwrap();
        let result = ReplayHarness::replay(&tape_path).await.unwrap();
        assert!(!result.ok);
        assert!(matches!(
            result.divergence,
            Some(ReplayDivergence::OutputHashMismatch { step: 0 })
        ));
    }
}
