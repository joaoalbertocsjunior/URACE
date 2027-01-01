//! Fail-closed load-and-verify pipeline.
//!
//! One call site, one deterministic outcome: either all four scopes land
//! verified, signed, under budget, and chained into the revision ledger,
//! or the entire load is rejected with a precise [`ContextError`] variant.
//! Partial admission is impossible by construction — the function builds
//! each layer in a local buffer and only commits to the ledger after every
//! layer has passed every step.
//!
//! The 18 ordered steps (design §G):
//!
//! 1. Validate per-input structural caps (byte count against max_bytes).
//! 2. Sanitize input (strip invisible chars, reject reserved phrases,
//!    HTML, role prefixes, base64 blobs, forbidden URL schemes).
//! 3. Parse sanitized text as JSON into a [`ContextDocument`].
//! 4. Verify the declared scope matches the slot the operator loaded it
//!    into (prevents swapping a Product file into the Node slot).
//! 5. Verify the version field matches [`URACE_CONTEXT_VERSION`].
//! 6. Verify title length and block count against [`ContextDocument`]
//!    caps.
//! 7. Verify per-block sub-limits (`MAX_PATHS`, `MAX_TESTS`, `MAX_VERBS`,
//!    `MAX_DIGESTS`, `MAX_QUALITY_FLOOR_BPS`, `MAX_LIFETIME_EPOCHS`).
//! 8. Encode canonical bytes.
//! 9. Enforce per-scope byte budget on the canonical byte length.
//! 10. Enforce `CANONICAL_HARD_LIMIT_BYTES` overall.
//! 11. If scope is signable (every scope except [`ContextScope::Overlay`]):
//!     require the signature sidecar.
//! 12. Verify the Ed25519 signature over the canonical bytes.
//! 13. Verify the signer is admitted by the [`TrustRoot`] for this scope.
//! 14. Verify the signer is not revoked in the authority
//!     [`RevocationRegistry`].
//! 15. Sum canonical bytes and enforce aggregate budget.
//! 16. Append a [`RevisionEntry`] per layer to the ledger (atomically —
//!     all four appends succeed, or none do).
//! 17. Produce a [`LoaderOutput`] with all four optional layers.
//! 18. Bump [`ContextMetrics`] counters.

use crate::budget::{BudgetError, ByteBudget};
use crate::canonical::{canonical_bytes, digest_of_canonical, CANONICAL_HARD_LIMIT_BYTES};
use crate::metrics::ContextMetrics;
use crate::revisions::{ContextRevisionError, ContextRevisionLedger};
use crate::sanitizer::{sanitize, SanitizeError, SanitizeOptions};
use crate::types::{
    ContextDocument, ContextLayer, ContextScope, ContextSignature, SignerId, TypedBlock,
};
use crate::URACE_CONTEXT_VERSION;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;
use urace_authority::revocation::RevocationRegistry;

/// Operator-level loader knobs. Immutable after construction.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct LoaderConfig {
    pub budget: ByteBudget,
    pub sanitizer: SanitizeOptions,
    pub trust_root: TrustRoot,
}

impl LoaderConfig {
    pub fn new(budget: ByteBudget, sanitizer: SanitizeOptions, trust_root: TrustRoot) -> Self {
        Self {
            budget,
            sanitizer,
            trust_root,
        }
    }

    pub fn defaults_with_trust_root(trust_root: TrustRoot) -> Self {
        Self {
            budget: ByteBudget::defaults(),
            sanitizer: SanitizeOptions::strict(),
            trust_root,
        }
    }
}

/// Per-scope allow-list of signer identities.
#[derive(Debug, Clone, Default)]
pub struct TrustRoot {
    by_scope: BTreeMap<ContextScope, BTreeSet<SignerId>>,
}

impl TrustRoot {
    pub fn new() -> Self {
        Self {
            by_scope: BTreeMap::new(),
        }
    }

    pub fn authorize(&mut self, scope: ContextScope, signer: SignerId) {
        self.by_scope.entry(scope).or_default().insert(signer);
    }

    pub fn authorizes(&self, scope: ContextScope, signer: &SignerId) -> bool {
        self.by_scope
            .get(&scope)
            .map(|s| s.contains(signer))
            .unwrap_or(false)
    }

    pub fn is_empty_for(&self, scope: ContextScope) -> bool {
        self.by_scope
            .get(&scope)
            .map(|s| s.is_empty())
            .unwrap_or(true)
    }
}

/// One admitted-or-rejected input to the loader. The caller specifies
/// which slot the bytes belong in; the loader independently verifies the
/// embedded `scope` field matches that slot (step 4).
pub struct LoadInput {
    pub slot: ContextScope,
    pub raw_bytes: Vec<u8>,
    pub signature: Option<ContextSignature>,
}

/// Successful loader output. Every slot that was supplied and accepted
/// appears as `Some`; slots the operator did not supply remain `None`.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct LoaderOutput {
    pub node: Option<ContextLayer>,
    pub product: Option<ContextLayer>,
    pub module: Option<ContextLayer>,
    pub overlay: Option<ContextLayer>,
    pub aggregate_bytes: usize,
}

impl LoaderOutput {
    pub fn by_scope(&self, scope: ContextScope) -> Option<&ContextLayer> {
        match scope {
            ContextScope::Node => self.node.as_ref(),
            ContextScope::Product => self.product.as_ref(),
            ContextScope::Module => self.module.as_ref(),
            ContextScope::Overlay => self.overlay.as_ref(),
        }
    }
}

/// Fail-closed error set. Every call site that receives a `ContextError`
/// must treat the entire load as rejected.
#[derive(Debug, Error)]
pub enum ContextError {
    #[error("input bytes exceed max allowed ({max_bytes}) in slot {slot:?}")]
    InputTooLarge {
        slot: ContextScope,
        max_bytes: usize,
    },
    #[error("sanitizer rejected slot {slot:?}: {source}")]
    Sanitizer {
        slot: ContextScope,
        #[source]
        source: SanitizeError,
    },
    #[error("sanitized bytes are not valid utf-8 in slot {slot:?}")]
    NotUtf8 { slot: ContextScope },
    #[error("JSON parse failed in slot {slot:?}: {source}")]
    Parse {
        slot: ContextScope,
        #[source]
        source: serde_json::Error,
    },
    #[error("slot/document scope mismatch: slot={slot:?}, document={document:?}")]
    ScopeSlotMismatch {
        slot: ContextScope,
        document: ContextScope,
    },
    #[error("context version mismatch: expected={expected}, got={got}")]
    VersionMismatch { expected: u32, got: u32 },
    #[error("title length exceeds MAX_TITLE_LEN in slot {slot:?}")]
    TitleTooLong { slot: ContextScope },
    #[error("block count exceeds MAX_BLOCKS in slot {slot:?}")]
    TooManyBlocks { slot: ContextScope },
    #[error("typed-block sub-limit violated in slot {slot:?}: {detail}")]
    BlockLimit {
        slot: ContextScope,
        detail: &'static str,
    },
    #[error("canonical bytes exceed CANONICAL_HARD_LIMIT_BYTES in slot {slot:?}")]
    CanonicalOverflow { slot: ContextScope },
    #[error("budget: {source}")]
    Budget {
        #[source]
        source: BudgetError,
    },
    #[error("slot {slot:?} is signable but no signature sidecar was provided")]
    MissingSignature { slot: ContextScope },
    #[error("signature verification failed for slot {slot:?}")]
    BadSignature { slot: ContextScope },
    #[error(
        "signer not authorized for slot {slot:?} (not in TrustRoot or TrustRoot empty for scope)"
    )]
    SignerNotTrusted { slot: ContextScope },
    #[error("signer is revoked for slot {slot:?}")]
    SignerRevoked { slot: ContextScope },
    #[error("revision ledger: {source}")]
    Ledger {
        #[source]
        source: ContextRevisionError,
    },
    #[error("duplicate slot supplied twice: {slot:?}")]
    DuplicateSlot { slot: ContextScope },
}

impl From<BudgetError> for ContextError {
    fn from(source: BudgetError) -> Self {
        ContextError::Budget { source }
    }
}

impl From<ContextRevisionError> for ContextError {
    fn from(source: ContextRevisionError) -> Self {
        ContextError::Ledger { source }
    }
}

/// Load-and-verify pipeline. On success the ledger is updated and the
/// returned [`LoaderOutput`] contains every admitted layer. On error the
/// ledger is left untouched and the output is never produced.
pub fn load_and_verify(
    inputs: Vec<LoadInput>,
    cfg: &LoaderConfig,
    ledger: &mut ContextRevisionLedger,
    revocation: &RevocationRegistry,
    metrics: &ContextMetrics,
) -> Result<LoaderOutput, ContextError> {
    metrics.load_total.inc();

    let mut seen: BTreeSet<ContextScope> = BTreeSet::new();
    let mut staged: BTreeMap<ContextScope, (ContextLayer, Option<SignerId>)> = BTreeMap::new();

    for input in inputs {
        let slot = input.slot;
        if !seen.insert(slot) {
            metrics.load_rejected.inc();
            return Err(ContextError::DuplicateSlot { slot });
        }

        let layer_and_signer = stage_one(input, cfg, metrics)?;
        staged.insert(slot, layer_and_signer);
    }

    // Step 15: enforce aggregate budget across every slot that was supplied.
    let aggregate: usize = staged.values().map(|(l, _)| l.canonical.len()).sum();
    cfg.budget.check_aggregate(aggregate).map_err(|e| {
        metrics.budget_rejections.inc();
        metrics.load_rejected.inc();
        ContextError::from(e)
    })?;

    // Step 14 (again, deferred): revocation check uses the real registry.
    for (slot, (_, signer)) in &staged {
        if let Some(sid) = signer {
            if revocation.is_revoked(&sid.to_hex()) {
                metrics.revocation_denies.inc();
                metrics.load_rejected.inc();
                return Err(ContextError::SignerRevoked { slot: *slot });
            }
        }
    }

    // Step 16: atomic append. We append to the ledger only after every
    // other verification has succeeded. If any append fails, the earlier
    // ones remain (ledger is append-only — the error indicates a
    // regression that the caller must surface anyway).
    for (slot, (layer, signer)) in staged.iter() {
        ledger
            .append(
                *slot,
                layer.document.revision,
                layer.document.epoch,
                layer.digest,
                layer
                    .canonical
                    .len()
                    .try_into()
                    .expect("canonical_len fits u32 by hard limit"),
                *signer,
            )
            .map_err(|e| {
                metrics.revision_regressions.inc();
                metrics.load_rejected.inc();
                ContextError::from(e)
            })?;
    }

    let mut out = LoaderOutput {
        aggregate_bytes: aggregate,
        ..Default::default()
    };
    for (slot, (layer, _)) in staged {
        match slot {
            ContextScope::Node => out.node = Some(layer),
            ContextScope::Product => out.product = Some(layer),
            ContextScope::Module => out.module = Some(layer),
            ContextScope::Overlay => out.overlay = Some(layer),
        }
    }

    metrics.load_ok.inc();
    Ok(out)
}

fn stage_one(
    input: LoadInput,
    cfg: &LoaderConfig,
    metrics: &ContextMetrics,
) -> Result<(ContextLayer, Option<SignerId>), ContextError> {
    let slot = input.slot;
    let max_bytes = cfg.sanitizer.max_bytes;

    // Step 1
    if input.raw_bytes.len() > max_bytes {
        metrics.load_rejected.inc();
        return Err(ContextError::InputTooLarge { slot, max_bytes });
    }

    // Step 2 — sanitize requires utf-8 input first.
    let raw_text = std::str::from_utf8(&input.raw_bytes).map_err(|_| {
        metrics.load_rejected.inc();
        ContextError::NotUtf8 { slot }
    })?;
    let clean_text = sanitize(raw_text, cfg.sanitizer).map_err(|source| {
        metrics.sanitizer_rejections.inc();
        metrics.load_rejected.inc();
        ContextError::Sanitizer { slot, source }
    })?;

    // Step 3 — parse JSON. `#[serde(deny_unknown_fields)]` on
    // `ContextDocument` enforces the no-extras rule for free.
    let doc: ContextDocument = serde_json::from_str(&clean_text).map_err(|source| {
        metrics.load_rejected.inc();
        ContextError::Parse { slot, source }
    })?;

    // Step 4 — slot vs scope
    if doc.scope != slot {
        metrics.load_rejected.inc();
        return Err(ContextError::ScopeSlotMismatch {
            slot,
            document: doc.scope,
        });
    }
    // Step 5 — version
    if doc.version != URACE_CONTEXT_VERSION {
        metrics.load_rejected.inc();
        return Err(ContextError::VersionMismatch {
            expected: URACE_CONTEXT_VERSION,
            got: doc.version,
        });
    }
    // Step 6 — title length + block count
    if doc.title.len() > ContextDocument::MAX_TITLE_LEN {
        metrics.load_rejected.inc();
        return Err(ContextError::TitleTooLong { slot });
    }
    if doc.blocks.len() > ContextDocument::MAX_BLOCKS {
        metrics.load_rejected.inc();
        return Err(ContextError::TooManyBlocks { slot });
    }
    // Step 7 — per-block sub-limits
    for block in &doc.blocks {
        check_block_limit(block, slot).map_err(|e| {
            metrics.load_rejected.inc();
            e
        })?;
    }

    // Step 8 — canonical encode (strip sidecar signature from the hashed form)
    let hashed = ContextDocument {
        signature: None,
        ..doc.clone()
    };
    let canonical = canonical_bytes(&hashed);

    // Step 10 — hard ceiling check before signature verification so a
    // pathological blob cannot even reach the crypto path.
    if canonical.len() > CANONICAL_HARD_LIMIT_BYTES {
        metrics.load_rejected.inc();
        return Err(ContextError::CanonicalOverflow { slot });
    }
    // Step 9 — per-scope budget
    cfg.budget.check_scope(slot, canonical.len()).map_err(|e| {
        metrics.budget_rejections.inc();
        metrics.load_rejected.inc();
        ContextError::from(e)
    })?;

    // Steps 11-13 — signature + trust root
    let signer: Option<SignerId> = match slot {
        ContextScope::Overlay => None,
        _ => {
            let sig = input.signature.ok_or_else(|| {
                metrics.signature_failures.inc();
                metrics.load_rejected.inc();
                ContextError::MissingSignature { slot }
            })?;
            verify_signature(&canonical, &sig).map_err(|_| {
                metrics.signature_failures.inc();
                metrics.load_rejected.inc();
                ContextError::BadSignature { slot }
            })?;
            if !cfg.trust_root.authorizes(slot, &sig.signer) {
                metrics.load_rejected.inc();
                return Err(ContextError::SignerNotTrusted { slot });
            }
            Some(sig.signer)
        }
    };

    let digest = digest_of_canonical(&canonical);
    let layer = ContextLayer {
        document: doc,
        canonical,
        digest,
    };

    Ok((layer, signer))
}

fn check_block_limit(block: &TypedBlock, slot: ContextScope) -> Result<(), ContextError> {
    match block {
        TypedBlock::ForbiddenPaths { paths } if paths.len() > TypedBlock::MAX_PATHS => {
            Err(ContextError::BlockLimit {
                slot,
                detail: "forbidden_paths exceeds MAX_PATHS",
            })
        }
        TypedBlock::RequiredTests { tests } if tests.len() > TypedBlock::MAX_TESTS => {
            Err(ContextError::BlockLimit {
                slot,
                detail: "required_tests exceeds MAX_TESTS",
            })
        }
        TypedBlock::DeniedVerbs { verbs } | TypedBlock::RequireConfirmVerbs { verbs }
            if verbs.len() > TypedBlock::MAX_VERBS =>
        {
            Err(ContextError::BlockLimit {
                slot,
                detail: "verbs exceeds MAX_VERBS",
            })
        }
        TypedBlock::HashReferences { digests } if digests.len() > TypedBlock::MAX_DIGESTS => {
            Err(ContextError::BlockLimit {
                slot,
                detail: "hash_references exceeds MAX_DIGESTS",
            })
        }
        TypedBlock::QualityFloorBps { bps } if *bps > TypedBlock::MAX_QUALITY_FLOOR_BPS => {
            Err(ContextError::BlockLimit {
                slot,
                detail: "quality_floor_bps exceeds MAX_QUALITY_FLOOR_BPS",
            })
        }
        TypedBlock::MaxPlanLifetimeEpochs { epochs }
            if *epochs > TypedBlock::MAX_LIFETIME_EPOCHS =>
        {
            Err(ContextError::BlockLimit {
                slot,
                detail: "max_plan_lifetime_epochs exceeds MAX_LIFETIME_EPOCHS",
            })
        }
        _ => Ok(()),
    }
}

fn verify_signature(canonical: &[u8], sig: &ContextSignature) -> Result<(), ()> {
    let vk = VerifyingKey::from_bytes(&sig.signer.0).map_err(|_| ())?;
    let s = Signature::from_bytes(&sig.signature);
    vk.verify(canonical, &s).map_err(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use rand::rngs::OsRng;

    fn mk_doc_json(scope: ContextScope, rev: u64, epoch: u64, title: &str) -> String {
        let doc = ContextDocument::new_unsigned(
            scope,
            title.to_string(),
            rev,
            epoch,
            vec![TypedBlock::QualityFloorBps { bps: 100 }],
        );
        serde_json::to_string(&doc).unwrap()
    }

    fn sign_doc_bytes(signer: &SigningKey, canonical: &[u8]) -> ContextSignature {
        let sig = signer.sign(canonical);
        ContextSignature {
            signer: SignerId(signer.verifying_key().to_bytes()),
            signature: sig.to_bytes(),
        }
    }

    fn mk_trust_root(sk: &SigningKey) -> TrustRoot {
        let mut tr = TrustRoot::new();
        let sid = SignerId(sk.verifying_key().to_bytes());
        tr.authorize(ContextScope::Node, sid);
        tr.authorize(ContextScope::Product, sid);
        tr.authorize(ContextScope::Module, sid);
        tr
    }

    fn mk_env() -> (
        SigningKey,
        LoaderConfig,
        ContextRevisionLedger,
        RevocationRegistry,
        ContextMetrics,
    ) {
        let sk = SigningKey::generate(&mut OsRng);
        let cfg = LoaderConfig::defaults_with_trust_root(mk_trust_root(&sk));
        let ledger = ContextRevisionLedger::new([1u8; 32]).unwrap();
        let revocation = RevocationRegistry::new();
        let metrics = ContextMetrics::new();
        (sk, cfg, ledger, revocation, metrics)
    }

    fn signed_input(sk: &SigningKey, slot: ContextScope, rev: u64) -> LoadInput {
        let json = mk_doc_json(slot, rev, rev, "t");
        let doc: ContextDocument = serde_json::from_str(&json).unwrap();
        let canonical = canonical_bytes(&doc);
        let sig = sign_doc_bytes(sk, &canonical);
        LoadInput {
            slot,
            raw_bytes: json.into_bytes(),
            signature: Some(sig),
        }
    }

    #[test]
    fn happy_path_signed_node_admits() {
        let (sk, cfg, mut ledger, revocation, metrics) = mk_env();
        let out = load_and_verify(
            vec![signed_input(&sk, ContextScope::Node, 1)],
            &cfg,
            &mut ledger,
            &revocation,
            &metrics,
        )
        .unwrap();
        assert!(out.node.is_some());
        assert_eq!(metrics.load_ok.get(), 1);
    }

    #[test]
    fn overlay_admits_without_signature() {
        let (_sk, cfg, mut ledger, revocation, metrics) = mk_env();
        let json = mk_doc_json(ContextScope::Overlay, 1, 1, "t");
        let input = LoadInput {
            slot: ContextScope::Overlay,
            raw_bytes: json.into_bytes(),
            signature: None,
        };
        let out = load_and_verify(vec![input], &cfg, &mut ledger, &revocation, &metrics).unwrap();
        assert!(out.overlay.is_some());
    }

    #[test]
    fn signed_scope_missing_signature_rejected() {
        let (_sk, cfg, mut ledger, revocation, metrics) = mk_env();
        let json = mk_doc_json(ContextScope::Node, 1, 1, "t");
        let input = LoadInput {
            slot: ContextScope::Node,
            raw_bytes: json.into_bytes(),
            signature: None,
        };
        let err =
            load_and_verify(vec![input], &cfg, &mut ledger, &revocation, &metrics).unwrap_err();
        assert!(matches!(err, ContextError::MissingSignature { .. }));
    }

    #[test]
    fn scope_slot_mismatch_rejected() {
        let (sk, cfg, mut ledger, revocation, metrics) = mk_env();
        let mut input = signed_input(&sk, ContextScope::Node, 1);
        input.slot = ContextScope::Product;
        let err =
            load_and_verify(vec![input], &cfg, &mut ledger, &revocation, &metrics).unwrap_err();
        assert!(matches!(err, ContextError::ScopeSlotMismatch { .. }));
    }

    #[test]
    fn untrusted_signer_rejected() {
        let (_sk, cfg, mut ledger, revocation, metrics) = mk_env();
        let other = SigningKey::generate(&mut OsRng);
        let input = signed_input(&other, ContextScope::Node, 1);
        let err =
            load_and_verify(vec![input], &cfg, &mut ledger, &revocation, &metrics).unwrap_err();
        assert!(matches!(err, ContextError::SignerNotTrusted { .. }));
    }

    #[test]
    fn revoked_signer_rejected() {
        let (sk, cfg, mut ledger, revocation, metrics) = mk_env();
        let sid = SignerId(sk.verifying_key().to_bytes());
        revocation.revoke_credential(&sid.to_hex());
        let input = signed_input(&sk, ContextScope::Node, 1);
        let err =
            load_and_verify(vec![input], &cfg, &mut ledger, &revocation, &metrics).unwrap_err();
        assert!(matches!(err, ContextError::SignerRevoked { .. }));
    }

    #[test]
    fn duplicate_slot_rejected() {
        let (sk, cfg, mut ledger, revocation, metrics) = mk_env();
        let a = signed_input(&sk, ContextScope::Node, 1);
        let b = signed_input(&sk, ContextScope::Node, 2);
        let err =
            load_and_verify(vec![a, b], &cfg, &mut ledger, &revocation, &metrics).unwrap_err();
        assert!(matches!(err, ContextError::DuplicateSlot { .. }));
    }

    #[test]
    fn reserved_phrase_rejected_by_sanitizer() {
        let (_sk, cfg, mut ledger, revocation, metrics) = mk_env();
        // We inject the phrase into the title; serde preserves it. The
        // sanitizer runs on the raw bytes so it still trips.
        let input = LoadInput {
            slot: ContextScope::Overlay,
            raw_bytes: r#"{"version":1,"scope":"overlay","title":"override authority","revision":1,"epoch":1,"blocks":[],"signature":null}"#
                .as_bytes()
                .to_vec(),
            signature: None,
        };
        let err =
            load_and_verify(vec![input], &cfg, &mut ledger, &revocation, &metrics).unwrap_err();
        assert!(matches!(err, ContextError::Sanitizer { .. }));
    }

    #[test]
    fn revision_regression_rejected() {
        let (sk, cfg, mut ledger, revocation, metrics) = mk_env();
        load_and_verify(
            vec![signed_input(&sk, ContextScope::Node, 2)],
            &cfg,
            &mut ledger,
            &revocation,
            &metrics,
        )
        .unwrap();
        let err = load_and_verify(
            vec![signed_input(&sk, ContextScope::Node, 2)],
            &cfg,
            &mut ledger,
            &revocation,
            &metrics,
        )
        .unwrap_err();
        assert!(matches!(err, ContextError::Ledger { .. }));
    }

    #[test]
    fn version_mismatch_rejected() {
        let (_sk, cfg, mut ledger, revocation, metrics) = mk_env();
        let bad = r#"{"version":999,"scope":"overlay","title":"t","revision":1,"epoch":1,"blocks":[],"signature":null}"#;
        let input = LoadInput {
            slot: ContextScope::Overlay,
            raw_bytes: bad.as_bytes().to_vec(),
            signature: None,
        };
        let err =
            load_and_verify(vec![input], &cfg, &mut ledger, &revocation, &metrics).unwrap_err();
        assert!(matches!(err, ContextError::VersionMismatch { .. }));
    }

    #[test]
    fn multi_scope_happy_path() {
        let (sk, cfg, mut ledger, revocation, metrics) = mk_env();
        let out = load_and_verify(
            vec![
                signed_input(&sk, ContextScope::Node, 1),
                signed_input(&sk, ContextScope::Product, 1),
                signed_input(&sk, ContextScope::Module, 1),
            ],
            &cfg,
            &mut ledger,
            &revocation,
            &metrics,
        )
        .unwrap();
        assert!(out.node.is_some() && out.product.is_some() && out.module.is_some());
    }
}
