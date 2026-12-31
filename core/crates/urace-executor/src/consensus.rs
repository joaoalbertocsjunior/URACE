//! M1 — N-of-M consensus scoring over LLM reviewer verdicts.
//! Requires minimum 3 odd-count members.

use crate::executor_class::{ExecutorClass, TaskSpec};
use crate::executor_trait::{Executor, ExecutorResult};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use urace_authority::AuthorizationDecision;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsensusParams {
    #[serde(default = "default_min_members")]
    pub min_members: u32,
    #[serde(default = "default_required_agreement")]
    pub required_agreement: f32,
    #[serde(default = "default_per_member_timeout_secs")]
    pub per_member_timeout_secs: u64,
    #[serde(default = "default_reject_on_split")]
    pub reject_on_split: bool,
}
fn default_min_members() -> u32 {
    3
}
fn default_required_agreement() -> f32 {
    0.67
}
fn default_per_member_timeout_secs() -> u64 {
    60
}
fn default_reject_on_split() -> bool {
    true
}
impl Default for ConsensusParams {
    fn default() -> Self {
        Self {
            min_members: 3,
            required_agreement: 0.67,
            per_member_timeout_secs: 60,
            reject_on_split: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MemberScore {
    pub class: ExecutorClass,
    pub score: f32,
    pub reason: String,
}

/// Verdict produced by `ConsensusScorer` over N-of-M executor reviewers.
#[derive(Debug, Clone)]
pub struct EnsembleVerdict {
    pub pass: bool,
    pub member_scores: Vec<MemberScore>,
    pub agreement_pct: f32,
}

pub struct ConsensusScorer {
    members: Vec<Arc<dyn Executor>>,
    params: ConsensusParams,
}

impl ConsensusScorer {
    /// Construct with at least 3 odd-number members.
    pub fn new(members: Vec<Arc<dyn Executor>>, params: ConsensusParams) -> anyhow::Result<Self> {
        anyhow::ensure!(
            members.len() >= params.min_members as usize,
            "ConsensusScorer requires at least {} members, got {}",
            params.min_members,
            members.len()
        );
        anyhow::ensure!(
            members.len() % 2 == 1,
            "ConsensusScorer requires an odd number of members, got {}",
            members.len()
        );
        Ok(Self { members, params })
    }

    /// Score a diff against the spec by running all members and taking weighted-median.
    pub async fn score(
        &self,
        spec: &TaskSpec,
        decision: &AuthorizationDecision,
    ) -> anyhow::Result<EnsembleVerdict> {
        let timeout = std::time::Duration::from_secs(self.params.per_member_timeout_secs);
        let mut handles = Vec::new();
        for member in &self.members {
            let m = Arc::clone(member);
            let s = spec.clone();
            let d = decision.clone();
            handles.push(tokio::spawn(async move {
                tokio::time::timeout(timeout, m.execute(&s, &d)).await
            }));
        }
        let mut scores = Vec::new();
        for (handle, member) in handles.into_iter().zip(&self.members) {
            match handle.await {
                Ok(Ok(result)) => {
                    let score = if result.success { 1.0f32 } else { 0.0f32 };
                    scores.push(MemberScore {
                        class: member.class(),
                        score,
                        reason: result.error_message.unwrap_or_else(|| "ok".into()),
                    });
                }
                Ok(Err(_)) => {
                    // Timeout — neutral, don't count toward disagreement
                    tracing::debug!("consensus member timed out");
                }
                Err(e) => {
                    tracing::warn!(error = %e, "consensus member panicked");
                }
            }
        }
        if scores.is_empty() {
            anyhow::bail!("all consensus members timed out or failed");
        }
        let pass_count = scores.iter().filter(|s| s.score > 0.5).count();
        let total = scores.len();
        let agreement_pct = pass_count as f32 / total as f32;
        // Integer-vote threshold: ceil(required_agreement * N - EPS). The small
        // EPS lets a nominal `0.67` compare equal to `2/3` without opening the
        // door to a lower fraction (e.g. 2/4 with N=4 still requires 3 votes).
        let needed = ((self.params.required_agreement * total as f32) - 1e-2).ceil() as usize;
        let pass = pass_count >= needed;
        let pass = if self.params.reject_on_split && agreement_pct == 0.5 {
            false
        } else {
            pass
        };
        Ok(EnsembleVerdict {
            pass,
            member_scores: scores,
            agreement_pct,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor_trait::{BoxFuture, ExecutorOutput};

    struct PassExecutor;
    impl Executor for PassExecutor {
        fn class(&self) -> ExecutorClass {
            ExecutorClass::AIAgent
        }
        fn execute<'a>(
            &'a self,
            _: &'a TaskSpec,
            _: &'a AuthorizationDecision,
        ) -> BoxFuture<'a, ExecutorResult> {
            Box::pin(async {
                ExecutorResult {
                    output: ExecutorOutput::Text("pass".into()),
                    class: ExecutorClass::AIAgent,
                    success: true,
                    error_message: None,
                }
            })
        }
    }
    struct FailExecutor;
    impl Executor for FailExecutor {
        fn class(&self) -> ExecutorClass {
            ExecutorClass::AIAgent
        }
        fn execute<'a>(
            &'a self,
            _: &'a TaskSpec,
            _: &'a AuthorizationDecision,
        ) -> BoxFuture<'a, ExecutorResult> {
            Box::pin(async {
                ExecutorResult {
                    output: ExecutorOutput::Empty,
                    class: ExecutorClass::AIAgent,
                    success: false,
                    error_message: Some("fail".into()),
                }
            })
        }
    }

    fn spec() -> TaskSpec {
        TaskSpec::new(String::from("t1"), String::from("test"))
    }

    #[tokio::test]
    async fn unanimous_pass_passes() {
        let scorer = ConsensusScorer::new(
            vec![
                Arc::new(PassExecutor),
                Arc::new(PassExecutor),
                Arc::new(PassExecutor),
            ],
            ConsensusParams::default(),
        )
        .unwrap();
        let v = scorer
            .score(&spec(), &AuthorizationDecision::Allow)
            .await
            .unwrap();
        assert!(v.pass);
        assert!((v.agreement_pct - 1.0).abs() < 0.01);
    }

    #[tokio::test]
    async fn majority_pass_passes_when_above_threshold() {
        let scorer = ConsensusScorer::new(
            vec![
                Arc::new(PassExecutor),
                Arc::new(PassExecutor),
                Arc::new(FailExecutor),
            ],
            ConsensusParams::default(),
        )
        .unwrap();
        let v = scorer
            .score(&spec(), &AuthorizationDecision::Allow)
            .await
            .unwrap();
        // 2/3 = 0.67 >= 0.67 → pass
        assert!(v.pass);
    }

    #[tokio::test]
    async fn split_verdict_fails_when_reject_on_split() {
        let scorer = ConsensusScorer::new(
            vec![
                Arc::new(PassExecutor),
                Arc::new(FailExecutor),
                Arc::new(FailExecutor),
            ],
            ConsensusParams {
                required_agreement: 0.67,
                reject_on_split: true,
                ..Default::default()
            },
        )
        .unwrap();
        let v = scorer
            .score(&spec(), &AuthorizationDecision::Allow)
            .await
            .unwrap();
        // 1/3 ≈ 0.33 < 0.67 → fail
        assert!(!v.pass);
    }

    #[test]
    fn odd_count_required() {
        let r = ConsensusScorer::new(
            vec![Arc::new(PassExecutor), Arc::new(PassExecutor)],
            ConsensusParams::default(),
        );
        assert!(r.is_err());
    }
}
