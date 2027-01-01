//! Phase 2.5b — Credential-aware intake pre-pass.
//!
//! Every freeform prompt flows through [`redact_and_ingest`] BEFORE the audit
//! journal hashes it. The function:
//!
//! 1. Scans the raw prompt with the broker-owned [`CredentialDetector`].
//! 2. Hands each detected span to the [`CredentialBroker`] under an
//!    `AuthorizationDecision` — the broker seals the plaintext and emits an
//!    `Ingested` audit event under its own HMAC chain.
//! 3. Returns the redacted prompt (credential spans replaced with
//!    `[REDACTED:<variant>]`) + the hash of that redacted bytes, so downstream
//!    [`AuditJournal`](crate::audit_journal) chains only the sanitized form.
//!
//! Dedup across replay: the broker keys its intake-side dedup on the pair
//! `(sha256(raw_prompt), fingerprint(span))`, so the same credential embedded
//! in the same prompt is never re-ingested. The caller passes the raw-prompt
//! hash for that purpose; the journal still records only the redacted hash.
//!
//! Fail-closed: a broker rejection short-circuits intake. The prompt never
//! lands in the journal if any detected span cannot be sealed.

use sha2::{Digest, Sha256};
use urace_authority::AuthorizationDecision;
use urace_credential_broker::{
    BrokerError, CredentialBroker, CredentialId, DetectedSpan, DetectorHit,
};

/// Replacement tag emitted by [`redact_and_ingest`] for every detected span.
/// Callers may match on the enum discriminant for metrics / telemetry without
/// re-scanning the redacted string.
pub const REDACTION_TAG_PREFIX: &str = "[REDACTED:";
pub const REDACTION_TAG_SUFFIX: &str = "]";

/// Outcome of the credential-aware intake pre-pass.
#[derive(Debug, Clone)]
pub struct IntakeRedaction {
    /// The prompt with every detected credential span replaced by a tag.
    /// Safe to pass to downstream parsers + the audit journal.
    pub redacted_prompt: String,
    /// sha256 of `redacted_prompt`, hex-encoded. Use as the journal's
    /// `prompt_hash_hex` so the chain never binds plaintext credentials.
    pub redacted_prompt_hash_hex: String,
    /// sha256 of the raw (un-redacted) prompt, hex-encoded. Used for
    /// broker-side dedup only — never emitted to the journal.
    pub raw_prompt_hash_hex: String,
    /// One entry per detected span (sorted by `(start, end)`).
    pub hits: Vec<DetectorHit>,
    /// Broker-assigned `CredentialId` per hit, in the same order as `hits`.
    /// A span that was de-duplicated against a prior ingest yields `None`.
    pub ingested: Vec<Option<CredentialId>>,
}

#[derive(Debug, thiserror::Error)]
pub enum IntakeRedactionError {
    #[error("broker rejected credential ingest: {0}")]
    Broker(#[from] BrokerError),
}

/// Scan `prompt`, hand every detected span to `broker`, return the redacted
/// prompt + the hashes both sides need.
///
/// Fail-closed: any broker error aborts the pass. The caller must not pass the
/// original `prompt` to the audit journal on error — the detector may have run
/// only partially.
///
/// `subject` is the role / adapter / SPIFFE id that initiated the prompt; it
/// propagates into the broker's audit event. `decision` is the authority
/// decision for the intake operation itself (not for the surrounding verbs).
pub fn redact_and_ingest(
    prompt: &str,
    broker: &CredentialBroker,
    subject: &str,
    decision: &AuthorizationDecision,
    epoch: u64,
) -> Result<IntakeRedaction, IntakeRedactionError> {
    let detector = broker.detector();
    let raw_prompt_hash_hex = sha256_hex(prompt.as_bytes());

    let hits = detector.scan(prompt);
    let mut ingested: Vec<Option<CredentialId>> = Vec::with_capacity(hits.len());

    for hit in &hits {
        let plaintext = &prompt.as_bytes()[hit.start..hit.end];
        match broker.ingest_from_intake(
            &raw_prompt_hash_hex,
            hit,
            plaintext,
            subject,
            decision,
            epoch,
        ) {
            Ok(id) => ingested.push(Some(id)),
            Err(BrokerError::IngestReplay) => ingested.push(None),
            Err(other) => return Err(IntakeRedactionError::Broker(other)),
        }
    }

    let redacted_prompt = render_redacted(prompt, &hits);
    let redacted_prompt_hash_hex = sha256_hex(redacted_prompt.as_bytes());

    Ok(IntakeRedaction {
        redacted_prompt,
        redacted_prompt_hash_hex,
        raw_prompt_hash_hex,
        hits,
        ingested,
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

fn render_redacted(prompt: &str, hits: &[DetectorHit]) -> String {
    if hits.is_empty() {
        return prompt.to_owned();
    }
    // Collapse overlapping spans deterministically — mirrors the detector's own
    // `redact` merger so (start, end) pairs stay stable even when regexes
    // return overlapping matches.
    let mut merged: Vec<(usize, usize, DetectedSpan)> = Vec::new();
    for h in hits {
        if let Some(last) = merged.last_mut() {
            if h.start <= last.1 {
                last.1 = last.1.max(h.end);
                continue;
            }
        }
        merged.push((h.start, h.end, h.variant));
    }
    let mut out = String::with_capacity(prompt.len());
    let mut cursor = 0usize;
    for (s, e, variant) in merged {
        out.push_str(&prompt[cursor..s]);
        out.push_str(REDACTION_TAG_PREFIX);
        out.push_str(variant_tag(variant));
        out.push_str(REDACTION_TAG_SUFFIX);
        cursor = e;
    }
    out.push_str(&prompt[cursor..]);
    out
}

fn variant_tag(v: DetectedSpan) -> &'static str {
    match v {
        DetectedSpan::OpenAiOrAnthropicKey => "openai_or_anthropic_key",
        DetectedSpan::AwsAccessKeyId => "aws_access_key_id",
        DetectedSpan::GithubPat => "github_pat",
        DetectedSpan::BearerToken => "bearer_token",
        DetectedSpan::PemPrivateKey => "pem_private_key",
        DetectedSpan::Jwt => "jwt",
        DetectedSpan::SlackToken => "slack_token",
        DetectedSpan::HighEntropyHex => "high_entropy_hex",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use urace_credential_broker::{
        derive_master_key, Argon2Params, AuditSink, CredentialPolicy, HmacChainedAuditSink,
        NullHookDispatcher, SealedRoot,
    };

    fn boot() -> (
        CredentialBroker,
        Arc<HmacChainedAuditSink>,
        Arc<NullHookDispatcher>,
    ) {
        let audit = Arc::new(HmacChainedAuditSink::new(b"intake-key".to_vec()));
        let hooks = Arc::new(NullHookDispatcher::new());
        let broker = CredentialBroker::new(audit.clone(), hooks.clone());
        let root = SealedRoot::new_random(Argon2Params {
            m_cost: 8192,
            t_cost: 2,
            p_cost: 1,
        });
        let key = derive_master_key("pass", &root).unwrap();
        broker.bootstrap(key);
        (broker, audit, hooks)
    }

    fn allow_subject() -> (&'static str, AuthorizationDecision) {
        ("intake", AuthorizationDecision::Allow)
    }

    #[test]
    fn clean_prompt_passes_through_unchanged() {
        let (broker, audit, _) = boot();
        let (subject, decision) = allow_subject();
        let out = redact_and_ingest(
            "please summarize the paper on URACE economics",
            &broker,
            subject,
            &decision,
            1,
        )
        .unwrap();
        assert_eq!(
            out.redacted_prompt,
            "please summarize the paper on URACE economics"
        );
        assert!(out.hits.is_empty());
        assert!(out.ingested.is_empty());
        // No credential ingested → audit journal untouched.
        assert_eq!(audit.len(), 0);
    }

    #[test]
    fn credential_spans_redacted_and_ingested() {
        let (broker, audit, _) = boot();
        let (subject, decision) = allow_subject();
        let prompt = "deploy with sk-abcdefghij0123456789ZZZZ and AKIAIOSFODNN7EXAMPLE now";
        let out = redact_and_ingest(prompt, &broker, subject, &decision, 7).unwrap();
        // Both spans replaced.
        assert!(out
            .redacted_prompt
            .contains("[REDACTED:openai_or_anthropic_key]"));
        assert!(out.redacted_prompt.contains("[REDACTED:aws_access_key_id]"));
        assert!(!out.redacted_prompt.contains("sk-abc"));
        assert!(!out.redacted_prompt.contains("AKIA"));
        // Two hits, two broker ingests.
        assert_eq!(out.hits.len(), 2);
        assert_eq!(out.ingested.len(), 2);
        assert!(out.ingested.iter().all(|i| i.is_some()));
        // Broker emitted one Ingested event per span.
        assert_eq!(audit.len(), 2);
    }

    #[test]
    fn redacted_hash_differs_from_raw_hash_when_redacted() {
        let (broker, _, _) = boot();
        let (subject, decision) = allow_subject();
        let prompt = "key: sk-abcdefghij0123456789ZZZZ";
        let out = redact_and_ingest(prompt, &broker, subject, &decision, 1).unwrap();
        assert_ne!(out.redacted_prompt_hash_hex, out.raw_prompt_hash_hex);
    }

    #[test]
    fn replay_same_prompt_dedups_on_broker_side() {
        let (broker, audit, _) = boot();
        let (subject, decision) = allow_subject();
        let prompt = "token = sk-abcdefghij0123456789ZZZZ";
        let a = redact_and_ingest(prompt, &broker, subject, &decision, 1).unwrap();
        let b = redact_and_ingest(prompt, &broker, subject, &decision, 2).unwrap();
        // First pass ingested; second pass saw a replay → None.
        assert!(a.ingested[0].is_some());
        assert_eq!(b.ingested[0], None);
        // Journal grew by exactly one Ingested event (first pass only).
        assert_eq!(audit.len(), 1);
    }

    #[test]
    fn redaction_is_deterministic_byte_identical() {
        let (broker_a, _, _) = boot();
        let (broker_b, _, _) = boot();
        let (subject, decision) = allow_subject();
        let prompt = "pair sk-abcdefghij0123456789ZZZZ AKIAIOSFODNN7EXAMPLE";
        let a = redact_and_ingest(prompt, &broker_a, subject, &decision, 1).unwrap();
        let b = redact_and_ingest(prompt, &broker_b, subject, &decision, 1).unwrap();
        assert_eq!(a.redacted_prompt, b.redacted_prompt);
        assert_eq!(a.redacted_prompt_hash_hex, b.redacted_prompt_hash_hex);
        assert_eq!(a.raw_prompt_hash_hex, b.raw_prompt_hash_hex);
    }

    #[test]
    fn deny_decision_aborts_entire_pass() {
        let (broker, audit, _) = boot();
        let prompt = "key sk-abcdefghij0123456789ZZZZ";
        let err = redact_and_ingest(
            prompt,
            &broker,
            "intake",
            &AuthorizationDecision::Deny("no credentials in intake".into()),
            1,
        )
        .unwrap_err();
        assert!(matches!(
            err,
            IntakeRedactionError::Broker(BrokerError::AuthorityDenied(_))
        ));
        // Journal must stay empty — no partial state.
        assert_eq!(audit.len(), 0);
    }

    #[test]
    fn overlapping_spans_collapse_in_rendered_output() {
        let (broker, _, _) = boot();
        let (subject, decision) = allow_subject();
        // A high-entropy-hex pattern overlaps with jwt / openai regexes
        // depending on input; this test only pins that the renderer never
        // double-emits a REDACTED tag for overlapping bytes.
        let prompt = "deadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeef";
        let out = redact_and_ingest(prompt, &broker, subject, &decision, 1).unwrap();
        let count = out.redacted_prompt.matches(REDACTION_TAG_PREFIX).count();
        // Exactly one merged redaction span, regardless of how many raw hits
        // the detector produced.
        assert_eq!(count, 1);
    }

    #[test]
    fn install_policy_is_not_required_for_intake_ingest() {
        // `ingest_from_intake` explicitly skips the per-cred policy check —
        // intake creates `intake:*` ids on the fly. Verify that calling
        // redact_and_ingest on a prompt with credentials succeeds even when
        // `PolicyRegistry` is empty.
        let (broker, _, _) = boot();
        assert!(broker.is_bootstrapped());
        let (subject, decision) = allow_subject();
        let out = redact_and_ingest(
            "key sk-abcdefghij0123456789ZZZZ",
            &broker,
            subject,
            &decision,
            1,
        )
        .unwrap();
        assert_eq!(out.hits.len(), 1);
        assert!(out.ingested[0].is_some());
        let _ = (CredentialPolicy {
            version: 1,
            ttl_epochs: 1,
            allowed_subjects: BTreeSet::new(),
            scope: BTreeSet::new(),
            delegation_depth: 1,
            rotation_cadence_epochs: 100,
            lease_rate_limit_per_epoch: 0,
        },);
    }
}
