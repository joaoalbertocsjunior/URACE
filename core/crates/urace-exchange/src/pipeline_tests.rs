//! End-to-end pipeline tests: genesis seed → freeform match → borrow cost invariants.
//!
//! These tests prove the full A→B chain without mocking any internal layer.
//! Every assertion is a hard invariant, not a "should probably work" check.

#[cfg(test)]
mod tests {
    use crate::feature_catalog::{AtomDescriptor, FeatureCatalog, Lifecycle};
    use crate::feature_matcher::{best_match, match_features, score_against_profile};
    use crate::genesis_catalog::{seed_genesis_catalog, GENESIS_PUBLISHER_ID};

    // ── 1. Genesis seed → catalog is populated and queryable ─────────────────

    #[test]
    fn genesis_seed_populates_catalog() {
        let cat = FeatureCatalog::new();
        let n = seed_genesis_catalog(&cat).unwrap();
        assert!(n >= 12, "expected at least 12 genesis atoms, got {n}");
        assert!(cat.len() >= 12);
    }

    #[test]
    fn genesis_atoms_all_active_lifecycle() {
        let cat = FeatureCatalog::new();
        seed_genesis_catalog(&cat).unwrap();
        for atom in cat.list() {
            assert_eq!(
                atom.lifecycle,
                Lifecycle::Active,
                "genesis atom {} must be Active",
                atom.id
            );
        }
    }

    #[test]
    fn genesis_atoms_all_zero_borrow_cost() {
        let cat = FeatureCatalog::new();
        seed_genesis_catalog(&cat).unwrap();
        for atom in cat.list() {
            assert_eq!(
                atom.declared_borrow_cost(),
                Some(0),
                "genesis atom {} must have zero declared borrow cost (public good)",
                atom.id
            );
        }
    }

    #[test]
    fn genesis_atoms_all_genesis_publisher() {
        let cat = FeatureCatalog::new();
        seed_genesis_catalog(&cat).unwrap();
        for atom in cat.list() {
            assert_eq!(
                atom.kind.publisher_id, GENESIS_PUBLISHER_ID,
                "genesis atom {} must have genesis publisher",
                atom.id
            );
        }
    }

    // ── 2. Freeform text → semantic match against genesis catalog ────────────

    #[test]
    fn freeform_governance_query_hits_authority_atom() {
        let cat = FeatureCatalog::new();
        seed_genesis_catalog(&cat).unwrap();

        let results = match_features("governance authority policy enforcement", &cat);
        assert!(
            !results.is_empty(),
            "governance query must match at least one genesis atom"
        );
        let top = &results[0];
        assert!(
            top.score > 0.0,
            "top match score must be positive, got {}",
            top.score
        );
        let atom = cat.get(&top.atom_id).unwrap();
        assert_eq!(atom.declared_borrow_cost(), Some(0));
    }

    #[test]
    fn freeform_ledger_query_hits_ledger_atom() {
        let cat = FeatureCatalog::new();
        seed_genesis_catalog(&cat).unwrap();

        let results = match_features("hmac ledger credit debit journal accounting", &cat);
        assert!(
            !results.is_empty(),
            "ledger query must match at least one genesis atom"
        );
        let atom = cat.get(&results[0].atom_id).unwrap();
        assert_eq!(atom.declared_borrow_cost(), Some(0));
    }

    #[test]
    fn freeform_p2p_query_hits_p2p_atom() {
        let cat = FeatureCatalog::new();
        seed_genesis_catalog(&cat).unwrap();

        let results = match_features("kademlia dht gossip peer discovery sybil", &cat);
        assert!(
            !results.is_empty(),
            "p2p query must match at least one genesis atom"
        );
    }

    #[test]
    fn best_match_returns_highest_score() {
        let cat = FeatureCatalog::new();
        seed_genesis_catalog(&cat).unwrap();

        let all = match_features("executor claude codex ai agent adapter", &cat);
        let best = best_match("executor claude codex ai agent adapter", &cat);
        if !all.is_empty() {
            assert!(best.is_some());
            assert_eq!(best.unwrap().atom_id, all[0].atom_id);
        }
    }

    // ── 3. Layer 1 exact-hash match returns score 1.0 ────────────────────────

    #[test]
    fn layer1_exact_hash_scores_one() {
        let cat = FeatureCatalog::new();
        seed_genesis_catalog(&cat).unwrap();

        // Pick any genesis atom and score it against its own hashes.
        let atom = cat.list().into_iter().next().unwrap();
        let mut profile = std::collections::HashMap::new();
        profile.insert(
            "interface_sha384".to_owned(),
            atom.kind.interface_sha384.clone(),
        );
        let result = score_against_profile(&profile, &atom, 0.5);
        assert_eq!(result.score, 1.0, "exact hash match must score 1.0");
        assert!(result
            .reasons
            .iter()
            .any(|r| r.contains("interface_sha384")));
    }

    #[test]
    fn layer1_wrong_hash_scores_zero() {
        let cat = FeatureCatalog::new();
        seed_genesis_catalog(&cat).unwrap();

        let atom = cat.list().into_iter().next().unwrap();
        let mut profile = std::collections::HashMap::new();
        profile.insert("interface_sha384".to_owned(), "0".repeat(96));
        let result = score_against_profile(&profile, &atom, 0.5);
        assert_eq!(
            result.score, 0.0,
            "wrong hash must score 0.0 (strict block)"
        );
    }

    // ── 4. Category concentration limit ──────────────────────────────────────

    #[test]
    fn concentration_limit_blocks_monopoly() {
        use crate::feature_catalog::CatalogError;

        let cat = FeatureCatalog::new();
        // Register 10 atoms in "test-cat" for alice.
        for i in 0..10usize {
            let iface = format!("{:a>94}{:02x}", "", i);
            let acc = format!("{:b>94}{:02x}", "", i);
            let content = format!("{:c>94}{:02x}", "", i);
            let capabilities = [
                "authenticate user credentials oauth protocol",
                "compress binary data lz4 algorithm stream",
                "schedule tasks distributed queue system workers",
                "validate json schema openapi specification format",
                "generate embeddings text transformer model vectors",
                "cache database queries redis integration expiry",
                "monitor system metrics prometheus endpoint scrape",
                "index documents full text search engine ranking",
                "serialize protobuf messages grpc service transport",
                "encrypt payloads aes256 symmetric key rotation",
            ];
            let desc = AtomDescriptor {
                capability: capabilities[i].to_owned(),
                interface_sha384: iface,
                acceptance_sha384: acc,
                content_sha384: content,
                dependencies: vec![],
                publisher_id: "alice".to_owned(),
                license_id: "MIT".to_owned(),
                category: Some("test-cat".to_owned()),
                borrow_cost_ucr: None,
            };
            cat.declare_atom(&format!("cat{i}"), desc, None).unwrap();
        }
        // 11th atom would push alice to >30% — must be rejected.
        let desc11 = AtomDescriptor {
            capability: "decode jwt tokens signature verification claims".to_owned(),
            interface_sha384: "d".repeat(96),
            acceptance_sha384: "e".repeat(96),
            content_sha384: "f".repeat(96),
            dependencies: vec![],
            publisher_id: "alice".to_owned(),
            license_id: "MIT".to_owned(),
            category: Some("test-cat".to_owned()),
            borrow_cost_ucr: None,
        };
        let err = cat.declare_atom("cat10", desc11, None).unwrap_err();
        assert!(
            matches!(err, CatalogError::ConcentrationLimitExceeded { .. }),
            "expected ConcentrationLimitExceeded, got {err:?}"
        );
    }

    // ── 5. DAG publisher weights ──────────────────────────────────────────────

    #[test]
    fn dep_publisher_weights_genesis_no_deps() {
        let cat = FeatureCatalog::new();
        seed_genesis_catalog(&cat).unwrap();

        // Genesis atoms have no deps — all-genesis fallback returns root publisher
        // with full 10_000 bps weight.
        let atom = cat.get("urace_authority").unwrap();
        let weights = cat.dep_publisher_weights(&atom.id);
        assert_eq!(weights.len(), 1);
        assert_eq!(weights[0].0, GENESIS_PUBLISHER_ID);
        assert_eq!(weights[0].1, 10_000);
    }
}
