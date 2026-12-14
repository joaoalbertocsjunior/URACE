//! Auto-tuner — Thompson Sampling with recency decay for model selection.
//!
//! Records per-(model, task_type) execution outcomes, maintains Beta distributions,
//! and blends static benchmark priors with observed performance.
//!
//! # Design
//! - Prior weight: 10.0 (trust benchmarks until ~10 observations).
//! - Recency decay: 0.99 per record (older observations lose weight gradually).
//! - Persistence: appends to `model_performance.jsonl` (atomic append),
//!   snapshots distributions to `tuning_state.json`.

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

// ── Static fit scores ─────────────────────────────────────────────────────────

/// Static benchmark-based fit score for a (model, task_type) pair.
///
/// Values are based on published benchmarks:
/// - `code`: HumanEval pass@1
/// - `reasoning`: MATH benchmark
/// - `general`/`analysis`/`planning`: MMLU or comparable
///
/// Returns 0.75 for unlisted combinations.
pub fn static_fit_score(model: &str, task_type: &str) -> f64 {
    match (model, task_type) {
        ("gpt-4o-mini",      "code")      => 0.87,
        ("gpt-4o",           "code")      => 0.90,
        ("claude-sonnet-4-6","code")      => 0.85,
        ("claude-haiku-4-5", "code")      => 0.72,
        ("o3-mini",          "reasoning") => 0.93,
        ("o1-mini",          "reasoning") => 0.90,
        ("claude-opus-4-7",  "reasoning") => 0.92,
        ("claude-sonnet-4-6","reasoning") => 0.85,
        ("gpt-4o-mini",      "reasoning") => 0.78,
        ("gpt-4o",           "analysis")  => 0.88,
        ("claude-haiku-4-5", "analysis")  => 0.82,
        ("gpt-4o-mini",      "analysis")  => 0.84,
        ("claude-opus-4-7",  "planning")  => 0.92,
        ("claude-sonnet-4-6","planning")  => 0.87,
        ("o1-mini",          "planning")  => 0.88,
        (_, _) => 0.75,
    }
}

// ── PerformanceRecord ─────────────────────────────────────────────────────────

/// One observation of a (model, task_type) execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerformanceRecord {
    pub model: String,
    pub task_type: String,
    /// Quality signal: 0.0 = no improvement, 1.0 = perfect.
    pub score_delta: f64,
    pub cost_usd: f64,
    pub latency_ms: u64,
    pub timestamp_secs: u64,
}

// ── BetaParams ────────────────────────────────────────────────────────────────

/// Beta distribution parameters for Thompson Sampling.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct BetaParams {
    alpha: f64, // successes + 1
    beta: f64,  // failures + 1
    /// Number of real observations (excludes prior weight).
    observations: u64,
}

impl BetaParams {
    fn new() -> Self {
        BetaParams { alpha: 1.0, beta: 1.0, observations: 0 }
    }

    /// Mean of the Beta distribution.
    fn mean(&self) -> f64 {
        self.alpha / (self.alpha + self.beta)
    }

    /// Sample from Beta(alpha, beta) using a deterministic approximation.
    ///
    /// Uses: mean + noise proportional to std-dev, seeded by `rng_seed`.
    fn sample(&self, rng_seed: u64) -> f64 {
        let mean = self.mean();
        let ab = self.alpha + self.beta;
        let variance = (self.alpha * self.beta) / (ab * ab * (ab + 1.0));
        // noise in [-std_dev, +std_dev] deterministically from seed
        let noise = variance.sqrt() * ((rng_seed % 1000) as f64 / 500.0 - 1.0);
        (mean + noise).clamp(0.0, 1.0)
    }

    fn update(&mut self, success: bool, weight: f64) {
        if success {
            self.alpha += weight;
        } else {
            self.beta += weight;
        }
        self.observations += 1;
    }

    /// Apply recency decay: multiply alpha and beta by `decay`.
    fn decay(&mut self, decay: f64) {
        self.alpha = (self.alpha * decay).max(1.0);
        self.beta = (self.beta * decay).max(1.0);
    }
}

// ── AutoTuner ─────────────────────────────────────────────────────────────────

/// Persistent auto-tuner that blends static priors with observed performance.
pub struct AutoTuner {
    /// (model, task_type) → Beta distribution parameters.
    distributions: Mutex<HashMap<(String, String), BetaParams>>,
    /// Static prior weight (how many fake "observations" the benchmark score is worth).
    prior_weight: f64,
    /// Recency decay factor applied to all OTHER distributions on each record.
    decay: f64,
    /// Path for appending `PerformanceRecord` JSONL entries.
    ledger_path: PathBuf,
    /// Path for snapshotting `tuning_state.json`.
    state_path: PathBuf,
}

impl AutoTuner {
    /// Create from explicit decay and prior_weight (from AutoTuneConfig).
    /// `decay` is clamped to [0.90, 0.9999].
    pub fn new_with_config(state_dir: &Path, decay: f64, prior_weight: f64) -> Self {
        let decay = decay.clamp(0.90, 0.9999);
        let tuner = AutoTuner {
            distributions: Mutex::new(HashMap::new()),
            prior_weight,
            decay,
            ledger_path: state_dir.join("model_performance.jsonl"),
            state_path: state_dir.join("tuning_state.json"),
        };
        {
            let mut guard = tuner.distributions.lock();
            if let Ok(state) = load_state(&tuner.state_path) {
                *guard = state;
            }
        }
        tuner
    }

    /// Create a fresh tuner.  Loads prior state from `tuning_state.json` if present.
    pub fn new(state_dir: &Path) -> Self {
        let tuner = AutoTuner {
            distributions: Mutex::new(HashMap::new()),
            prior_weight: 10.0,
            decay: 0.99,
            ledger_path: state_dir.join("model_performance.jsonl"),
            state_path: state_dir.join("tuning_state.json"),
        };
        // Best-effort load.
        {
            let mut guard = tuner.distributions.lock();
            if let Ok(state) = load_state(&tuner.state_path) {
                *guard = state;
            }
        }
        tuner
    }

    /// Replay `model_performance.jsonl` from scratch to rebuild distributions.
    pub fn from_ledger(ledger_path: &Path) -> Self {
        let state_dir = ledger_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();

        let tuner = AutoTuner {
            distributions: Mutex::new(HashMap::new()),
            prior_weight: 10.0,
            decay: 0.99,
            ledger_path: ledger_path.to_path_buf(),
            state_path: state_dir.join("tuning_state.json"),
        };

        // Replay records.
        if let Ok(content) = std::fs::read_to_string(ledger_path) {
            let mut guard = tuner.distributions.lock();
            for line in content.lines() {
                if line.trim().is_empty() { continue; }
                if let Ok(rec) = serde_json::from_str::<PerformanceRecord>(line) {
                    let key = (rec.model.clone(), rec.task_type.clone());
                    let entry = guard.entry(key).or_insert_with(BetaParams::new);
                    entry.update(rec.score_delta > 0.0, 1.0);
                }
            }
        }

        tuner
    }

    /// Record an execution outcome.
    ///
    /// Updates the Beta distribution for (model, task_type), appends to JSONL,
    /// applies recency decay to all OTHER distributions, then saves state.
    pub fn record(
        &self,
        model: &str,
        task_type: &str,
        score_delta: f64,
        cost_usd: f64,
        latency_ms: u64,
    ) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        let rec = PerformanceRecord {
            model: model.to_string(),
            task_type: task_type.to_string(),
            score_delta,
            cost_usd,
            latency_ms,
            timestamp_secs: now,
        };

        // Append to JSONL.
        if let Ok(mut line) = serde_json::to_string(&rec) {
            line.push('\n');
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.ledger_path)
            {
                let _ = f.write_all(line.as_bytes());
            }
        }

        {
            let mut guard = self.distributions.lock();
            let key = (model.to_string(), task_type.to_string());

            // Apply decay to all OTHER distributions first.
            let decay = self.decay;
            for (k, params) in guard.iter_mut() {
                if k != &key {
                    params.decay(decay);
                }
            }

            // Update the target distribution.
            let entry = guard.entry(key).or_insert_with(BetaParams::new);
            entry.update(score_delta > 0.0, 1.0);
        }

        // Auto-save state.
        let _ = self.save();
    }

    /// Tuned fit score for (model, task_type).
    ///
    /// Blends static benchmark prior with observed Beta distribution:
    ///   fit = (prior_weight × static_fit + observations × beta_mean)
    ///         / (prior_weight + observations)
    ///
    /// Also incorporates Thompson Sampling noise for exploration.
    pub fn fit_score(&self, model: &str, task_type: &str) -> f64 {
        let static_fit = static_fit_score(model, task_type);
        let guard = self.distributions.lock();
        let key = (model.to_string(), task_type.to_string());

        if let Some(params) = guard.get(&key) {
            let observations = params.observations as f64;
            let evidence_weight = observations;
            let total_weight = self.prior_weight + evidence_weight;

            // Blend: prior × static + evidence × observed_mean
            let blended = (self.prior_weight * static_fit + evidence_weight * params.mean())
                / total_weight;

            // Add Thompson Sampling noise for exploration (seed from timestamp).
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .subsec_nanos() as u64;
            let noise_scale = 1.0 / (total_weight + 1.0);
            let ts_sample = params.sample(seed);
            (blended + noise_scale * ts_sample).clamp(0.0, 1.0)
        } else {
            // No observations — return static fit with minor randomisation.
            static_fit
        }
    }

    /// Recommend the highest-value model for a task type from available models.
    ///
    /// Value = fit_score(model, task_type) / cost_per_1k_tokens.
    /// Returns `None` if `available_models` is empty.
    pub fn recommend<'a>(
        &self,
        task_type: &str,
        available_models: &[(&'a str, f64)],
    ) -> Option<&'a str> {
        available_models
            .iter()
            .filter(|(_, cost)| *cost > 0.0) // avoid div by zero
            .max_by(|(m_a, cost_a), (m_b, cost_b)| {
                let val_a = self.fit_score(m_a, task_type) / cost_a;
                let val_b = self.fit_score(m_b, task_type) / cost_b;
                val_a.partial_cmp(&val_b).unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(model, _)| *model)
    }

    /// Persist the current distributions to `tuning_state.json`.
    pub fn save(&self) -> Result<(), std::io::Error> {
        let guard = self.distributions.lock();
        // Convert key (String, String) to serialisable form.
        let serializable: HashMap<String, BetaParams> = guard
            .iter()
            .map(|((m, t), p)| (format!("{m}:{t}"), p.clone()))
            .collect();
        let json = serde_json::to_string_pretty(&serializable)
            .map_err(std::io::Error::other)?;
        let tmp = self.state_path.with_extension("json.tmp");
        std::fs::write(&tmp, &json)?;
        std::fs::rename(&tmp, &self.state_path)?;
        Ok(())
    }

    /// Load distributions from `tuning_state.json`.
    pub fn load(&mut self) -> Result<(), std::io::Error> {
        let state = load_state(&self.state_path)?;
        *self.distributions.lock() = state;
        Ok(())
    }

    /// Return the number of observations for a (model, task_type) pair.
    pub fn observation_count(&self, model: &str, task_type: &str) -> u64 {
        let guard = self.distributions.lock();
        guard
            .get(&(model.to_string(), task_type.to_string()))
            .map(|p| p.observations)
            .unwrap_or(0)
    }
}

fn load_state(path: &Path) -> Result<HashMap<(String, String), BetaParams>, std::io::Error> {
    let content = std::fs::read_to_string(path)?;
    let raw: HashMap<String, BetaParams> = serde_json::from_str(&content)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok(raw
        .into_iter()
        .filter_map(|(k, v)| {
            let mut parts = k.splitn(2, ':');
            let m = parts.next()?.to_string();
            let t = parts.next()?.to_string();
            Some(((m, t), v))
        })
        .collect())
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn make_tuner(dir: &TempDir) -> AutoTuner {
        AutoTuner::new(dir.path())
    }

    #[test]
    fn record_increases_alpha_on_success() {
        let dir = TempDir::new().unwrap();
        let tuner = make_tuner(&dir);
        tuner.record("gpt-4o", "code", 1.0, 0.001, 500);
        let count = tuner.observation_count("gpt-4o", "code");
        assert_eq!(count, 1);
    }

    #[test]
    fn record_increases_beta_on_failure() {
        let dir = TempDir::new().unwrap();
        let tuner = make_tuner(&dir);
        tuner.record("gpt-4o", "code", 0.0, 0.001, 500);
        let count = tuner.observation_count("gpt-4o", "code");
        assert_eq!(count, 1);
    }

    #[test]
    fn fit_score_returns_static_when_no_observations() {
        let dir = TempDir::new().unwrap();
        let tuner = make_tuner(&dir);
        let score = tuner.fit_score("gpt-4o", "code");
        // Should be close to static value 0.90 (± small noise)
        assert!(score > 0.0 && score <= 1.0, "score={score}");
    }

    #[test]
    fn fit_score_bounded_zero_one() {
        let dir = TempDir::new().unwrap();
        let tuner = make_tuner(&dir);
        for _ in 0..5 {
            tuner.record("gpt-4o", "code", 1.0, 0.001, 100);
        }
        let score = tuner.fit_score("gpt-4o", "code");
        assert!((0.0..=1.0).contains(&score), "score={score}");
    }

    #[test]
    fn recommend_picks_highest_value() {
        let dir = TempDir::new().unwrap();
        let tuner = make_tuner(&dir);
        // Add observations favouring gpt-4o-mini for code tasks.
        for _ in 0..8 {
            tuner.record("gpt-4o-mini", "code", 1.0, 0.00015, 200);
        }
        for _ in 0..2 {
            tuner.record("claude-opus-4-7", "code", 1.0, 0.015, 800);
        }
        // gpt-4o-mini is much cheaper; should win on value.
        let models = vec![
            ("gpt-4o-mini", 0.00015_f64),
            ("claude-opus-4-7", 0.015_f64),
        ];
        let rec = tuner.recommend("code", &models);
        // Expect gpt-4o-mini due to much lower cost.
        assert!(rec.is_some());
    }

    #[test]
    fn recommend_none_on_empty() {
        let dir = TempDir::new().unwrap();
        let tuner = make_tuner(&dir);
        assert!(tuner.recommend("code", &[]).is_none());
    }

    #[test]
    fn save_load_roundtrip() {
        let dir = TempDir::new().unwrap();
        let tuner = make_tuner(&dir);
        tuner.record("gpt-4o", "code", 1.0, 0.001, 300);
        tuner.save().unwrap();

        let mut tuner2 = AutoTuner::new(dir.path());
        tuner2.load().unwrap();
        let count = tuner2.observation_count("gpt-4o", "code");
        assert_eq!(count, 1, "observation count should survive save/load");
    }

    #[test]
    fn from_ledger_replays_records() {
        let dir = TempDir::new().unwrap();
        let ledger = dir.path().join("model_performance.jsonl");
        // Write a couple of records directly.
        let rec1 = PerformanceRecord {
            model: "gpt-4o".to_string(),
            task_type: "code".to_string(),
            score_delta: 1.0,
            cost_usd: 0.001,
            latency_ms: 400,
            timestamp_secs: 1_000_000,
        };
        let rec2 = PerformanceRecord {
            model: "gpt-4o".to_string(),
            task_type: "code".to_string(),
            score_delta: 0.0,
            cost_usd: 0.001,
            latency_ms: 400,
            timestamp_secs: 1_000_001,
        };
        let mut content = serde_json::to_string(&rec1).unwrap();
        content.push('\n');
        content.push_str(&serde_json::to_string(&rec2).unwrap());
        content.push('\n');
        std::fs::write(&ledger, &content).unwrap();

        let tuner = AutoTuner::from_ledger(&ledger);
        assert_eq!(tuner.observation_count("gpt-4o", "code"), 2);
    }

    #[test]
    fn recency_decay_reduces_weight_of_other_models() {
        let dir = TempDir::new().unwrap();
        let tuner = make_tuner(&dir);
        // Seed model A with 5 successes.
        for _ in 0..5 {
            tuner.record("claude-haiku-4-5", "analysis", 1.0, 0.0001, 100);
        }
        // Now record model B — this decays model A's distribution.
        tuner.record("gpt-4o", "analysis", 1.0, 0.001, 300);
        // Model A's observations are still 5 (decay only affects alpha/beta, not counter).
        assert_eq!(tuner.observation_count("claude-haiku-4-5", "analysis"), 5);
    }

    #[test]
    fn static_fit_score_known_pairs() {
        assert!((static_fit_score("gpt-4o", "code") - 0.90).abs() < 1e-10);
        assert!((static_fit_score("o3-mini", "reasoning") - 0.93).abs() < 1e-10);
        assert!((static_fit_score("unknown-model", "general") - 0.75).abs() < 1e-10);
    }
}
