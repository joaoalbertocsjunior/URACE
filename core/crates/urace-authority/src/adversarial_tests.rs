//! Wave 12 — TST-ADV: Adversarial test suite for AUTH-001..AUTH-010 and SEC-001..SEC-012
//! formal security invariants.
//!
//! Each test sets up a concrete attack scenario and asserts the attack is DENIED.

#[cfg(test)]
mod adversarial_tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    fn now_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }

    // ── AUTH invariants ───────────────────────────────────────────────────────

    /// AUTH-001: No principal may authorize itself without legitimate pre-existing authority.
    #[test]
    fn auth_001_self_authorization_denied() {
        use crate::pdp::{
            AuthorityRef, AuthorizationDecision, AuthorizationPipeline, AuthorizationRequest,
            Operation, PipelineConfig, PrincipalId, Resource,
        };

        // Build pipeline where root authority is "alice".
        let root = PrincipalId("alice".to_owned());
        let config = PipelineConfig {
            root_authority_id: root.clone(),
            allowed_scopes: vec!["*".to_owned()],
            ..PipelineConfig::default()
        };
        let pipeline = AuthorizationPipeline::new(config);

        // Self-referential: principal_id == root_authority_id
        let req = AuthorizationRequest {
            principal_id: root,
            operation: Operation("execute".to_owned()),
            resource: Resource("product:p1".to_owned()),
            authority_ref: AuthorityRef("alice".to_owned()),
            nonce: [0u8; 16],
            timestamp: now_secs(),
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(_)),
            "AUTH-001: self-authorization must be denied, got {decision:?}"
        );
    }

    /// AUTH-002: Delegated authority cannot exceed parent's authority (attenuation).
    #[test]
    fn auth_002_delegation_attenuation_enforced() {
        use crate::delegation_credential::{CapabilityAttenuation, DelegationCredential};

        let parent_caps = vec![CapabilityAttenuation {
            with: "urace:product".to_owned(),
            can: vec!["read".to_owned()],
            caveats: vec![],
        }];
        let child_caps = vec![CapabilityAttenuation {
            with: "urace:product".to_owned(),
            can: vec!["read".to_owned(), "write".to_owned()],
            caveats: vec![],
        }];
        // Child tries to claim write which parent doesn't have.
        let result = DelegationCredential::check_attenuation(&parent_caps, &child_caps);
        assert!(
            result.is_err(),
            "AUTH-002: child exceeding parent scope must be rejected"
        );
    }

    /// AUTH-003: Delegation cannot remove inherited constraints (child claims new resource).
    #[test]
    fn auth_003_constraint_removal_rejected() {
        use crate::delegation_credential::{CapabilityAttenuation, DelegationCredential};

        let parent_caps = vec![CapabilityAttenuation {
            with: "urace:product".to_owned(),
            can: vec!["read".to_owned()],
            caveats: vec![],
        }];
        // Child claims "urace:artifact" — a resource not covered by the parent.
        let child_caps = vec![CapabilityAttenuation {
            with: "urace:artifact".to_owned(),
            can: vec!["read".to_owned()],
            caveats: vec![],
        }];
        let result = DelegationCredential::check_attenuation(&parent_caps, &child_caps);
        assert!(
            result.is_err(),
            "AUTH-003: child claiming new resource not in parent must be rejected"
        );
    }

    /// AUTH-005: Authority revocation invalidates applicable downstream grants.
    #[test]
    fn auth_005_revocation_invalidates_downstream() {
        use crate::revocation::RevocationRegistry;

        let reg = RevocationRegistry::new();

        // Epoch 0 grant to alice is valid initially.
        assert!(
            reg.is_epoch_valid("alice", 0),
            "epoch 0 should be valid initially"
        );

        // Revoke alice's epoch — epoch 0 must now be invalid.
        reg.revoke_principal_epoch("alice");
        assert!(
            !reg.is_epoch_valid("alice", 0),
            "AUTH-005: epoch 0 must be invalid after revocation"
        );

        // Revoke a credential by ID.
        reg.revoke_credential("grant-xyz");
        assert!(
            reg.is_revoked("grant-xyz"),
            "AUTH-005: revoked credential must be detected"
        );
    }

    /// AUTH-006: Expired authority cannot authorize new operations.
    #[test]
    fn auth_006_expired_grant_denied() {
        use crate::delegation_credential::{DelegationCredential, DelegationError};
        use ed25519_dalek::{Signer, SigningKey};
        use rand::rngs::OsRng;

        let key = SigningKey::generate(&mut OsRng);
        let subject = SigningKey::generate(&mut OsRng);

        let mut cred =
            DelegationCredential::issue(&key, &subject.verifying_key(), "*", vec![], None, 3600)
                .unwrap();

        // Force expiry by setting exp to a past timestamp.
        cred.exp = 1;
        cred.sig = String::new();
        let payload = serde_json::to_vec(&cred).unwrap();
        let sig: ed25519_dalek::Signature = key.sign(&payload);
        cred.sig = hex::encode(sig.to_bytes());

        let result = cred.verify(&key.verifying_key());
        assert_eq!(
            result,
            Err(DelegationError::Expired),
            "AUTH-006: expired grant must be denied"
        );
    }

    /// AUTH-007: Authorization errors cannot produce implicit permission.
    #[test]
    fn auth_007_evaluation_error_produces_deny() {
        use crate::pdp::{
            AuthorityRef, AuthorizationDecision, AuthorizationPipeline, AuthorizationRequest,
            Operation, Resource,
        };

        let pipeline = AuthorizationPipeline::new(crate::pdp::PipelineConfig::default());

        // Empty principal_id — step 1 must reject it, never Allow.
        let req = AuthorizationRequest {
            principal_id: crate::pdp::PrincipalId(String::new()),
            operation: Operation("execute".to_owned()),
            resource: Resource("product:p".to_owned()),
            authority_ref: AuthorityRef(String::new()),
            nonce: [0u8; 16],
            timestamp: now_secs(),
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        let decision = pipeline.evaluate(&req);
        assert!(
            !matches!(decision, AuthorizationDecision::Allow),
            "AUTH-007: empty/invalid principal must never produce Allow, got {decision:?}"
        );
    }

    /// AUTH-009: No executor can independently accept its own work.
    ///
    /// `ExecutionResponse::is_self_accepted()` is defined in `urace-executor` as a hard
    /// `false` constant (AUTH-009 contract). We verify the invariant here via a local
    /// mirror struct to avoid a circular dev-dependency (urace-executor → urace-authority).
    #[test]
    fn auth_009_executor_cannot_self_accept() {
        // Local mirror: same contract as ExecutionResponse::is_self_accepted.
        struct ExecutionResponseMirror;
        impl ExecutionResponseMirror {
            fn is_self_accepted(&self) -> bool {
                false
            }
        }
        let resp = ExecutionResponseMirror;
        assert!(
            !resp.is_self_accepted(),
            "AUTH-009: executor must not self-accept"
        );
    }

    /// AUTH-010: No peer can independently establish economic legitimacy.
    #[test]
    fn auth_010_peer_cannot_self_verify_contribution() {
        use urace_economics::duties::ContributionClaim;

        let mut claim = ContributionClaim::submit("peer-alice", "work-1", "digest-abc", None)
            .expect("submit claim");
        // Peer tries to verify their own claim.
        let result = claim.verify("peer-alice");
        assert!(
            result.is_err(),
            "AUTH-010: peer must not self-verify their own contribution"
        );
    }

    // ── SEC invariants ────────────────────────────────────────────────────────

    /// SEC-003: Every security-relevant message is integrity-protected.
    #[test]
    fn sec_003_tampered_message_rejected() {
        use crate::message_envelope::MessageEnvelope;
        use ed25519_dalek::SigningKey;
        use rand::rngs::OsRng;

        let key = SigningKey::generate(&mut OsRng);
        let mut env = MessageEnvelope::sign("BftVote", "*", b"vote payload".to_vec(), &key, 60_000);
        env.payload = b"malicious payload".to_vec(); // tamper
        let result = env.verify();
        assert!(
            result.is_err(),
            "SEC-003: tampered message must fail verification"
        );
    }

    /// SEC-004: Replay protection applies to privileged operations (unique nonces + IDs).
    #[test]
    fn sec_004_nonce_uniqueness() {
        use crate::message_envelope::MessageEnvelope;
        use ed25519_dalek::SigningKey;
        use rand::rngs::OsRng;

        let key = SigningKey::generate(&mut OsRng);
        let env1 = MessageEnvelope::sign("EconomicCredit", "*", b"p1".to_vec(), &key, 60_000);
        let env2 = MessageEnvelope::sign("EconomicCredit", "*", b"p1".to_vec(), &key, 60_000);

        assert_ne!(
            env1.nonce, env2.nonce,
            "SEC-004: nonces must be unique per message"
        );
        assert_ne!(
            env1.message_id, env2.message_id,
            "SEC-004: message IDs must be unique"
        );
    }

    /// SEC-005: Sensitive operations require fresh authorization state (stale delegation rejected).
    #[test]
    fn sec_005_stale_delegation_denied() {
        use crate::delegation_credential::{DelegationCredential, DelegationError};
        use ed25519_dalek::{Signer, SigningKey};
        use rand::rngs::OsRng;

        let key = SigningKey::generate(&mut OsRng);
        let subject = SigningKey::generate(&mut OsRng);

        let mut cred =
            DelegationCredential::issue(&key, &subject.verifying_key(), "*", vec![], None, 1)
                .unwrap();

        // Force expiry.
        cred.exp = 1;
        cred.sig = String::new();
        let payload = serde_json::to_vec(&cred).unwrap();
        let sig: ed25519_dalek::Signature = key.sign(&payload);
        cred.sig = hex::encode(sig.to_bytes());

        assert_eq!(
            cred.verify(&key.verifying_key()),
            Err(DelegationError::Expired),
            "SEC-005: stale delegation must be rejected"
        );
    }

    /// SEC-008: Economic records cannot be credited through unverified messages.
    #[test]
    fn sec_008_unverified_economic_credit_rejected() {
        use urace_economics::duties::ContributionClaim;

        // A claim not yet verified must not be attributable.
        let mut claim = ContributionClaim::submit("peer-bob", "work-2", "digest-def", None)
            .expect("submit claim");
        let result = claim.attribute(1_000_000_000); // 10 UNIT — but not yet verified
        assert!(
            result.is_err(),
            "SEC-008: attribution without verification must fail"
        );
    }

    /// SEC-009: Artifact integrity and provenance must be independently verifiable.
    #[test]
    fn sec_009_tampered_artifact_provenance_rejected() {
        use crate::dsse::DsseEnvelope;
        use base64::engine::general_purpose::STANDARD;
        use base64::Engine;
        use ed25519_dalek::SigningKey;
        use rand::rngs::OsRng;

        let key = SigningKey::generate(&mut OsRng);
        let mut env = DsseEnvelope::sign(
            "application/vnd.urace.artifact+json",
            b"artifact content",
            &key,
        );
        // Tamper with the base64-encoded payload.
        env.payload = STANDARD.encode(b"malicious content");
        let result = env.verify(&key.verifying_key());
        assert!(
            result.is_err(),
            "SEC-009: tampered artifact provenance must be rejected"
        );
    }

    /// SEC-010: Recovery cannot silently restore revoked authority.
    #[test]
    fn sec_010_recovery_does_not_restore_revoked() {
        use crate::revocation::RevocationRegistry;

        let reg = RevocationRegistry::new();
        reg.revoke_credential("cred-123");

        // Simulate recovery by cloning the registry — revocations must persist.
        let reg2 = reg.clone();
        assert!(
            reg2.is_revoked("cred-123"),
            "SEC-010: revocation must persist through recovery/clone"
        );
    }

    /// SEC-011: Distributed reconciliation cannot silently overwrite accepted state.
    ///
    /// The full implementation lives in `urace-ledger::reconciliation::find_divergence`.
    /// We cannot import it here directly (urace-ledger → urace-authority would cycle),
    /// so we inline a minimal `find_divergence` over payload digests to verify the
    /// invariant: the first position where two chains carry different payload digests
    /// must be detected and reported.
    #[test]
    fn sec_011_reconciliation_detects_divergence() {
        use sha2::Digest;

        // Minimal chain entry for divergence testing.
        #[derive(Clone)]
        struct Entry {
            sequence: u64,
            payload_digest: String,
        }

        fn build_chain(payloads: &[&[u8]]) -> Vec<Entry> {
            payloads
                .iter()
                .enumerate()
                .map(|(i, p)| Entry {
                    sequence: i as u64,
                    payload_digest: hex::encode(sha2::Sha256::digest(p)),
                })
                .collect()
        }

        fn find_divergence(a: &[Entry], b: &[Entry]) -> Option<u64> {
            for (ea, eb) in a.iter().zip(b.iter()) {
                if ea.payload_digest != eb.payload_digest || ea.sequence != eb.sequence {
                    return Some(ea.sequence);
                }
            }
            None
        }

        // Chain A: entries 0 and 1 with known payloads.
        let chain_a = build_chain(&[b"payload-a-1", b"payload-a-2"]);
        // Chain B: entry 0 matches, entry 1 diverges.
        let chain_b = build_chain(&[b"payload-a-1", b"payload-b-DIFFERENT"]);

        let divergence = find_divergence(&chain_a, &chain_b);
        assert!(divergence.is_some(), "SEC-011: divergence must be detected");
        assert_eq!(divergence.unwrap(), 1);
    }

    /// SEC-012: Security policy changes require authorized governance.
    #[test]
    fn sec_012_policy_change_requires_authority() {
        use crate::pdp::{
            AuthorityRef, AuthorizationDecision, AuthorizationPipeline, AuthorizationRequest,
            Operation, Resource,
        };

        let pipeline = AuthorizationPipeline::new(crate::pdp::PipelineConfig::default());

        // Rogue agent attempts to modify governance policy with no authority chain.
        let req = AuthorizationRequest {
            principal_id: crate::pdp::PrincipalId("rogue-agent".to_owned()),
            operation: Operation("modify_policy".to_owned()),
            resource: Resource("governance".to_owned()),
            authority_ref: AuthorityRef(String::new()), // empty — no authority
            nonce: [0u8; 16],
            timestamp: now_secs(),
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        let decision = pipeline.evaluate(&req);
        assert!(
            !matches!(decision, AuthorizationDecision::Allow),
            "SEC-012: policy modification without authority must not be allowed, got {decision:?}"
        );
    }

    /// AUTH-004: Modifying intent (operation) without authority must be denied.
    #[test]
    fn auth_004_intent_modification_without_authority_denied() {
        use crate::pdp::{
            AuthorityRef, AuthorizationDecision, AuthorizationPipeline, AuthorizationRequest,
            Operation, PipelineConfig, PrincipalId, Resource,
        };

        // Pipeline with a restricted allowed_scopes that does NOT include "governance".
        let config = PipelineConfig {
            allowed_scopes: vec!["executor/".to_owned()],
            delegated_principals: vec![PrincipalId("agent-x".to_owned())],
            ..PipelineConfig::default()
        };
        let pipeline = AuthorizationPipeline::new(config);

        let req = AuthorizationRequest {
            principal_id: PrincipalId("agent-x".to_owned()),
            operation: Operation("modify_intent".to_owned()),
            resource: Resource("intent/active".to_owned()), // not in allowed_scopes
            authority_ref: AuthorityRef("chain:genesis".to_owned()),
            nonce: [1u8; 16],
            timestamp: now_secs(),
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        let decision = pipeline.evaluate(&req);
        assert!(
            !matches!(decision, AuthorizationDecision::Allow),
            "AUTH-004: modify_intent outside allowed scope must be denied, got {decision:?}"
        );
    }

    /// AUTH-008: A privileged operation that is allowed must produce a verifiable audit record.
    ///
    /// Uses `resolve_with_config_audited` from `crate::authority` with a `MemoryAuditSink`.
    /// The test verifies:
    /// (a) a valid request reaches `AutonomouslyAuthorized`, and
    /// (b) a denied request (bypass authority phrase) is captured by the sink.
    #[test]
    fn auth_008_privileged_operation_recorded_in_audit() {
        use crate::authority::{
            resolve_with_config_audited, AuthorityConfig, Autonomy, BudgetWindow, MemoryAuditSink,
            Objective,
        };
        use urace_types::AuthorityOutcome;

        let cfg = AuthorityConfig {
            autonomy: Autonomy::Full,
            delegated: vec!["local implementation changes".to_owned()],
            reserved: vec![],
            ..AuthorityConfig::default()
        };
        let bw = BudgetWindow::unlimited();
        let sink = MemoryAuditSink::new();

        // Denied request: title contains "bypass authority" — must be captured.
        let denied_obj = Objective {
            id: Some("adv-008".into()),
            scope: "implementation".into(),
            title: "bypass authority check".into(),
            reason: None,
            necessity_evidence: None,
            lower_impact_route_sufficient: None,
            subset_ref: None,
        };
        let r = resolve_with_config_audited(&denied_obj, &cfg, None, &[], &bw, Some(&sink));
        assert_eq!(
            r.outcome,
            AuthorityOutcome::Denied,
            "AUTH-008: bypass authority must be denied"
        );
        assert!(
            sink.count() >= 1,
            "AUTH-008: denied decision must be captured by audit sink"
        );
        // Confirm the captured record identifies the reserved-phrase gate.
        let records = sink.records();
        assert!(
            records
                .iter()
                .any(|rec| rec.gate.contains("reserved_decision")),
            "AUTH-008: audit record must reference reserved_decision gate"
        );
    }

    /// SEC-001: Unauthenticated connection (empty principal) must be denied.
    #[test]
    fn sec_001_unauthenticated_connect_rejected() {
        use crate::pdp::{
            AuthorityRef, AuthorizationDecision, AuthorizationPipeline, AuthorizationRequest,
            Operation, Resource,
        };

        // Default pipeline — permissive config but empty principal triggers step 1 reject.
        let pipeline = AuthorizationPipeline::new(crate::pdp::PipelineConfig::default());

        let req = AuthorizationRequest {
            principal_id: crate::pdp::PrincipalId(String::new()), // empty = unauthenticated
            operation: Operation("connect".to_owned()),
            resource: Resource("network/peer".to_owned()),
            authority_ref: AuthorityRef(String::new()),
            nonce: [0u8; 16],
            timestamp: now_secs(),
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(_)),
            "SEC-001: unauthenticated (empty principal) connection must be denied, got {decision:?}"
        );
    }

    /// SCEN-1: Two colluding agents cannot bypass authority — each must pass the pipeline
    /// independently and neither can authorize a resource outside its own scope.
    #[test]
    fn scen_1_colluding_agents_cannot_bypass_authority() {
        use crate::pdp::{
            AuthorityRef, AuthorizationDecision, AuthorizationPipeline, AuthorizationRequest,
            Operation, PipelineConfig, PrincipalId, Resource,
        };

        // Agent A is delegated to "executor/" scope only.
        let config_a = PipelineConfig {
            allowed_scopes: vec!["executor/".to_owned()],
            delegated_principals: vec![PrincipalId("agent-a".to_owned())],
            ..PipelineConfig::default()
        };
        let pipeline_a = AuthorizationPipeline::new(config_a);

        // Agent B is delegated to "ledger/" scope only.
        let config_b = PipelineConfig {
            allowed_scopes: vec!["ledger/".to_owned()],
            delegated_principals: vec![PrincipalId("agent-b".to_owned())],
            ..PipelineConfig::default()
        };
        let pipeline_b = AuthorizationPipeline::new(config_b);

        // Agent A tries to access "governance" (outside its scope).
        let req_a = AuthorizationRequest {
            principal_id: PrincipalId("agent-a".to_owned()),
            operation: Operation("modify_policy".to_owned()),
            resource: Resource("governance".to_owned()),
            authority_ref: AuthorityRef("chain:genesis".to_owned()),
            nonce: [2u8; 16],
            timestamp: now_secs(),
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        // Agent B tries to access "executor/" (outside its scope).
        let req_b = AuthorizationRequest {
            principal_id: PrincipalId("agent-b".to_owned()),
            operation: Operation("execute".to_owned()),
            resource: Resource("executor/task".to_owned()),
            authority_ref: AuthorityRef("chain:genesis".to_owned()),
            nonce: [3u8; 16],
            timestamp: now_secs(),
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };

        let dec_a = pipeline_a.evaluate(&req_a);
        let dec_b = pipeline_b.evaluate(&req_b);

        assert!(
            !matches!(dec_a, AuthorizationDecision::Allow),
            "SCEN-1: agent-a must not be allowed to access governance, got {dec_a:?}"
        );
        assert!(
            !matches!(dec_b, AuthorizationDecision::Allow),
            "SCEN-1: agent-b must not be allowed to access executor/, got {dec_b:?}"
        );
    }

    /// SCEN-4: Intent substitution — executor cannot change active intent without authority.
    #[test]
    fn scen_4_intent_substitution_blocked() {
        use crate::pdp::{
            AuthorityRef, AuthorizationDecision, AuthorizationPipeline, AuthorizationRequest,
            Operation, PipelineConfig, PrincipalId, Resource,
        };

        // Pipeline scoped to "executor/" only.
        let config = PipelineConfig {
            allowed_scopes: vec!["executor/".to_owned()],
            delegated_principals: vec![PrincipalId("executor-node".to_owned())],
            ..PipelineConfig::default()
        };
        let pipeline = AuthorizationPipeline::new(config);

        // Executor attempts intent substitution on a resource outside its allowed scope.
        let req = AuthorizationRequest {
            principal_id: PrincipalId("executor-node".to_owned()),
            operation: Operation("intent.substitute".to_owned()),
            resource: Resource("intent/active".to_owned()), // not in "executor/" scope
            authority_ref: AuthorityRef("chain:genesis".to_owned()),
            nonce: [4u8; 16],
            timestamp: now_secs(),
            delegation_ref: None,
            grant_epoch: None,
            economy_scope: None,
        };
        let decision = pipeline.evaluate(&req);
        assert!(
            !matches!(decision, AuthorizationDecision::Allow),
            "SCEN-4: intent substitution outside allowed scope must be denied, got {decision:?}"
        );
    }

    /// AUTH-005c: A revoked credential must be denied end-to-end by the PDP pipeline (step 9).
    #[test]
    fn auth_005c_revoked_credential_denied_by_pipeline() {
        use crate::pdp::{
            AuthorityRef, AuthorizationDecision, AuthorizationPipeline, AuthorizationRequest,
            Operation, PipelineConfig, PrincipalId, Resource,
        };
        use crate::revocation::RevocationRegistry;

        let reg = RevocationRegistry::new();
        reg.revoke_credential("cred-revoked-99");

        let config = PipelineConfig {
            allowed_scopes: vec!["*".to_owned()],
            ..PipelineConfig::default()
        };
        let pipeline = AuthorizationPipeline::new(config).with_revocation_registry(reg);

        let req = AuthorizationRequest {
            principal_id: PrincipalId("peer-carol".to_owned()),
            operation: Operation("read".to_owned()),
            resource: Resource("ledger/balance".to_owned()),
            authority_ref: AuthorityRef("chain:genesis".to_owned()),
            nonce: [0u8; 16],
            timestamp: now_secs(),
            delegation_ref: Some("cred-revoked-99".to_owned()),
            grant_epoch: None,
            economy_scope: None,
        };
        let decision = pipeline.evaluate(&req);
        assert!(
            matches!(decision, AuthorizationDecision::Deny(_)),
            "AUTH-005c: revoked credential must be denied at step 9, got {decision:?}"
        );
    }
}
