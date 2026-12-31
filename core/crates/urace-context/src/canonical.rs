//! Deterministic canonical byte encoding for [`ContextDocument`].
//!
//! Encoding rules (design §C):
//!
//! * Domain-separated: every byte stream begins with
//!   [`CONTEXT_DOCUMENT_DOMAIN`] followed by [`CONTEXT_DOCUMENT_VERSION`] so
//!   that signatures over context documents cannot be confused with any
//!   other signed envelope in the system.
//! * Length-prefix only: all variable-length fields are preceded by a
//!   little-endian length prefix (`u16` for byte-strings, `u32` for block
//!   counts). No whitespace, no JSON, no separators — a single changed
//!   byte produces a single changed digest.
//! * Integer-only: all numeric fields are little-endian fixed-width
//!   integers. No floating point ever reaches canonical bytes.
//! * Block-ordering: blocks are emitted in document order; the loader is
//!   responsible for enforcing a stable canonical order before signing.
//! * Signature excluded: [`canonical_bytes`] never writes the document
//!   signature; it is the message that gets signed, not a container for a
//!   signature. [`signed_bytes`] is a separate helper used only when
//!   re-serializing a signed document for storage.
//!
//! The digest is a 32-byte SHA-256 over the full canonical byte stream.

use crate::types::{AuditModeHint, ContextDocument, ContextScope, Digest32, TypedBlock};
use sha2::{Digest as _, Sha256};

/// Domain-separation tag for every context-document hash and signature.
pub const CONTEXT_DOCUMENT_DOMAIN: &[u8] = b"urace.context.doc.v1";

/// Canonical byte format version. Bump on any incompatible change to the
/// encoding below.
pub const CONTEXT_DOCUMENT_VERSION: u32 = 1;

/// Hard upper bound on the encoded byte length. Any document whose canonical
/// bytes exceed this is rejected at load (defence-in-depth above the per-scope
/// budget).
pub const CANONICAL_HARD_LIMIT_BYTES: usize = 32_768;

/// Variant tags (one byte each). These are part of the wire format: never
/// renumber without bumping [`CONTEXT_DOCUMENT_VERSION`].
const TAG_FORBIDDEN_PATHS: u8 = 0;
const TAG_REQUIRED_TESTS: u8 = 1;
const TAG_AUDIT_MODE_DEFAULT: u8 = 2;
const TAG_QUALITY_FLOOR_BPS: u8 = 3;
const TAG_MAX_PLAN_LIFETIME: u8 = 4;
const TAG_DENIED_VERBS: u8 = 5;
const TAG_REQUIRE_CONFIRM_VERBS: u8 = 6;
const TAG_HASH_REFERENCES: u8 = 7;

/// Audit-mode rank byte. Part of wire format.
const AUDIT_MODE_STANDARD: u8 = 0;
const AUDIT_MODE_PESSIMIST: u8 = 1;
const AUDIT_MODE_ADVERSARIAL: u8 = 2;

/// Encode the full canonical byte stream for `doc`. This is the message that
/// Ed25519 signs. It never includes the signature itself.
pub fn canonical_bytes(doc: &ContextDocument) -> Vec<u8> {
    // Reserve a sensible upper bound to avoid repeated reallocs. 1 KiB fits
    // every well-formed document under the smallest scope budget.
    let mut out = Vec::with_capacity(1024);

    // Domain tag — length-prefix even though the constant is fixed, so that
    // future domain tags of different length do not collide.
    write_bytes(&mut out, CONTEXT_DOCUMENT_DOMAIN);
    out.extend_from_slice(&CONTEXT_DOCUMENT_VERSION.to_le_bytes());

    // Document-level fields.
    out.extend_from_slice(&doc.version.to_le_bytes());
    out.push(scope_rank(doc.scope));
    write_bytes(&mut out, doc.title.as_bytes());
    out.extend_from_slice(&doc.revision.to_le_bytes());
    out.extend_from_slice(&doc.epoch.to_le_bytes());

    // Block list: u32 count, then each block.
    let count: u32 = doc
        .blocks
        .len()
        .try_into()
        .expect("block count fits u32 by MAX_BLOCKS invariant");
    out.extend_from_slice(&count.to_le_bytes());
    for block in &doc.blocks {
        encode_block(&mut out, block);
    }

    out
}

/// Convenience: compute the digest of `doc` directly. Equivalent to
/// `sha256(canonical_bytes(doc))`.
pub fn digest(doc: &ContextDocument) -> Digest32 {
    digest_of_canonical(&canonical_bytes(doc))
}

/// Convenience: hex-encoded digest.
pub fn digest_hex(doc: &ContextDocument) -> String {
    digest(doc).to_hex()
}

/// Compute a digest over pre-canonicalized bytes (e.g. bytes already on disk).
/// Separated so callers that already hold canonical bytes do not re-encode.
pub fn digest_of_canonical(bytes: &[u8]) -> Digest32 {
    let mut h = Sha256::new();
    h.update(bytes);
    let out = h.finalize();
    let mut a = [0u8; 32];
    a.copy_from_slice(&out);
    Digest32(a)
}

/// Variant-dispatch encoder.
fn encode_block(out: &mut Vec<u8>, block: &TypedBlock) {
    match block {
        TypedBlock::ForbiddenPaths { paths } => {
            out.push(TAG_FORBIDDEN_PATHS);
            write_string_list(out, paths);
        }
        TypedBlock::RequiredTests { tests } => {
            out.push(TAG_REQUIRED_TESTS);
            write_string_list(out, tests);
        }
        TypedBlock::AuditModeDefault { mode } => {
            out.push(TAG_AUDIT_MODE_DEFAULT);
            out.push(audit_mode_rank(*mode));
        }
        TypedBlock::QualityFloorBps { bps } => {
            out.push(TAG_QUALITY_FLOOR_BPS);
            out.extend_from_slice(&bps.to_le_bytes());
        }
        TypedBlock::MaxPlanLifetimeEpochs { epochs } => {
            out.push(TAG_MAX_PLAN_LIFETIME);
            out.extend_from_slice(&epochs.to_le_bytes());
        }
        TypedBlock::DeniedVerbs { verbs } => {
            out.push(TAG_DENIED_VERBS);
            write_string_list(out, verbs);
        }
        TypedBlock::RequireConfirmVerbs { verbs } => {
            out.push(TAG_REQUIRE_CONFIRM_VERBS);
            write_string_list(out, verbs);
        }
        TypedBlock::HashReferences { digests } => {
            out.push(TAG_HASH_REFERENCES);
            let n: u16 = digests
                .len()
                .try_into()
                .expect("digest count fits u16 by MAX_DIGESTS invariant");
            out.extend_from_slice(&n.to_le_bytes());
            for d in digests {
                out.extend_from_slice(&d.0);
            }
        }
    }
}

fn write_string_list(out: &mut Vec<u8>, items: &[String]) {
    let n: u16 = items
        .len()
        .try_into()
        .expect("list count fits u16 by typed-block invariants");
    out.extend_from_slice(&n.to_le_bytes());
    for s in items {
        write_bytes(out, s.as_bytes());
    }
}

fn write_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    let n: u16 = bytes
        .len()
        .try_into()
        .expect("byte length fits u16 by MAX_TITLE_LEN / per-item limits");
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(bytes);
}

const fn scope_rank(s: ContextScope) -> u8 {
    s.rank()
}

const fn audit_mode_rank(m: AuditModeHint) -> u8 {
    match m {
        AuditModeHint::Standard => AUDIT_MODE_STANDARD,
        AuditModeHint::Pessimist => AUDIT_MODE_PESSIMIST,
        AuditModeHint::Adversarial => AUDIT_MODE_ADVERSARIAL,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ContextDocument, ContextScope};

    fn empty_doc(scope: ContextScope) -> ContextDocument {
        ContextDocument::new_unsigned(scope, "t".to_string(), 1, 1, Vec::new())
    }

    #[test]
    fn domain_tag_is_first() {
        let doc = empty_doc(ContextScope::Node);
        let bytes = canonical_bytes(&doc);
        // u16 length prefix, then the tag bytes.
        let tag_len = CONTEXT_DOCUMENT_DOMAIN.len();
        assert_eq!(
            &bytes[0..2],
            &(tag_len as u16).to_le_bytes(),
            "length prefix precedes the domain tag"
        );
        assert_eq!(
            &bytes[2..2 + tag_len],
            CONTEXT_DOCUMENT_DOMAIN,
            "domain tag comes right after its length prefix"
        );
    }

    #[test]
    fn version_bytes_follow_domain() {
        let doc = empty_doc(ContextScope::Product);
        let bytes = canonical_bytes(&doc);
        let after_domain = 2 + CONTEXT_DOCUMENT_DOMAIN.len();
        assert_eq!(
            &bytes[after_domain..after_domain + 4],
            &CONTEXT_DOCUMENT_VERSION.to_le_bytes(),
        );
    }

    #[test]
    fn digest_is_32_bytes() {
        let doc = empty_doc(ContextScope::Module);
        let d = digest(&doc);
        assert_ne!(d.0, [0u8; 32], "non-trivial doc hashes non-zero");
        assert_eq!(digest_hex(&doc).len(), 64);
    }

    #[test]
    fn different_scope_changes_digest() {
        let a = digest(&empty_doc(ContextScope::Node));
        let b = digest(&empty_doc(ContextScope::Product));
        assert_ne!(a, b, "scope participates in the digest");
    }

    #[test]
    fn different_revision_changes_digest() {
        let mut a = empty_doc(ContextScope::Node);
        let mut b = empty_doc(ContextScope::Node);
        a.revision = 1;
        b.revision = 2;
        assert_ne!(digest(&a), digest(&b));
    }

    #[test]
    fn different_epoch_changes_digest() {
        let mut a = empty_doc(ContextScope::Node);
        let mut b = empty_doc(ContextScope::Node);
        a.epoch = 10;
        b.epoch = 11;
        assert_ne!(digest(&a), digest(&b));
    }

    #[test]
    fn block_order_matters() {
        let a_blocks = vec![
            TypedBlock::QualityFloorBps { bps: 100 },
            TypedBlock::MaxPlanLifetimeEpochs { epochs: 50 },
        ];
        let b_blocks = vec![
            TypedBlock::MaxPlanLifetimeEpochs { epochs: 50 },
            TypedBlock::QualityFloorBps { bps: 100 },
        ];
        let a = ContextDocument::new_unsigned(ContextScope::Node, "t".into(), 1, 1, a_blocks);
        let b = ContextDocument::new_unsigned(ContextScope::Node, "t".into(), 1, 1, b_blocks);
        assert_ne!(digest(&a), digest(&b));
    }

    #[test]
    fn deterministic_across_calls() {
        let doc = empty_doc(ContextScope::Overlay);
        let d1 = digest(&doc);
        let d2 = digest(&doc);
        assert_eq!(d1, d2);
    }

    #[test]
    fn all_variants_roundtrip_through_encoder() {
        let blocks = vec![
            TypedBlock::ForbiddenPaths {
                paths: vec!["a/b".into(), "c/d".into()],
            },
            TypedBlock::RequiredTests {
                tests: vec!["t1".into()],
            },
            TypedBlock::AuditModeDefault {
                mode: AuditModeHint::Pessimist,
            },
            TypedBlock::QualityFloorBps { bps: 500 },
            TypedBlock::MaxPlanLifetimeEpochs { epochs: 3600 },
            TypedBlock::DeniedVerbs {
                verbs: vec!["push".into()],
            },
            TypedBlock::RequireConfirmVerbs {
                verbs: vec!["delete".into()],
            },
            TypedBlock::HashReferences {
                digests: vec![Digest32([1u8; 32]), Digest32([2u8; 32])],
            },
        ];
        let doc = ContextDocument::new_unsigned(ContextScope::Product, "t".into(), 1, 1, blocks);
        let b = canonical_bytes(&doc);
        assert!(b.len() < CANONICAL_HARD_LIMIT_BYTES);
        let d = digest(&doc);
        assert_eq!(d, digest(&doc));
    }

    #[test]
    fn each_variant_produces_distinct_tag() {
        let base =
            |b| ContextDocument::new_unsigned(ContextScope::Node, "t".into(), 1, 1, vec![b]);
        let variants = [
            TypedBlock::ForbiddenPaths { paths: vec![] },
            TypedBlock::RequiredTests { tests: vec![] },
            TypedBlock::AuditModeDefault {
                mode: AuditModeHint::Standard,
            },
            TypedBlock::QualityFloorBps { bps: 0 },
            TypedBlock::MaxPlanLifetimeEpochs { epochs: 0 },
            TypedBlock::DeniedVerbs { verbs: vec![] },
            TypedBlock::RequireConfirmVerbs { verbs: vec![] },
            TypedBlock::HashReferences { digests: vec![] },
        ];
        let digests: Vec<Digest32> = variants.iter().cloned().map(|v| digest(&base(v))).collect();
        for i in 0..digests.len() {
            for j in (i + 1)..digests.len() {
                assert_ne!(digests[i], digests[j], "variant {i} vs {j} must differ");
            }
        }
    }

    #[test]
    fn title_change_changes_digest() {
        let mut a = empty_doc(ContextScope::Node);
        let mut b = empty_doc(ContextScope::Node);
        a.title = "alpha".into();
        b.title = "beta".into();
        assert_ne!(digest(&a), digest(&b));
    }
}
