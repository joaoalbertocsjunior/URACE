//! Phase 0d.20 — Structured human-in-the-loop disambiguation.
//!
//! The pipeline auto-dispatches when the quorum agrees and the plan is clean.
//! When it doesn't — divergent models, low confidence, scope-straddle, too
//! many write-irreversible fragments — the parse is parked here and surfaced
//! to a human operator as a structured [`DisambiguationRequest`].
//!
//! The operator resolves each request with exactly one outcome:
//! choose a candidate, reject the whole set, or submit a hand-edited
//! GoalSpec. Resolutions are recorded and the queue purges expired requests
//! so stale admissions cannot slip through later.
//!
//! Fail-closed: expired requests reject on resolve; duplicate IDs reject on
//! enqueue; an out-of-range choice rejects at resolution time.

use crate::goal_spec::GoalSpec;
use crate::splitter::CandidateIntent;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AmbiguityReason {
    QuorumDivergent { fields: Vec<String> },
    LowConfidence { score_milli: u32 },
    ScopeStraddle,
    MultipleFragments { count: u32 },
    DryRunUncertain,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DisambiguationRequest {
    pub request_id: String,
    pub prompt: String,
    pub candidates: Vec<CandidateIntent>,
    pub reason: AmbiguityReason,
    pub expiry_epoch: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DisambiguationOutcome {
    Chosen(usize),
    RejectAll { reason: String },
    EditedIntent(Box<GoalSpec>),
}

#[derive(Debug, thiserror::Error, PartialEq, Clone)]
pub enum DisambiguationError {
    #[error("request '{0}' already enqueued")]
    DuplicateRequestId(String),
    #[error("unknown request id '{0}'")]
    UnknownRequestId(String),
    #[error("request '{id}' already resolved")]
    AlreadyResolved { id: String },
    #[error("request '{id}' expired: expiry={expiry} current={current}")]
    Expired {
        id: String,
        expiry: u64,
        current: u64,
    },
    #[error("choice {chosen} out of range (candidates={candidates})")]
    OutOfRangeChoice { chosen: usize, candidates: usize },
    #[error("empty candidate list — request cannot be meaningfully disambiguated")]
    EmptyCandidates,
}

#[derive(Debug, Default)]
pub struct DisambiguationQueue {
    pending: BTreeMap<String, DisambiguationRequest>,
    resolved: BTreeMap<String, DisambiguationOutcome>,
    expired: Vec<String>,
}

impl DisambiguationQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    pub fn resolved_count(&self) -> usize {
        self.resolved.len()
    }

    pub fn expired_count(&self) -> usize {
        self.expired.len()
    }

    pub fn pending(&self, id: &str) -> Option<&DisambiguationRequest> {
        self.pending.get(id)
    }

    pub fn resolution_of(&self, id: &str) -> Option<&DisambiguationOutcome> {
        self.resolved.get(id)
    }

    pub fn enqueue(&mut self, req: DisambiguationRequest) -> Result<(), DisambiguationError> {
        if req.candidates.is_empty() {
            return Err(DisambiguationError::EmptyCandidates);
        }
        if self.pending.contains_key(&req.request_id) || self.resolved.contains_key(&req.request_id)
        {
            return Err(DisambiguationError::DuplicateRequestId(req.request_id));
        }
        self.pending.insert(req.request_id.clone(), req);
        Ok(())
    }

    pub fn resolve(
        &mut self,
        id: &str,
        outcome: DisambiguationOutcome,
        current_epoch: u64,
    ) -> Result<(), DisambiguationError> {
        if self.resolved.contains_key(id) {
            return Err(DisambiguationError::AlreadyResolved { id: id.into() });
        }
        let req = self
            .pending
            .get(id)
            .ok_or_else(|| DisambiguationError::UnknownRequestId(id.into()))?;
        if current_epoch > req.expiry_epoch {
            // Treat as expired and remove so no later resolve can slip through.
            let expiry = req.expiry_epoch;
            self.pending.remove(id);
            self.expired.push(id.into());
            return Err(DisambiguationError::Expired {
                id: id.into(),
                expiry,
                current: current_epoch,
            });
        }
        if let DisambiguationOutcome::Chosen(idx) = &outcome {
            if *idx >= req.candidates.len() {
                return Err(DisambiguationError::OutOfRangeChoice {
                    chosen: *idx,
                    candidates: req.candidates.len(),
                });
            }
        }
        self.pending.remove(id);
        self.resolved.insert(id.into(), outcome);
        Ok(())
    }

    /// Purge pending requests whose expiry < current_epoch.
    pub fn purge_expired(&mut self, current_epoch: u64) -> Vec<String> {
        let expired: Vec<String> = self
            .pending
            .iter()
            .filter_map(|(id, req)| {
                if current_epoch > req.expiry_epoch {
                    Some(id.clone())
                } else {
                    None
                }
            })
            .collect();
        for id in &expired {
            self.pending.remove(id);
            self.expired.push(id.clone());
        }
        expired
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal_spec::GOAL_SPEC_VERSION;
    use crate::verb_catalog::{catalog_v1_hash, VerbId};
    use std::collections::BTreeMap as Map;

    fn goal(verb: VerbId) -> GoalSpec {
        GoalSpec {
            goal_spec_version: GOAL_SPEC_VERSION,
            catalog_hash: hex::encode(catalog_v1_hash()),
            verb,
            scope: "implementation".into(),
            title: "t".into(),
            reason: None,
            args: Map::new(),
            confirm_token: Some("tok".into()),
            nonce: hex::encode([1u8; 16]),
            epoch: 0,
        }
    }

    fn candidate(verb: VerbId) -> CandidateIntent {
        CandidateIntent {
            goal_spec: goal(verb),
            start: 0,
            end: 10,
        }
    }

    fn request(id: &str, expiry: u64) -> DisambiguationRequest {
        DisambiguationRequest {
            request_id: id.into(),
            prompt: "do the thing".into(),
            candidates: vec![
                candidate(VerbId::AuthorityResolve),
                candidate(VerbId::LedgerTokenMint),
            ],
            reason: AmbiguityReason::QuorumDivergent {
                fields: vec!["verb".into()],
            },
            expiry_epoch: expiry,
        }
    }

    #[test]
    fn empty_candidates_rejected() {
        let mut q = DisambiguationQueue::new();
        let mut r = request("r1", 10);
        r.candidates.clear();
        let err = q.enqueue(r).unwrap_err();
        assert_eq!(err, DisambiguationError::EmptyCandidates);
    }

    #[test]
    fn enqueue_and_pending_visible() {
        let mut q = DisambiguationQueue::new();
        q.enqueue(request("r1", 10)).expect("ok");
        assert_eq!(q.pending_count(), 1);
        assert!(q.pending("r1").is_some());
    }

    #[test]
    fn duplicate_enqueue_rejected() {
        let mut q = DisambiguationQueue::new();
        q.enqueue(request("r1", 10)).expect("ok");
        let err = q.enqueue(request("r1", 20)).unwrap_err();
        assert_eq!(err, DisambiguationError::DuplicateRequestId("r1".into()));
    }

    #[test]
    fn resolve_chosen_moves_to_resolved() {
        let mut q = DisambiguationQueue::new();
        q.enqueue(request("r1", 10)).expect("ok");
        q.resolve("r1", DisambiguationOutcome::Chosen(0), 5)
            .expect("ok");
        assert_eq!(q.pending_count(), 0);
        assert_eq!(q.resolved_count(), 1);
    }

    #[test]
    fn out_of_range_choice_rejected() {
        let mut q = DisambiguationQueue::new();
        q.enqueue(request("r1", 10)).expect("ok");
        let err = q
            .resolve("r1", DisambiguationOutcome::Chosen(7), 5)
            .unwrap_err();
        assert_eq!(
            err,
            DisambiguationError::OutOfRangeChoice {
                chosen: 7,
                candidates: 2,
            }
        );
        // Still pending (not auto-removed on bad choice).
        assert_eq!(q.pending_count(), 1);
    }

    #[test]
    fn expired_resolution_rejects_and_removes() {
        let mut q = DisambiguationQueue::new();
        q.enqueue(request("r1", 5)).expect("ok");
        let err = q
            .resolve("r1", DisambiguationOutcome::Chosen(0), 100)
            .unwrap_err();
        assert!(matches!(err, DisambiguationError::Expired { .. }));
        assert_eq!(q.pending_count(), 0);
        assert_eq!(q.expired_count(), 1);
    }

    #[test]
    fn unknown_request_rejected() {
        let mut q = DisambiguationQueue::new();
        let err = q
            .resolve("ghost", DisambiguationOutcome::Chosen(0), 0)
            .unwrap_err();
        assert_eq!(err, DisambiguationError::UnknownRequestId("ghost".into()));
    }

    #[test]
    fn already_resolved_rejects() {
        let mut q = DisambiguationQueue::new();
        q.enqueue(request("r1", 10)).expect("ok");
        q.resolve("r1", DisambiguationOutcome::Chosen(0), 5)
            .expect("ok");
        let err = q
            .resolve("r1", DisambiguationOutcome::Chosen(1), 5)
            .unwrap_err();
        assert_eq!(
            err,
            DisambiguationError::AlreadyResolved { id: "r1".into() }
        );
    }

    #[test]
    fn purge_removes_only_expired() {
        let mut q = DisambiguationQueue::new();
        q.enqueue(request("fresh", 100)).expect("ok");
        q.enqueue(request("stale", 2)).expect("ok");
        let purged = q.purge_expired(10);
        assert_eq!(purged, vec!["stale".to_string()]);
        assert_eq!(q.pending_count(), 1);
        assert_eq!(q.expired_count(), 1);
    }

    #[test]
    fn edited_intent_outcome_stored() {
        let mut q = DisambiguationQueue::new();
        q.enqueue(request("r1", 10)).expect("ok");
        q.resolve(
            "r1",
            DisambiguationOutcome::EditedIntent(Box::new(goal(VerbId::AuthorityResolve))),
            5,
        )
        .expect("ok");
        match q.resolution_of("r1") {
            Some(DisambiguationOutcome::EditedIntent(_)) => {}
            _ => panic!("wrong outcome stored"),
        }
    }
}
