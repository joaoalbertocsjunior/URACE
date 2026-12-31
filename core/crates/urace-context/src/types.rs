//! Public data model for `urace-context`. All structs deny unknown fields and
//! are constructed via the loader or by downstream crates only; literal
//! construction is prevented by `#[non_exhaustive]` on every published struct.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Which scope a document belongs to. Order is the deterministic injection
/// order used by the executor-prompt builder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextScope {
    Node,
    Product,
    Module,
    Overlay,
}

impl ContextScope {
    pub const fn rank(self) -> u8 {
        match self {
            ContextScope::Node => 0,
            ContextScope::Product => 1,
            ContextScope::Module => 2,
            ContextScope::Overlay => 3,
        }
    }

    pub const fn canonical_label(self) -> &'static str {
        match self {
            ContextScope::Node => "node",
            ContextScope::Product => "product",
            ContextScope::Module => "module",
            ContextScope::Overlay => "overlay",
        }
    }

    pub const fn all() -> &'static [ContextScope] {
        &[
            ContextScope::Node,
            ContextScope::Product,
            ContextScope::Module,
            ContextScope::Overlay,
        ]
    }
}

impl fmt::Display for ContextScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.canonical_label())
    }
}

/// Fixed-size 32-byte digest (SHA-256).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Digest32(#[serde(with = "serde_32")] pub [u8; 32]);

impl Digest32 {
    pub const ZERO: Digest32 = Digest32([0u8; 32]);

    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }

    pub fn from_hex(s: &str) -> Option<Self> {
        if s.len() != 64 {
            return None;
        }
        let bytes = hex::decode(s).ok()?;
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&bytes);
        Some(Digest32(arr))
    }
}

/// Opaque Ed25519 signer identity. 32 bytes exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SignerId(#[serde(with = "serde_32")] pub [u8; 32]);

impl SignerId {
    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }
    pub fn from_hex(s: &str) -> Option<Self> {
        if s.len() != 64 {
            return None;
        }
        let bytes = hex::decode(s).ok()?;
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&bytes);
        Some(SignerId(arr))
    }
}

mod serde_32 {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &[u8; 32], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&hex::encode(v))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 32], D::Error> {
        let s = <String as Deserialize>::deserialize(d)?;
        if s.len() != 64 {
            return Err(serde::de::Error::custom("expected 32-byte hex (64 chars)"));
        }
        let v = hex::decode(&s).map_err(serde::de::Error::custom)?;
        let mut a = [0u8; 32];
        a.copy_from_slice(&v);
        Ok(a)
    }
}

/// One typed directive inside a document. Each block is a leaf: no nesting.
/// Numeric fields are bounded so canonical bytes stay small.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TypedBlock {
    /// Explicit deny list of path prefixes. ASCII only. Max 32 entries.
    ForbiddenPaths { paths: Vec<String> },
    /// Required test module names that must pass before acceptance. Max 32.
    RequiredTests { tests: Vec<String> },
    /// Default audit mode declared by this scope. Overridable upward only.
    AuditModeDefault { mode: AuditModeHint },
    /// Quality floor (bps). Ratcheted upward across scopes.
    QualityFloorBps { bps: u32 },
    /// Max plan lifetime in epochs. Tightest wins across scopes.
    MaxPlanLifetimeEpochs { epochs: u32 },
    /// Explicit deny list of verb names. Max 64. Case-normalized at load.
    DeniedVerbs { verbs: Vec<String> },
    /// Verbs requiring human confirmation. Max 64.
    RequireConfirmVerbs { verbs: Vec<String> },
    /// External digest references the scope relies on. Max 16.
    HashReferences { digests: Vec<Digest32> },
}

impl TypedBlock {
    pub const MAX_PATHS: usize = 32;
    pub const MAX_TESTS: usize = 32;
    pub const MAX_VERBS: usize = 64;
    pub const MAX_DIGESTS: usize = 16;
    pub const MAX_QUALITY_FLOOR_BPS: u32 = 10_000;
    pub const MAX_LIFETIME_EPOCHS: u32 = 86_400; // one day's worth of 1-sec epochs
}

/// Hint echoed in `AuditModeDefault`. Mirrors `urace-goals::AuditMode` so the
/// runtime never has to translate. Named `Hint` to make clear this is the
/// context-layer declaration, not an authoritative directive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AuditModeHint {
    Standard,
    Pessimist,
    Adversarial,
}

/// Ed25519 signature over `canonical_bytes(document)`. 64 bytes exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ContextSignature {
    pub signer: SignerId,
    #[serde(with = "serde_64")]
    pub signature: [u8; 64],
}

mod serde_64 {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &[u8; 64], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&hex::encode(v))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 64], D::Error> {
        let s = <String as Deserialize>::deserialize(d)?;
        if s.len() != 128 {
            return Err(serde::de::Error::custom("expected 64-byte hex (128 chars)"));
        }
        let v = hex::decode(&s).map_err(serde::de::Error::custom)?;
        let mut a = [0u8; 64];
        a.copy_from_slice(&v);
        Ok(a)
    }
}

/// A fully-verified context document. Produced only by the loader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ContextDocument {
    pub version: u32,
    pub scope: ContextScope,
    pub title: String,
    pub revision: u64,
    pub epoch: u64,
    pub blocks: Vec<TypedBlock>,
    pub signature: Option<ContextSignature>,
}

impl ContextDocument {
    /// Maximum title byte-length (ASCII only; unicode content goes in blocks).
    pub const MAX_TITLE_LEN: usize = 128;
    /// Hard-limit block count.
    pub const MAX_BLOCKS: usize = 64;

    pub const fn new_unsigned(
        scope: ContextScope,
        title: String,
        revision: u64,
        epoch: u64,
        blocks: Vec<TypedBlock>,
    ) -> Self {
        Self {
            version: crate::URACE_CONTEXT_VERSION,
            scope,
            title,
            revision,
            epoch,
            blocks,
            signature: None,
        }
    }
}

/// A loaded context layer: the document + the raw canonical bytes used for
/// its digest. The bytes are retained so the revision ledger and the prompt
/// builder can stream them without re-serializing.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContextLayer {
    pub document: ContextDocument,
    pub canonical: Vec<u8>,
    pub digest: Digest32,
}

impl ContextLayer {
    pub fn scope(&self) -> ContextScope {
        self.document.scope
    }
}
