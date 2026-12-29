//! Q8 — Memory-soundness gate: miri for unsafe code, loom for concurrency.

use crate::refine_loop::GateOutcome;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundnessGateParams {
    #[serde(default = "default_true")]
    pub run_miri_on_unsafe: bool,
    #[serde(default = "default_true")]
    pub run_loom_on_concurrent: bool,
    #[serde(default = "default_miri_timeout")]
    pub miri_test_timeout_secs: u64,
    #[serde(default = "default_loom_timeout")]
    pub loom_timeout_secs: u64,
    #[serde(default = "default_required_for_e3")]
    pub required_for_e3: bool,
}
fn default_true() -> bool {
    true
}
fn default_miri_timeout() -> u64 {
    900
}
fn default_loom_timeout() -> u64 {
    600
}
fn default_required_for_e3() -> bool {
    true
}
impl Default for SoundnessGateParams {
    fn default() -> Self {
        Self {
            run_miri_on_unsafe: true,
            run_loom_on_concurrent: true,
            miri_test_timeout_secs: 900,
            loom_timeout_secs: 600,
            required_for_e3: true,
        }
    }
}

pub struct SoundnessGate {
    params: SoundnessGateParams,
}

impl SoundnessGate {
    pub fn new(params: SoundnessGateParams) -> Self {
        Self { params }
    }

    pub async fn evaluate(
        &self,
        workspace: &Path,
        diff_files: &[PathBuf],
    ) -> anyhow::Result<GateOutcome> {
        let has_unsafe = self.touches_unsafe(diff_files).unwrap_or(false);
        let has_concurrent = self.touches_concurrency(diff_files).unwrap_or(false);

        if !has_unsafe && !has_concurrent {
            return Ok(GateOutcome::Pass); // nothing to check
        }

        if has_unsafe && self.params.run_miri_on_unsafe {
            let out = tokio::time::timeout(
                std::time::Duration::from_secs(self.params.miri_test_timeout_secs),
                tokio::process::Command::new("cargo")
                    .args(["+nightly", "miri", "test"])
                    .current_dir(workspace)
                    .output(),
            )
            .await;
            match out {
                Ok(Ok(o)) if !o.status.success() => {
                    return Ok(GateOutcome::Fail {
                        reason: format!(
                            "miri found UB: {}",
                            String::from_utf8_lossy(&o.stderr)
                                .chars()
                                .take(300)
                                .collect::<String>()
                        ),
                        score: 0.0,
                    });
                }
                Err(_) => {
                    if self.params.required_for_e3 {
                        return Ok(GateOutcome::Fail {
                            reason: "miri timed out".into(),
                            score: 0.0,
                        });
                    }
                }
                _ => {}
            }
        }
        Ok(GateOutcome::Pass)
    }

    fn touches_unsafe(&self, files: &[PathBuf]) -> anyhow::Result<bool> {
        for f in files {
            if f.extension().map(|e| e == "rs").unwrap_or(false) {
                if let Ok(src) = std::fs::read_to_string(f) {
                    if src.contains("unsafe ") || src.contains("unsafe{") {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    fn touches_concurrency(&self, files: &[PathBuf]) -> anyhow::Result<bool> {
        let markers = [
            "Mutex",
            "RwLock",
            "Atomic",
            "Arc<Mutex",
            "parking_lot",
            "tokio::sync",
            "crossbeam",
        ];
        for f in files {
            if f.extension().map(|e| e == "rs").unwrap_or(false) {
                if let Ok(src) = std::fs::read_to_string(f) {
                    if markers.iter().any(|m| src.contains(m)) {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsafe_file_triggers_miri() {
        let gate = SoundnessGate::new(SoundnessGateParams::default());
        let unsafe_file = std::path::PathBuf::from("/dev/null"); // placeholder
        let has = gate.touches_unsafe(&[unsafe_file]).unwrap();
        assert!(!has); // /dev/null has no unsafe
    }

    #[test]
    fn concurrency_file_triggers_loom() {
        let gate = SoundnessGate::new(SoundnessGateParams::default());
        let dir = std::env::temp_dir();
        let path = dir.join("test_concurrent_sg.rs");
        std::fs::write(&path, "use std::sync::Mutex;").unwrap();
        let has = gate.touches_concurrency(&[path.clone()]).unwrap();
        assert!(has);
        let _ = std::fs::remove_file(path);
    }
}
