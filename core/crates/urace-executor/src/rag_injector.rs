//! A5 — RagInjector: augments executor TaskSpec with top-K accepted claims.
//!
//! Before each dispatch, the injector embeds the task goal, queries the
//! `RagIndex`, and prepends the most relevant accepted-work summaries to the
//! task description. This turns the ledger into a learning asset.
//!
//! # Invariants
//! - Authority scope gates which claims are visible: only entries whose scope
//!   is in `task_scopes` are injected.
//! - The original task spec is never mutated; a new clone is returned.

use crate::executor_class::TaskSpec;
use urace_ledger::rag_index::{Embedder, RagIndex};

/// Augments a `TaskSpec` with top-K RAG context from the ledger index.
pub struct RagInjector<'a> {
    pub index: &'a RagIndex,
    pub embedder: &'a dyn Embedder,
    /// Number of top results to inject.
    pub k: usize,
}

impl<'a> RagInjector<'a> {
    pub fn new(index: &'a RagIndex, embedder: &'a dyn Embedder, k: usize) -> Self {
        Self { index, embedder, k }
    }

    /// Return a new `TaskSpec` with the top-K ledger matches prepended to description.
    ///
    /// `task_scopes`: authority scopes the current task is allowed to see. Pass
    /// `&[]` to bypass scope filtering (only for testing).
    pub fn augment(&self, spec: &TaskSpec, task_scopes: &[&str]) -> TaskSpec {
        if self.k == 0 || self.index.is_empty() {
            return spec.clone();
        }

        let query_text = format!("{} {}", spec.capability_tag, spec.description);
        let query_vec = self.embedder.embed(&query_text);
        let hits = self.index.top_k(&query_vec, self.k, task_scopes);

        if hits.is_empty() {
            return spec.clone();
        }

        let context_block = hits
            .iter()
            .map(|(entry, score)| {
                format!(
                    "[prior accepted work, relevance {score:.2}]\n{}",
                    entry.text
                )
            })
            .collect::<Vec<_>>()
            .join("\n---\n");

        let mut augmented = spec.clone();
        augmented.description = format!(
            "Prior accepted work (for reference):\n{context_block}\n\n---\n\n{}",
            spec.description
        );
        augmented
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use urace_ledger::rag_index::{HashEmbedder, RagIndex};

    fn build_index() -> (RagIndex, HashEmbedder) {
        let emb = HashEmbedder;
        let mut idx = RagIndex::new();
        idx.rebuild(
            &emb,
            vec![
                ("c1".into(), "async runtime".into(), "*".into()),
                ("c2".into(), "banana recipe".into(), "*".into()),
            ]
            .into_iter(),
        );
        (idx, emb)
    }

    fn base_spec() -> TaskSpec {
        TaskSpec::new("g", "async")
    }

    #[test]
    fn augment_prepends_context() {
        let (idx, emb) = build_index();
        let inj = RagInjector::new(&idx, &emb, 1);
        let spec = base_spec();
        let aug = inj.augment(&spec, &[]);
        assert!(
            aug.description.contains("prior accepted work"),
            "context should be prepended"
        );
    }

    #[test]
    fn k0_returns_unchanged_spec() {
        let (idx, emb) = build_index();
        let inj = RagInjector::new(&idx, &emb, 0);
        let spec = base_spec();
        let aug = inj.augment(&spec, &[]);
        assert_eq!(aug.description, spec.description);
    }

    #[test]
    fn empty_index_returns_unchanged_spec() {
        let emb = HashEmbedder;
        let idx = RagIndex::new();
        let inj = RagInjector::new(&idx, &emb, 3);
        let spec = base_spec();
        let aug = inj.augment(&spec, &[]);
        assert_eq!(aug.description, spec.description);
    }
}
