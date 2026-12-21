/// Scaffold only. Full implementation lands in V3-e.
pub struct CanaryShard {
    pub shadow_root: std::path::PathBuf,
    pub epochs_to_run: u64,
    pub baseline: CanaryBaseline,
}

#[derive(Default, Clone)]
pub struct CanaryBaseline {
    pub min_reserve_ratio: f64,
    pub max_protocol_debt_delta: u64,
}

pub struct CanaryReport {
    pub passed: bool,
    pub deviation: f64,
}

#[derive(Debug, thiserror::Error)]
pub enum CanaryError {
    #[error("canary baseline violated: {0}")]
    BaselineViolated(String),
    #[error("io: {0}")]
    Io(String),
}

impl CanaryShard {
    pub fn run(&self) -> Result<CanaryReport, CanaryError> {
        // Full implementation in V3-e. Scaffold only.
        todo!("V3-e lands the full canary implementation")
    }
}
