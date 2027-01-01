//! Executor-prompt assembly.
//!
//! Given up to four loaded [`ContextLayer`]s (one per scope), [`assemble`]
//! produces the deterministic prompt fragment injected into every executor
//! invocation, bracketed by stable separators (design §F):
//!
//! ```text
//! <<urace.ctx.node>>
//! …canonical bytes…
//! <<urace.ctx.product>>
//! …canonical bytes…
//! <<urace.ctx.module>>
//! …canonical bytes…
//! <<urace.ctx.overlay>>
//! …canonical bytes…
//! <<urace.ctx.end>>
//! ```
//!
//! A layer that is absent produces an *empty section* (the delimiter still
//! appears, followed immediately by the next delimiter). This keeps the
//! executor prompt grammar deterministic regardless of which scopes have
//! content, which matters for byte-identical replay.
//!
//! The function returns the four sections, their concatenated canonical
//! bytes, the aggregate byte count, and a SHA-256 digest over the
//! concatenation (`concat_digest`). That digest is what callers bind into
//! `PlanContext` so the executor's realized environment can be proved
//! byte-identical to what the loader admitted.

use crate::budget::{BudgetError, ByteBudget};
use crate::canonical::digest_of_canonical;
use crate::types::{ContextLayer, ContextScope, Digest32};
use serde::{Deserialize, Serialize};

/// Canonical separator strings. These are part of the executor prompt
/// grammar — never rename without a coordinated runtime version bump.
pub const SEPARATOR_NODE: &[u8] = b"<<urace.ctx.node>>\n";
pub const SEPARATOR_PRODUCT: &[u8] = b"<<urace.ctx.product>>\n";
pub const SEPARATOR_MODULE: &[u8] = b"<<urace.ctx.module>>\n";
pub const SEPARATOR_OVERLAY: &[u8] = b"<<urace.ctx.overlay>>\n";
pub const SEPARATOR_END: &[u8] = b"<<urace.ctx.end>>\n";

/// Ordered separator list used by the executor prompt.
pub const PROMPT_SEPARATORS: &[&[u8]] = &[
    SEPARATOR_NODE,
    SEPARATOR_PRODUCT,
    SEPARATOR_MODULE,
    SEPARATOR_OVERLAY,
    SEPARATOR_END,
];

/// Digest over the four canonical byte streams concatenated in scope order
/// (node, product, module, overlay). Separators are *not* hashed — only the
/// payload bytes — so the digest is invariant under renaming separators
/// (which would require a version bump anyway).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ConcatDigest(pub Digest32);

impl ConcatDigest {
    pub fn to_hex(&self) -> String {
        self.0.to_hex()
    }
}

/// Assembled prompt sections. Each byte buffer is the raw canonical bytes
/// of that scope's document, or empty if the scope had no document. The
/// caller is responsible for emitting the separators + payloads in the
/// correct order into the executor stdin / message body.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PromptSections {
    pub node: Vec<u8>,
    pub product: Vec<u8>,
    pub module: Vec<u8>,
    pub overlay: Vec<u8>,
    pub aggregate_bytes: usize,
    pub concat_digest: ConcatDigest,
}

impl PromptSections {
    /// Return a single `Vec<u8>` that is the full executor prompt fragment,
    /// including separators. Mirrors the grammar above.
    pub fn to_prompt_fragment(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.aggregate_bytes + separators_total_len() + 1);
        out.extend_from_slice(SEPARATOR_NODE);
        out.extend_from_slice(&self.node);
        if !self.node.is_empty() && !ends_with_newline(&self.node) {
            out.push(b'\n');
        }
        out.extend_from_slice(SEPARATOR_PRODUCT);
        out.extend_from_slice(&self.product);
        if !self.product.is_empty() && !ends_with_newline(&self.product) {
            out.push(b'\n');
        }
        out.extend_from_slice(SEPARATOR_MODULE);
        out.extend_from_slice(&self.module);
        if !self.module.is_empty() && !ends_with_newline(&self.module) {
            out.push(b'\n');
        }
        out.extend_from_slice(SEPARATOR_OVERLAY);
        out.extend_from_slice(&self.overlay);
        if !self.overlay.is_empty() && !ends_with_newline(&self.overlay) {
            out.push(b'\n');
        }
        out.extend_from_slice(SEPARATOR_END);
        out
    }
}

fn separators_total_len() -> usize {
    SEPARATOR_NODE.len()
        + SEPARATOR_PRODUCT.len()
        + SEPARATOR_MODULE.len()
        + SEPARATOR_OVERLAY.len()
        + SEPARATOR_END.len()
}

fn ends_with_newline(buf: &[u8]) -> bool {
    buf.last().copied() == Some(b'\n')
}

/// Assemble the four scopes into a [`PromptSections`]. Any layer may be
/// `None`; missing layers produce empty sections but the delimiters remain.
///
/// Returns [`BudgetError::AggregateExceeded`] if the sum of payload bytes
/// exceeds the configured aggregate budget. Per-scope budgets are the
/// loader's responsibility; this function trusts that each `layer.canonical`
/// is already under the per-scope limit.
pub fn assemble(
    node: Option<&ContextLayer>,
    product: Option<&ContextLayer>,
    module: Option<&ContextLayer>,
    overlay: Option<&ContextLayer>,
    budget: &ByteBudget,
) -> Result<PromptSections, BudgetError> {
    assert_scope_matches(node, ContextScope::Node);
    assert_scope_matches(product, ContextScope::Product);
    assert_scope_matches(module, ContextScope::Module);
    assert_scope_matches(overlay, ContextScope::Overlay);

    let node_bytes = node.map(|l| l.canonical.clone()).unwrap_or_default();
    let product_bytes = product.map(|l| l.canonical.clone()).unwrap_or_default();
    let module_bytes = module.map(|l| l.canonical.clone()).unwrap_or_default();
    let overlay_bytes = overlay.map(|l| l.canonical.clone()).unwrap_or_default();

    let aggregate_bytes = node_bytes
        .len()
        .saturating_add(product_bytes.len())
        .saturating_add(module_bytes.len())
        .saturating_add(overlay_bytes.len());
    budget.check_aggregate(aggregate_bytes)?;

    let mut concat = Vec::with_capacity(aggregate_bytes);
    concat.extend_from_slice(&node_bytes);
    concat.extend_from_slice(&product_bytes);
    concat.extend_from_slice(&module_bytes);
    concat.extend_from_slice(&overlay_bytes);
    let concat_digest = ConcatDigest(digest_of_canonical(&concat));

    Ok(PromptSections {
        node: node_bytes,
        product: product_bytes,
        module: module_bytes,
        overlay: overlay_bytes,
        aggregate_bytes,
        concat_digest,
    })
}

fn assert_scope_matches(layer: Option<&ContextLayer>, expected: ContextScope) {
    if let Some(l) = layer {
        assert_eq!(
            l.scope(),
            expected,
            "layer passed to {expected:?} slot has scope {:?}",
            l.scope()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canonical::canonical_bytes;
    use crate::types::{ContextDocument, ContextScope, TypedBlock};

    fn layer(scope: ContextScope, rev: u64) -> ContextLayer {
        let doc = ContextDocument::new_unsigned(
            scope,
            "t".into(),
            rev,
            rev,
            vec![TypedBlock::QualityFloorBps { bps: 100 }],
        );
        let canonical = canonical_bytes(&doc);
        let digest = digest_of_canonical(&canonical);
        ContextLayer {
            document: doc,
            canonical,
            digest,
        }
    }

    #[test]
    fn empty_layers_produce_empty_sections() {
        let b = ByteBudget::defaults();
        let p = assemble(None, None, None, None, &b).unwrap();
        assert!(p.node.is_empty());
        assert!(p.product.is_empty());
        assert!(p.module.is_empty());
        assert!(p.overlay.is_empty());
        assert_eq!(p.aggregate_bytes, 0);
    }

    #[test]
    fn digest_deterministic() {
        let b = ByteBudget::defaults();
        let n = layer(ContextScope::Node, 1);
        let p1 = assemble(Some(&n), None, None, None, &b).unwrap();
        let p2 = assemble(Some(&n), None, None, None, &b).unwrap();
        assert_eq!(p1.concat_digest, p2.concat_digest);
    }

    #[test]
    fn scope_order_matters_for_digest() {
        let b = ByteBudget::defaults();
        let n = layer(ContextScope::Node, 1);
        let pr = layer(ContextScope::Product, 1);
        let d1 = assemble(Some(&n), Some(&pr), None, None, &b)
            .unwrap()
            .concat_digest;
        let d2 = assemble(None, Some(&pr), None, None, &b)
            .unwrap()
            .concat_digest;
        assert_ne!(d1, d2);
    }

    #[test]
    fn aggregate_budget_enforced() {
        let b = ByteBudget::custom(100, 100, 100, 100, 400).unwrap();
        let n = layer(ContextScope::Node, 1);
        let pr = layer(ContextScope::Product, 1);
        let m = layer(ContextScope::Module, 1);
        let ov = layer(ContextScope::Overlay, 1);
        // Concatenation of four non-trivial payloads exceeds the tiny
        // aggregate.
        let err = assemble(Some(&n), Some(&pr), Some(&m), Some(&ov), &b).unwrap_err();
        assert!(matches!(err, BudgetError::AggregateExceeded { .. }));
    }

    #[test]
    #[should_panic]
    fn scope_mismatch_panics() {
        let b = ByteBudget::defaults();
        let n = layer(ContextScope::Node, 1);
        // Passing a Node layer in the Product slot is a programming error.
        let _ = assemble(None, Some(&n), None, None, &b);
    }

    #[test]
    fn fragment_starts_with_node_separator() {
        let b = ByteBudget::defaults();
        let frag = assemble(None, None, None, None, &b)
            .unwrap()
            .to_prompt_fragment();
        assert!(frag.starts_with(SEPARATOR_NODE));
    }

    #[test]
    fn fragment_ends_with_end_separator() {
        let b = ByteBudget::defaults();
        let frag = assemble(None, None, None, None, &b)
            .unwrap()
            .to_prompt_fragment();
        assert!(frag.ends_with(SEPARATOR_END));
    }

    #[test]
    fn all_five_separators_present_in_fragment() {
        let b = ByteBudget::defaults();
        let n = layer(ContextScope::Node, 1);
        let pr = layer(ContextScope::Product, 1);
        let frag = assemble(Some(&n), Some(&pr), None, None, &b)
            .unwrap()
            .to_prompt_fragment();
        for sep in PROMPT_SEPARATORS {
            assert!(
                frag.windows(sep.len()).any(|w| w == *sep),
                "separator {:?} missing from fragment",
                std::str::from_utf8(sep)
            );
        }
    }

    #[test]
    fn concat_digest_hex_round_trip() {
        let b = ByteBudget::defaults();
        let p = assemble(None, None, None, None, &b).unwrap();
        let hex = p.concat_digest.to_hex();
        assert_eq!(hex.len(), 64);
    }
}
