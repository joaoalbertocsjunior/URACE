//! Bootstrap the feature catalog with URACE core-crate genesis primitives.
//!
//! Genesis features are no-owner public-goods: `publisher_id = "genesis"`,
//! zero borrow cost, Apache-2.0 licensed.  They represent the minimal Rust
//! building blocks extracted from the URACE workspace itself.
//!
//! SHA-384 hashes are derived deterministically from the capability string so
//! that genesis atoms are stable across machines and don't require the full
//! repo checkout to be present.

use sha2::{Digest, Sha384};

use crate::feature_catalog::{AtomDescriptor, CatalogError, FeatureCatalog};

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

/// Reserved publisher ID for genesis (no-owner) atoms.
pub const GENESIS_PUBLISHER_ID: &str = "genesis";

// ---------------------------------------------------------------------------
// Genesis feature list
// ---------------------------------------------------------------------------

struct GenesisEntry {
    alias: &'static str,
    capability: &'static str,
    category: &'static str,
}

/// One entry per core crate that is a minimal reusable building block.
static GENESIS_FEATURES: &[GenesisEntry] = &[
    GenesisEntry {
        alias: "urace_authority",
        capability: "governance gate authority resolution fleet policy enforcement",
        category: "governance",
    },
    GenesisEntry {
        alias: "urace_ledger",
        capability: "hmac chained append only ledger ucr credit debit accounting journal",
        category: "ledger",
    },
    GenesisEntry {
        alias: "urace_executor",
        capability: "executor trait claude codex ai agent adapter hybrid router dispatch",
        category: "execution",
    },
    GenesisEntry {
        alias: "urace_p2p",
        capability: "kademlia dht gossip peer discovery sybil collateral network admission",
        category: "networking",
    },
    GenesisEntry {
        alias: "urace_settlement",
        capability: "lightning evm payment settlement rail atomic swap receipt confirmation",
        category: "settlement",
    },
    GenesisEntry {
        alias: "urace_economics",
        capability: "borrow cost model token mint rate supply pressure circuit breaker economics",
        category: "economics",
    },
    GenesisEntry {
        alias: "urace_exchange",
        capability: "feature catalog semantic dedup dag composability borrowable atom registry",
        category: "exchange",
    },
    GenesisEntry {
        alias: "urace_qualification",
        capability: "feature quality verification acceptance score aps proof confirmation",
        category: "quality",
    },
    GenesisEntry {
        alias: "urace_identity",
        capability: "peer identity binding spiffe certificate public key signature verification",
        category: "identity",
    },
    GenesisEntry {
        alias: "urace_config",
        capability: "unified runtime configuration tunable parameters environment settings",
        category: "config",
    },
    GenesisEntry {
        alias: "urace_crypto",
        capability: "cryptographic primitives hash hmac signing key derivation secure random",
        category: "crypto",
    },
    GenesisEntry {
        alias: "urace_types",
        capability: "shared protocol types structs enums serialisation wire format definitions",
        category: "types",
    },
];

// ---------------------------------------------------------------------------
// Hash helpers
// ---------------------------------------------------------------------------

fn sha384_hex(data: &[u8]) -> String {
    let mut h = Sha384::new();
    h.update(data);
    hex::encode(h.finalize())
}

/// Deterministic 96-char SHA-384 hex from a domain tag + capability string.
fn genesis_hash(domain: &str, capability: &str) -> String {
    sha384_hex(format!("genesis:{domain}:{capability}").as_bytes())
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Seed all genesis primitives into `catalog`.
///
/// Each atom gets:
/// - `publisher_id = "genesis"` (no individual owner)
/// - `license_id = "Apache-2.0"`
/// - SHA-384 hashes derived deterministically from the capability string
/// - No dependencies (they are the minimal building blocks)
///
/// Already-registered entries (idempotent: same descriptor → same hash → same
/// atom ID) are silently skipped.  Errors other than `AlreadyExists` bubble up.
pub fn seed_genesis_catalog(catalog: &FeatureCatalog) -> Result<usize, CatalogError> {
    let mut seeded = 0usize;
    for entry in GENESIS_FEATURES {
        let desc = AtomDescriptor {
            capability: entry.capability.to_owned(),
            interface_sha384: genesis_hash("interface", entry.capability),
            acceptance_sha384: genesis_hash("acceptance", entry.capability),
            content_sha384: genesis_hash("content", entry.capability),
            dependencies: vec![],
            publisher_id: GENESIS_PUBLISHER_ID.to_owned(),
            license_id: "Apache-2.0".to_owned(),
            category: Some(entry.category.to_owned()),
            borrow_cost_ucr: Some(0),
        };
        // Skip if alias already resolves (idempotent re-seed).
        if catalog.get(entry.alias).is_some() {
            continue;
        }
        catalog.declare_atom(entry.alias, desc, None)?;
        seeded += 1;
    }
    Ok(seeded)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature_catalog::FeatureCatalog;

    #[test]
    fn seed_genesis_catalog_registers_all_entries() {
        let cat = FeatureCatalog::new();
        let count = seed_genesis_catalog(&cat).unwrap();
        assert_eq!(count, GENESIS_FEATURES.len());
        assert_eq!(cat.len(), GENESIS_FEATURES.len());
    }

    #[test]
    fn seed_genesis_catalog_is_idempotent() {
        let cat = FeatureCatalog::new();
        seed_genesis_catalog(&cat).unwrap();
        // Second call should return 0 (all skipped as AlreadyExists).
        let count = seed_genesis_catalog(&cat).unwrap();
        assert_eq!(count, 0);
        assert_eq!(cat.len(), GENESIS_FEATURES.len());
    }

    #[test]
    fn genesis_atoms_have_genesis_publisher() {
        let cat = FeatureCatalog::new();
        seed_genesis_catalog(&cat).unwrap();
        for atom in cat.list() {
            assert_eq!(
                atom.kind.publisher_id,
                GENESIS_PUBLISHER_ID,
                "atom {} should have genesis publisher",
                atom.id
            );
        }
    }

    #[test]
    fn genesis_hashes_are_96_char_hex() {
        for entry in GENESIS_FEATURES {
            let h = genesis_hash("interface", entry.capability);
            assert_eq!(h.len(), 96, "hash for {} must be 96 chars", entry.alias);
            assert!(
                h.chars().all(|c| c.is_ascii_hexdigit()),
                "hash for {} must be hex",
                entry.alias
            );
        }
    }

    #[test]
    fn genesis_atoms_have_zero_borrow_cost() {
        let cat = FeatureCatalog::new();
        seed_genesis_catalog(&cat).unwrap();
        for atom in cat.list() {
            assert_eq!(
                atom.declared_borrow_cost(),
                Some(0),
                "genesis atom {} must have zero borrow cost",
                atom.id
            );
        }
    }

    #[test]
    fn genesis_atoms_are_retrievable_by_alias() {
        let cat = FeatureCatalog::new();
        seed_genesis_catalog(&cat).unwrap();
        let atom = cat.get("urace_authority");
        assert!(atom.is_some(), "urace_authority alias should resolve");
    }
}
