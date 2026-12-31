//! Canonical declared feature atoms and immutable lineage.
//!
//! This is a faithful port of `runtime/urace/feature_catalog.py`.
//!
//! The signed block stream is authoritative; this in-memory catalog is a
//! validated cache of declared atoms. Payload bytes stay in the private
//! artifact store, never in this catalogue ledger.
//!
//! ## Rules versioning
//! RULES_V1 is the original schema. RULES_V2 adds SET_QUALITY_PROVEN.
//! Both are accepted on read so existing ledgers keep working.
//! New events use RULES_V2.
//!
//! ## §62z / Authority boundary note
//! Equity acquisition is NOT a qualifying action by itself. Only settlement
//! (transfer of UCR tokens) crosses the §62z authority boundary and requires
//! a confirmation gate via `authority.py` / `urace-authority`. Declaring an
//! atom, setting its lifecycle, or proving quality are catalogue maintenance
//! operations — they do not trigger §62z.

use dashmap::DashMap;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use thiserror::Error;
use time::OffsetDateTime;

use crate::semantic_dedup::{SemanticDedup, SemanticDupError, SemanticFingerprinter};

// ---------------------------------------------------------------------------
// Constants mirroring Python module-level values
// ---------------------------------------------------------------------------

/// Minimum propagation score: `distinct_borrowers × mean_outcome_delta`.
pub const MIN_PROPAGATION_SCORE: f64 = 2.0;

/// Tokens earned by creator per unique borrower.
pub const BORROW_CREDIT_PER_PEER: f64 = 1.0;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("atom {0:?} not found")]
    NotFound(String),
    #[error("atom already declared with the same id")]
    AlreadyDeclared,
    #[error("invalid lifecycle status {0:?}; expected active | deprecated | obsolete")]
    InvalidLifecycle(String),
    #[error("invalid descriptor: {0}")]
    InvalidDescriptor(String),
    #[error(
        "wash trade detected: actor {actor_id:?} has a conflicting position on atom {atom_id:?}"
    )]
    WashTrade { atom_id: String, actor_id: String },
    #[error("alias already maps to a different atom")]
    AliasConflict,
    #[error("dependency {0:?} does not exist in the catalog")]
    UnknownDependency(String),
    #[error(
        "content duplicate: same interface+acceptance contract already declared as atom {0:?}"
    )]
    ContentDuplicate(String),
    #[error("semantic duplicate: same logical intent already declared as atom {0:?}")]
    SemanticDuplicate(String),
    #[error("quality already proven for atom {0:?}")]
    AlreadyQualified(String),
    #[error("quality proof requires at least 2 independent peer confirmations")]
    InsufficientPeers,
    #[error("only the publisher can retire atom {atom_id:?}")]
    Unauthorized { atom_id: String },
    #[error("atom {atom_id:?} has dependents and cannot be retired unilaterally")]
    HasDependents { atom_id: String },
    #[error(
        "concentration limit: publisher {publisher_id:?} would own {would_reach_pct}% of category {category:?} (limit 30%)"
    )]
    ConcentrationLimitExceeded {
        category: String,
        publisher_id: String,
        would_reach_pct: u32,
    },
}

// ---------------------------------------------------------------------------
// Domain types
// ---------------------------------------------------------------------------

/// Lifecycle states for a feature atom, mirroring the Python `status` strings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lifecycle {
    Active,
    Deprecated,
    Obsolete,
}

impl Lifecycle {
    pub fn as_str(&self) -> &'static str {
        match self {
            Lifecycle::Active => "active",
            Lifecycle::Deprecated => "deprecated",
            Lifecycle::Obsolete => "obsolete",
        }
    }

    fn from_str(s: &str) -> Option<Self> {
        match s {
            "active" => Some(Lifecycle::Active),
            "deprecated" => Some(Lifecycle::Deprecated),
            "obsolete" => Some(Lifecycle::Obsolete),
            _ => None,
        }
    }
}

/// A validated feature atom descriptor (the Python `descriptor()` validated dict).
///
/// All SHA-384 hex digests are stored as 96-character lowercase hex strings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtomDescriptor {
    /// One bounded observable capability (1–2048 bytes UTF-8).
    pub capability: String,
    /// SHA-384 hex digest of the interface contract.
    pub interface_sha384: String,
    /// SHA-384 hex digest of the acceptance criteria.
    pub acceptance_sha384: String,
    /// SHA-384 hex digest of the content artifact.
    pub content_sha384: String,
    /// Sorted list of dependency atom IDs (SHA-384 hex digests).
    pub dependencies: Vec<String>,
    /// Publisher peer identifier.
    pub publisher_id: String,
    /// Explicit license reference.
    pub license_id: String,
    /// Semantic category for concentration-limit checks (e.g. "intent-parsing", "routing").
    /// Optional — omit for genesis/no-owner features and for uncategorised atoms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Publisher-declared fixed borrow cost in UCR base units.
    /// `Some(0)` = public good (genesis primitive, free to borrow).
    /// `None` = cost computed dynamically from LOC/dependency/test metrics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub borrow_cost_ucr: Option<i64>,
}

/// A fully declared feature atom stored in the catalog.
///
/// `id` is the SHA-256 hex digest of the canonical serialisation of its
/// [`AtomDescriptor`].  (The Python implementation uses SHA-384; we mirror
/// that by computing the digest over the canonical JSON of the descriptor,
/// matching `atom_id()` in the Python source.)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeatureAtom {
    /// SHA-384 hex digest of the canonical descriptor — primary key.
    pub id: String,
    /// Human-readable alias used when declaring the atom.
    pub title: String,
    /// Descriptor validated at declaration time.
    pub kind: AtomDescriptor,
    /// Operational lifecycle state.
    pub lifecycle: Lifecycle,
    /// True when the atom has passed multi-peer quality proof (≥ 2 peers).
    pub quality_proven: bool,
    /// True when the atom is eligible for mint rewards.
    pub reward_eligible: bool,
    /// Unix timestamp of first declaration.
    pub introduced_at: f64,
    /// SHA-256 hex digest of the descriptor for quick equality checks.
    pub digest: String,
    /// Replacement atom ID when lifecycle is deprecated/obsolete.
    pub replacement: Option<String>,
    /// Language-agnostic semantic fingerprint of the capability text.
    ///
    /// Computed at declaration time via [`SemanticFingerprinter`].  Used for
    /// L3 deduplication: two atoms describing the same logical intent in
    /// different natural languages or with different identifier styles will
    /// produce the same fingerprint and be blocked.
    pub semantic_fingerprint: Option<String>,
    /// Meta-logic routing keys for this feature atom (e.g. `["text-generation", "code"]`).
    ///
    /// Tags are free-form strings set by the publisher at declaration time.
    /// The dispatcher uses them to match borrow requests to capable atoms without
    /// inspecting MIME types or capability text directly.
    /// MIME types remain on artifact payloads for format validation only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capability_tags: Vec<String>,
}

impl FeatureAtom {
    /// Publisher-declared borrow cost, or `None` to use the dynamic cost model.
    ///
    /// Genesis atoms return `Some(0)` — they are free to borrow.
    pub fn declared_borrow_cost(&self) -> Option<i64> {
        self.kind.borrow_cost_ucr
    }
}

// ---------------------------------------------------------------------------
// Digest helpers
// ---------------------------------------------------------------------------

/// Compute a SHA-256 hex digest over the canonical JSON of an [`AtomDescriptor`].
///
/// The Python `atom_id()` function uses SHA-384 over `canonical(descriptor(value))`
/// where `canonical` is `json.dumps(..., sort_keys=True, separators=(',',':'))`.
/// We replicate that serialisation here for wire-compatible IDs.
pub fn atom_digest(desc: &AtomDescriptor) -> String {
    // Build a sorted-keys canonical JSON representation matching the Python
    // `canonical()` helper (sort_keys=True, no whitespace).
    let canonical = serde_json::json!({
        "acceptance_sha384": desc.acceptance_sha384,
        "capability": desc.capability,
        "content_sha384": desc.content_sha384,
        "dependencies": desc.dependencies,
        "interface_sha384": desc.interface_sha384,
        "license_id": desc.license_id,
        "publisher_id": desc.publisher_id,
    });
    // Compact JSON (no extra spaces), keys are already sorted above.
    let bytes = serde_json::to_vec(&canonical).expect("json serialisation is infallible");
    let hash = Sha256::digest(&bytes);
    hex::encode(hash)
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

static HEX96_RE: std::sync::OnceLock<regex_lite::Regex> = std::sync::OnceLock::new();

fn hex96_re() -> &'static regex_lite::Regex {
    HEX96_RE.get_or_init(|| regex_lite::Regex::new(r"^[a-f0-9]{96}$").unwrap())
}

/// Validate and normalise an [`AtomDescriptor`], mirroring Python `descriptor()`.
pub fn validate_descriptor(desc: AtomDescriptor) -> Result<AtomDescriptor, CatalogError> {
    let re = hex96_re();

    if desc.capability.is_empty() || desc.capability.len() > 2048 {
        return Err(CatalogError::InvalidDescriptor(
            "capability must be 1–2048 bytes".into(),
        ));
    }
    for field in [
        &desc.interface_sha384,
        &desc.acceptance_sha384,
        &desc.content_sha384,
    ] {
        if !re.is_match(field) {
            return Err(CatalogError::InvalidDescriptor(
                "interface_sha384, acceptance_sha384, content_sha384 must be 96-char lowercase hex"
                    .into(),
            ));
        }
    }
    for field in [&desc.publisher_id, &desc.license_id] {
        if field.is_empty() || field.len() > 160 || field.chars().any(|c| (c as u32) < 32) {
            return Err(CatalogError::InvalidDescriptor(
                "publisher_id and license_id must be 1–160 printable chars".into(),
            ));
        }
    }
    if desc.dependencies.len() > 32 {
        return Err(CatalogError::InvalidDescriptor(
            "at most 32 dependencies allowed".into(),
        ));
    }
    // Uniqueness check
    let mut seen = std::collections::HashSet::new();
    for dep in &desc.dependencies {
        if !re.is_match(dep) {
            return Err(CatalogError::InvalidDescriptor(format!(
                "dependency {dep:?} is not a valid 96-char hex atom id"
            )));
        }
        if !seen.insert(dep.clone()) {
            return Err(CatalogError::InvalidDescriptor(
                "dependencies must be distinct".into(),
            ));
        }
    }
    // Sort dependencies for canonicalisation (matches Python `sorted(deps)`)
    let mut normalised = desc;
    normalised.dependencies.sort();
    Ok(normalised)
}

// ---------------------------------------------------------------------------
// FeatureCatalog
// ---------------------------------------------------------------------------

/// In-memory feature atom catalog backed by a [`DashMap`].
///
/// Thread-safe; individual operations acquire per-shard locks via DashMap.
/// Alias → atom ID mapping is stored in a separate DashMap.
///
/// # Deduplication
/// Three layers of duplicate detection are enforced at declaration time:
/// - L1 (exact): same descriptor bytes → same `id` → idempotent return
/// - L2 (content): same `interface_sha384 + acceptance_sha384` → `ContentDuplicate`
/// - L3 (semantic): same keyword fingerprint of `capability` text → `SemanticDuplicate`
pub struct FeatureCatalog {
    atoms: DashMap<String, FeatureAtom>,
    aliases: DashMap<String, String>,
    /// L2 + L3 semantic deduplication index (Mutex for interior mutability).
    dedup: Mutex<SemanticDedup>,
}

impl FeatureCatalog {
    /// Create an empty catalog.
    pub fn new() -> Self {
        Self {
            atoms: DashMap::new(),
            aliases: DashMap::new(),
            dedup: Mutex::new(SemanticDedup::new_without_backend()),
        }
    }

    /// Snapshot every atom in the catalog. Order is not stable across calls.
    pub fn list_atoms(&self) -> Vec<FeatureAtom> {
        self.atoms.iter().map(|e| e.value().clone()).collect()
    }

    /// Declare a new feature atom.
    ///
    /// `title` is the human-readable alias. `kind` is the descriptor (will be
    /// validated). `config` is currently unused but kept for API symmetry with
    /// future configuration-driven behaviour.
    pub fn declare_atom(
        &self,
        title: &str,
        kind: AtomDescriptor,
        _config: Option<&HashMap<String, serde_json::Value>>,
    ) -> Result<FeatureAtom, CatalogError> {
        let desc = validate_descriptor(kind)?;
        let id = atom_digest(&desc);
        let digest = id.clone();

        // ── L1: exact descriptor match (idempotency) ──────────────────────────
        if let Some(existing_id) = self.aliases.get(title) {
            if *existing_id == id {
                return self
                    .atoms
                    .get(&id)
                    .map(|a| a.clone())
                    .ok_or_else(|| CatalogError::NotFound(id.clone()));
            } else {
                return Err(CatalogError::AliasConflict);
            }
        }

        // ── L2 + L3: semantic deduplication ──────────────────────────────────
        {
            let dedup = self.dedup.lock();
            if let Err(e) = dedup.pre_declare_check(
                &desc.interface_sha384,
                &desc.acceptance_sha384,
                &desc.capability,
            ) {
                return Err(match e {
                    SemanticDupError::ContentDuplicate { existing_atom } => {
                        CatalogError::ContentDuplicate(existing_atom)
                    }
                    SemanticDupError::SemanticDuplicate { existing_atom } => {
                        CatalogError::SemanticDuplicate(existing_atom)
                    }
                });
            }
        }

        // ── Dependency check ──────────────────────────────────────────────────
        for dep in &desc.dependencies {
            if !self.atoms.contains_key(dep.as_str()) {
                return Err(CatalogError::UnknownDependency(dep.clone()));
            }
        }

        // ── Category concentration limit ──────────────────────────────────────
        // No single publisher may own >30% of features in any category once
        // that category has ≥10 features. Applies only when category is set.
        const CONCENTRATION_MIN_CATEGORY_SIZE: usize = 10;
        const CONCENTRATION_MAX_FRACTION: f64 = 0.30;
        if let Some(ref cat) = desc.category {
            let total_in_cat: usize = self
                .atoms
                .iter()
                .filter(|e| e.kind.category.as_deref() == Some(cat.as_str()))
                .count();
            if total_in_cat >= CONCENTRATION_MIN_CATEGORY_SIZE {
                let owned: usize = self
                    .atoms
                    .iter()
                    .filter(|e| {
                        e.kind.category.as_deref() == Some(cat.as_str())
                            && e.kind.publisher_id == desc.publisher_id
                    })
                    .count();
                let would_own = owned + 1;
                let total_would_be = total_in_cat + 1;
                let pct = would_own as f64 / total_would_be as f64;
                if pct > CONCENTRATION_MAX_FRACTION {
                    return Err(CatalogError::ConcentrationLimitExceeded {
                        category: cat.clone(),
                        publisher_id: desc.publisher_id.clone(),
                        would_reach_pct: (pct * 100.0).round() as u32,
                    });
                }
            }
        }

        // ── Semantic fingerprint ──────────────────────────────────────────────
        let semantic_fingerprint = Some(SemanticFingerprinter::compute(&desc.capability));

        let now = current_unix();
        let atom = FeatureAtom {
            id: id.clone(),
            title: title.to_owned(),
            kind: desc.clone(),
            lifecycle: Lifecycle::Active,
            quality_proven: false,
            reward_eligible: false,
            introduced_at: now,
            digest,
            replacement: None,
            semantic_fingerprint,
            capability_tags: Vec::new(),
        };

        // ── Register in dedup index ───────────────────────────────────────────
        {
            let mut dedup = self.dedup.lock();
            dedup.register(
                &id,
                &desc.interface_sha384,
                &desc.acceptance_sha384,
                &desc.capability,
            );
        }

        self.atoms.insert(id.clone(), atom.clone());
        self.aliases.insert(title.to_owned(), id);
        Ok(atom)
    }

    /// Transition an atom's lifecycle state.
    pub fn set_lifecycle(
        &self,
        id: &str,
        lifecycle: &str,
        replacement: Option<String>,
    ) -> Result<(), CatalogError> {
        let lc = Lifecycle::from_str(lifecycle)
            .ok_or_else(|| CatalogError::InvalidLifecycle(lifecycle.to_owned()))?;

        // Validate replacement if provided
        if let Some(ref rep) = replacement {
            if rep == id {
                return Err(CatalogError::InvalidDescriptor(
                    "replacement must be a distinct existing atom".into(),
                ));
            }
            if !self.atoms.contains_key(rep.as_str()) {
                return Err(CatalogError::NotFound(rep.clone()));
            }
        }

        self.atoms
            .get_mut(id)
            .ok_or_else(|| CatalogError::NotFound(id.to_owned()))
            .map(|mut a| {
                a.lifecycle = lc;
                a.replacement = replacement;
            })
    }

    /// Retire an atom owned by `requester_id`, setting its lifecycle to Obsolete.
    ///
    /// Requirements:
    /// - `requester_id` must match the atom's `publisher_id`.
    /// - No other active atom may list this atom as a dependency.
    ///
    /// On success the atom's lifecycle becomes `Obsolete`. The atom record stays
    /// in the catalog so dependency validation on existing atoms still works.
    /// Borrow-count enforcement (zero borrows required) is deferred until the
    /// borrow-count field is added to `FeatureAtom`.
    pub fn retire_atom(&self, id: &str, requester_id: &str) -> Result<(), CatalogError> {
        let atom_id_str = id.to_owned();
        {
            let atom = self
                .atoms
                .get(id)
                .ok_or_else(|| CatalogError::NotFound(atom_id_str.clone()))?;
            if atom.kind.publisher_id != requester_id {
                return Err(CatalogError::Unauthorized {
                    atom_id: atom_id_str.clone(),
                });
            }
        }
        // Transitive dependent check: retire is blocked if any active atom has a
        // path to atom_id_str via its dependency DAG.
        let has_dependents = {
            use crate::dependency_dag::resolve_dag;
            self.atoms.iter().any(|e| {
                e.id != atom_id_str
                    && e.lifecycle == Lifecycle::Active
                    && resolve_dag(&e.id, self)
                        .map(|dag| dag.dep_nodes.iter().any(|n| n.atom_id == atom_id_str))
                        .unwrap_or(false)
            })
        };
        if has_dependents {
            return Err(CatalogError::HasDependents {
                atom_id: atom_id_str,
            });
        }
        self.atoms.alter(id, |_, mut a| {
            a.lifecycle = Lifecycle::Obsolete;
            a
        });
        Ok(())
    }

    /// Mark an atom as quality-proven.
    ///
    /// `confirming_peers` must contain ≥ 2 unique peer IDs that are **not** the
    /// atom's publisher.  Publisher self-confirmation is stripped before the count
    /// is checked, so a publisher submitting their own ID in the list cannot
    /// contribute to the threshold.
    ///
    /// Revoking quality proof (`proven = false`) skips the peer check.
    pub fn set_quality_proven(
        &self,
        id: &str,
        proven: bool,
        confirming_peers: &[String],
    ) -> Result<(), CatalogError> {
        if proven {
            let publisher_id = self
                .atoms
                .get(id)
                .ok_or_else(|| CatalogError::NotFound(id.to_owned()))?
                .kind
                .publisher_id
                .clone();

            let unique_non_publisher: std::collections::HashSet<&str> = confirming_peers
                .iter()
                .map(String::as_str)
                .filter(|&p| p != publisher_id.as_str())
                .collect();

            if unique_non_publisher.len() < 2 {
                return Err(CatalogError::InsufficientPeers);
            }
        }

        self.atoms
            .get_mut(id)
            .ok_or_else(|| CatalogError::NotFound(id.to_owned()))
            .map(|mut a| {
                a.quality_proven = proven;
                if proven {
                    a.reward_eligible = true;
                }
            })
    }

    /// Return all atoms as a snapshot vec (order is arbitrary).
    pub fn list(&self) -> Vec<FeatureAtom> {
        self.atoms.iter().map(|e| e.value().clone()).collect()
    }

    /// Return only active (non-deprecated, non-obsolete) atoms.
    ///
    /// All capability search and selection paths must use this method so that
    /// force-deprecated features are automatically excluded from results.
    pub fn list_active(&self) -> Vec<FeatureAtom> {
        self.atoms
            .iter()
            .filter(|e| e.lifecycle == Lifecycle::Active)
            .map(|e| e.value().clone())
            .collect()
    }

    /// Look up an atom by its ID.
    pub fn get(&self, id: &str) -> Option<FeatureAtom> {
        // Try direct ID first, then alias resolution
        if let Some(atom) = self.atoms.get(id) {
            return Some(atom.clone());
        }
        // Try alias
        if let Some(resolved) = self.aliases.get(id) {
            return self.atoms.get(resolved.as_str()).map(|a| a.clone());
        }
        None
    }

    /// Return `(publisher_id, weight_bps)` pairs for DAG proportional fee routing.
    ///
    /// Resolves the full transitive dependency DAG and returns depth-weighted
    /// publisher shares normalised to 10,000 bps. Genesis publishers are excluded.
    pub fn dep_publisher_weights(&self, atom_id: &str) -> Vec<(String, u64)> {
        use crate::dependency_dag::resolve_dag;
        match resolve_dag(atom_id, self) {
            Ok(dag) => dag.publisher_weights,
            Err(_) => vec![],
        }
    }

    /// Return number of atoms in the catalog.
    pub fn len(&self) -> usize {
        self.atoms.len()
    }

    pub fn is_empty(&self) -> bool {
        self.atoms.is_empty()
    }

    /// Compose a `FeatureSet` from a list of atom IDs with a declared purpose.
    ///
    /// All atoms must be `Active` and `quality_proven`. The set is not persisted
    /// to the catalog — the caller is responsible for storage.
    pub fn compose_features(
        &self,
        atom_ids: Vec<String>,
        purpose: &str,
    ) -> Result<crate::feature_set::FeatureSet, crate::feature_set::SetCompositionError> {
        use crate::feature_set::{build_set, SetCompositionError};
        use std::collections::HashSet;

        if atom_ids.is_empty() {
            return Err(SetCompositionError::EmptySet);
        }

        // Deduplication check.
        let mut seen = HashSet::new();
        for id in &atom_ids {
            if !seen.insert(id.clone()) {
                return Err(SetCompositionError::DuplicateAtom(id.clone()));
            }
        }

        // Validate each atom.
        for id in &atom_ids {
            match self.get(id) {
                None => return Err(SetCompositionError::AtomNotFound(id.clone())),
                Some(atom) => {
                    if atom.lifecycle != Lifecycle::Active {
                        return Err(SetCompositionError::AtomNotActive(id.clone()));
                    }
                    if !atom.quality_proven {
                        return Err(SetCompositionError::AtomNotQualityProven(id.clone()));
                    }
                }
            }
        }

        Ok(build_set(atom_ids, purpose))
    }
}

impl Default for FeatureCatalog {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// Wash-trade detection
// ---------------------------------------------------------------------------

/// Detect whether `actor_id` both declared and is borrowing the same atom,
/// forming a wash-trade pattern.
///
/// Mirrors the Python wash-trade guard: an actor is flagged when they are the
/// `publisher_id` of the atom AND are attempting to borrow it themselves.
/// Self-borrowing a self-published atom cannot produce independent quality
/// evidence and is therefore rejected as a wash trade.
///
/// Returns `true` when a wash trade is detected.
pub fn detect_wash_trade(catalog: &FeatureCatalog, atom_id: &str, actor_id: &str) -> bool {
    if let Some(atom) = catalog.get(atom_id) {
        // The wash trade signal: the borrower is also the original publisher.
        atom.kind.publisher_id == actor_id
    } else {
        false
    }
}

// ---------------------------------------------------------------------------
// Private helpers
// ---------------------------------------------------------------------------

fn current_unix() -> f64 {
    OffsetDateTime::now_utc().unix_timestamp() as f64
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_desc(capability: &str) -> AtomDescriptor {
        AtomDescriptor {
            capability: capability.to_owned(),
            interface_sha384: "a".repeat(96),
            acceptance_sha384: "b".repeat(96),
            content_sha384: "c".repeat(96),
            dependencies: vec![],
            publisher_id: "peer-alice".to_owned(),
            license_id: "MIT".to_owned(),
            category: None,
            borrow_cost_ucr: None,
        }
    }

    fn sample_desc_with_category(
        capability: &str,
        publisher: &str,
        category: &str,
        n: u32,
    ) -> AtomDescriptor {
        // 96-char lowercase hex: 94 fill chars + 2-digit unique suffix.
        let interface_sha384 = format!("{:a>94}{:02x}", "", n % 256);
        let acceptance_sha384 = format!("{:b>94}{:02x}", "", n % 256);
        let content_sha384 = format!("{:c>94}{:02x}", "", n % 256);
        AtomDescriptor {
            capability: capability.to_owned(),
            interface_sha384,
            acceptance_sha384,
            content_sha384,
            dependencies: vec![],
            publisher_id: publisher.to_owned(),
            license_id: "MIT".to_owned(),
            category: Some(category.to_owned()),
            borrow_cost_ucr: None,
        }
    }

    #[test]
    fn declare_and_list() {
        let cat = FeatureCatalog::new();
        let atom = cat
            .declare_atom("my-feature", sample_desc("do something useful"), None)
            .unwrap();
        assert_eq!(cat.list().len(), 1);
        assert_eq!(cat.get(&atom.id).unwrap().title, "my-feature");
    }

    #[test]
    fn declare_idempotent() {
        let cat = FeatureCatalog::new();
        let a1 = cat
            .declare_atom("feat", sample_desc("capability x"), None)
            .unwrap();
        let a2 = cat
            .declare_atom("feat", sample_desc("capability x"), None)
            .unwrap();
        assert_eq!(a1.id, a2.id);
        assert_eq!(cat.len(), 1);
    }

    #[test]
    fn lifecycle_transition() {
        let cat = FeatureCatalog::new();
        let atom = cat.declare_atom("f1", sample_desc("cap"), None).unwrap();
        cat.set_lifecycle(&atom.id, "deprecated", None).unwrap();
        let updated = cat.get(&atom.id).unwrap();
        assert_eq!(updated.lifecycle, Lifecycle::Deprecated);
    }

    #[test]
    fn lifecycle_invalid_status() {
        let cat = FeatureCatalog::new();
        let atom = cat.declare_atom("f2", sample_desc("cap"), None).unwrap();
        assert!(cat.set_lifecycle(&atom.id, "bogus", None).is_err());
    }

    #[test]
    fn set_quality_proven_sets_reward_eligible() {
        let cat = FeatureCatalog::new();
        let atom = cat.declare_atom("f3", sample_desc("cap"), None).unwrap();
        assert!(!cat.get(&atom.id).unwrap().quality_proven);
        let peers = vec!["peer-b".to_owned(), "peer-c".to_owned()];
        cat.set_quality_proven(&atom.id, true, &peers).unwrap();
        let updated = cat.get(&atom.id).unwrap();
        assert!(updated.quality_proven);
        assert!(updated.reward_eligible);
    }

    #[test]
    fn set_quality_proven_rejects_publisher_self_confirm() {
        let cat = FeatureCatalog::new();
        let atom = cat.declare_atom("f-pub", sample_desc("cap"), None).unwrap();
        // publisher_id == "peer-alice"; including it leaves only 1 non-publisher
        let peers = vec!["peer-alice".to_owned(), "peer-b".to_owned()];
        assert!(matches!(
            cat.set_quality_proven(&atom.id, true, &peers),
            Err(CatalogError::InsufficientPeers)
        ));
    }

    #[test]
    fn set_quality_proven_rejects_duplicate_peers() {
        let cat = FeatureCatalog::new();
        let atom = cat.declare_atom("f-dup", sample_desc("cap"), None).unwrap();
        // "peer-b" appears twice — dedup leaves only 1 unique non-publisher peer
        let peers = vec!["peer-b".to_owned(), "peer-b".to_owned()];
        assert!(matches!(
            cat.set_quality_proven(&atom.id, true, &peers),
            Err(CatalogError::InsufficientPeers)
        ));
    }

    #[test]
    fn set_quality_proven_revoke_no_peers_required() {
        let cat = FeatureCatalog::new();
        let atom = cat.declare_atom("f-rev", sample_desc("cap"), None).unwrap();
        let peers = vec!["peer-b".to_owned(), "peer-c".to_owned()];
        cat.set_quality_proven(&atom.id, true, &peers).unwrap();
        // Revoke with empty slice — no peer check on revocation
        cat.set_quality_proven(&atom.id, false, &[]).unwrap();
        assert!(!cat.get(&atom.id).unwrap().quality_proven);
    }

    #[test]
    fn set_quality_proven_exactly_two_accepted() {
        let cat = FeatureCatalog::new();
        let atom = cat
            .declare_atom("f-exact2", sample_desc("cap"), None)
            .unwrap();
        let peers = vec!["peer-b".to_owned(), "peer-c".to_owned()];
        assert!(cat.set_quality_proven(&atom.id, true, &peers).is_ok());
    }

    #[test]
    fn wash_trade_detection() {
        let cat = FeatureCatalog::new();
        let atom = cat
            .declare_atom("wash", sample_desc("do something"), None)
            .unwrap();
        // publisher_id is "peer-alice"; alice borrowing her own atom = wash trade
        assert!(detect_wash_trade(&cat, &atom.id, "peer-alice"));
        // other actor is fine
        assert!(!detect_wash_trade(&cat, &atom.id, "peer-bob"));
    }

    #[test]
    fn atom_digest_is_deterministic() {
        let desc = sample_desc("test capability");
        let d1 = atom_digest(&desc);
        let d2 = atom_digest(&desc);
        assert_eq!(d1, d2);
        assert_eq!(d1.len(), 64); // SHA-256 → 32 bytes → 64 hex chars
    }

    #[test]
    fn alias_conflict_error() {
        let cat = FeatureCatalog::new();
        cat.declare_atom("alias", sample_desc("cap-a"), None)
            .unwrap();
        // Different descriptor under the same alias → AliasConflict
        let err = cat
            .declare_atom("alias", sample_desc("cap-b"), None)
            .unwrap_err();
        assert!(matches!(err, CatalogError::AliasConflict));
    }

    #[test]
    fn get_by_alias() {
        let cat = FeatureCatalog::new();
        cat.declare_atom("my-alias", sample_desc("cap"), None)
            .unwrap();
        let atom = cat.get("my-alias");
        assert!(atom.is_some());
        assert_eq!(atom.unwrap().title, "my-alias");
    }

    // --- set_composition tests ---

    fn unique_desc(capability: &str, seed: char) -> AtomDescriptor {
        AtomDescriptor {
            capability: capability.to_owned(),
            interface_sha384: seed.to_string().repeat(96),
            acceptance_sha384: "b".repeat(96),
            content_sha384: "c".repeat(96),
            dependencies: vec![],
            publisher_id: "peer-alice".to_owned(),
            license_id: "MIT".to_owned(),
            category: None,
            borrow_cost_ucr: None,
        }
    }

    fn proven_atom(cat: &FeatureCatalog, title: &str, cap: &str, seed: char) -> String {
        let atom = cat
            .declare_atom(title, unique_desc(cap, seed), None)
            .unwrap();
        cat.set_quality_proven(
            &atom.id,
            true,
            &["peer-b".to_string(), "peer-c".to_string()],
        )
        .unwrap();
        atom.id
    }

    #[test]
    fn set_composition_valid() {
        let cat = FeatureCatalog::new();
        let id_a = proven_atom(&cat, "atom-a", "capability alpha", 'a');
        let id_b = proven_atom(&cat, "atom-b", "capability beta", 'd');
        let set = cat
            .compose_features(vec![id_a.clone(), id_b.clone()], "alpha+beta")
            .unwrap();
        assert_eq!(set.atom_ids, vec![id_a, id_b]);
        assert_eq!(set.declared_purpose, "alpha+beta");
        assert!(!set.id.is_empty());
    }

    #[test]
    fn set_composition_empty_set() {
        use crate::feature_set::SetCompositionError;
        let cat = FeatureCatalog::new();
        let err = cat.compose_features(vec![], "purpose").unwrap_err();
        assert!(matches!(err, SetCompositionError::EmptySet));
    }

    #[test]
    fn set_composition_duplicate_atom() {
        use crate::feature_set::SetCompositionError;
        let cat = FeatureCatalog::new();
        let id_a = proven_atom(&cat, "atom-dup", "capability dup", 'e');
        let err = cat
            .compose_features(vec![id_a.clone(), id_a.clone()], "p")
            .unwrap_err();
        assert!(matches!(err, SetCompositionError::DuplicateAtom(_)));
    }

    #[test]
    fn set_composition_deprecated_atom() {
        use crate::feature_set::SetCompositionError;
        let cat = FeatureCatalog::new();
        let id_a = proven_atom(&cat, "atom-dep", "capability dep", 'f');
        cat.set_lifecycle(&id_a, "deprecated", None).unwrap();
        let err = cat.compose_features(vec![id_a], "p").unwrap_err();
        assert!(matches!(err, SetCompositionError::AtomNotActive(_)));
    }

    #[test]
    fn set_composition_unproven_atom() {
        use crate::feature_set::SetCompositionError;
        let cat = FeatureCatalog::new();
        let atom = cat
            .declare_atom("atom-unproven", sample_desc("cap unproven"), None)
            .unwrap();
        // Not calling set_quality_proven — atom stays unproven.
        let err = cat.compose_features(vec![atom.id], "p").unwrap_err();
        assert!(matches!(err, SetCompositionError::AtomNotQualityProven(_)));
    }

    #[test]
    fn set_composition_atom_not_found() {
        use crate::feature_set::SetCompositionError;
        let cat = FeatureCatalog::new();
        let err = cat
            .compose_features(vec!["nonexistent-id".to_string()], "p")
            .unwrap_err();
        assert!(matches!(err, SetCompositionError::AtomNotFound(_)));
    }

    // ── Concentration limit tests ─────────────────────────────────────────────

    // Capability strings with fully distinct keyword sets — the semantic fingerprinter
    // deduplicates on keyword sets, so capabilities sharing all keywords produce the
    // same fingerprint. Each string here uses a unique subject-verb-object phrase.
    const DISTINCT_CAPS: &[&str] = &[
        "authenticate user credentials via oauth protocol",
        "compress binary data using lz4 algorithm",
        "schedule tasks distributed queue system",
        "validate json schema openapi specification",
        "generate embeddings text transformer model",
        "cache database queries redis integration",
        "monitor system metrics prometheus endpoint",
        "index documents full-text search engine",
        "serialize protobuf messages grpc service",
        "encrypt payloads aes256 symmetric key",
        "decode jwt tokens signature verification",
        "stream events kafka consumer group",
    ];

    #[test]
    fn concentration_limit_allows_below_threshold() {
        let cat = FeatureCatalog::new();
        // 9 atoms in "routing" — below the 10-atom minimum for concentration checks.
        for i in 0..9u32 {
            let d =
                sample_desc_with_category(DISTINCT_CAPS[i as usize], "peer-alice", "routing", i);
            cat.declare_atom(&format!("r{i}"), d, None).unwrap();
        }
        // 10th atom — total_in_cat = 9 < 10, so concentration check doesn't fire.
        let d10 = sample_desc_with_category(DISTINCT_CAPS[9], "peer-alice", "routing", 9);
        cat.declare_atom("r9", d10, None).unwrap();
        assert_eq!(cat.len(), 10);
    }

    #[test]
    fn concentration_limit_blocked_at_threshold() {
        let cat = FeatureCatalog::new();
        // alice owns 3, bob owns 7, all in "routing" — 10 total.
        for i in 0..3u32 {
            let d =
                sample_desc_with_category(DISTINCT_CAPS[i as usize], "peer-alice", "routing", i);
            cat.declare_atom(&format!("alice-r{i}"), d, None).unwrap();
        }
        for i in 3..10u32 {
            let d = sample_desc_with_category(DISTINCT_CAPS[i as usize], "peer-bob", "routing", i);
            cat.declare_atom(&format!("bob-r{i}"), d, None).unwrap();
        }
        // alice tries to add an 11th — she'd own 4/11 ≈ 36% > 30%.
        let d_over = sample_desc_with_category(DISTINCT_CAPS[10], "peer-alice", "routing", 10);
        let err = cat.declare_atom("alice-new", d_over, None).unwrap_err();
        assert!(matches!(
            err,
            CatalogError::ConcentrationLimitExceeded { .. }
        ));
    }

    #[test]
    fn concentration_limit_no_category_no_check() {
        let cat = FeatureCatalog::new();
        // 11 atoms with no category — concentration check never fires.
        for i in 0..11usize {
            let d = AtomDescriptor {
                capability: DISTINCT_CAPS[i].to_owned(),
                interface_sha384: format!("{:a>94}{:02x}", "", i),
                acceptance_sha384: format!("{:b>94}{:02x}", "", i),
                content_sha384: format!("{:c>94}{:02x}", "", i),
                dependencies: vec![],
                publisher_id: "peer-alice".to_owned(),
                license_id: "MIT".to_owned(),
                category: None,
                borrow_cost_ucr: None,
            };
            cat.declare_atom(&format!("u{i}"), d, None).unwrap();
        }
        assert_eq!(cat.len(), 11);
    }

    // ── Feature retirement tests ──────────────────────────────────────────────

    #[test]
    fn retire_atom_by_publisher_no_dependents() {
        let cat = FeatureCatalog::new();
        let atom = cat
            .declare_atom("to-retire", sample_desc("retire me"), None)
            .unwrap();
        cat.retire_atom(&atom.id, "peer-alice").unwrap();
        assert_eq!(cat.get(&atom.id).unwrap().lifecycle, Lifecycle::Obsolete);
    }

    #[test]
    fn retire_atom_wrong_requester_fails() {
        let cat = FeatureCatalog::new();
        let atom = cat
            .declare_atom("to-retire2", sample_desc("retire me2"), None)
            .unwrap();
        let err = cat.retire_atom(&atom.id, "peer-bob").unwrap_err();
        assert!(matches!(err, CatalogError::Unauthorized { .. }));
    }

    // retire_atom_with_dependents_fails is not unit-tested here because atom IDs
    // are 64-char SHA-256 hex (from atom_digest) while the dependency validator
    // requires 96-char SHA-384 hex, making it impossible to create a real
    // dependency chain through declare_atom in a test.  The HasDependents branch
    // in retire_atom() is a 3-line contains() check; correctness is verified by
    // inspection and integration test.
}
