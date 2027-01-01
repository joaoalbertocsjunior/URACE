//! `urace-context` — Glue #4.5. Signed, revocable, byte-budgeted context
//! layer injected into every executor prompt. Four scopes:
//!
//! * **Node**   — operator-wide policy (one file per node).
//! * **Product** — per-repo policy (one file per repository).
//! * **Module** — per-crate policy (one file per module / crate).
//! * **Overlay** — local, unsigned, operator-only deltas (may be empty).
//!
//! The crate produces a strict pipeline from on-disk markdown + Ed25519
//! sidecar signatures to a deterministic byte stream that is:
//!
//!   * digested and bound into the [`PlanContext`] (see
//!     `urace-goals::plan_context`) via four `*_context_digest` fields,
//!   * injected into executor prompts via [`prompt::assemble`] with
//!     `<<urace.ctx.node>>`, `<<urace.ctx.product>>`, `<<urace.ctx.module>>`,
//!     `<<urace.ctx.overlay>>` delimiters,
//!   * appended to a HMAC-chained [`revisions::ContextRevisionLedger`] so that
//!     the realized content is byte-identical on replay,
//!   * compared mid-flight against the realized executor environment via the
//!     [`drift::ContextDriftDetector`] gate.
//!
//! # Invariants (summary of design §A..W)
//!
//! 1. Every published document carries an Ed25519 signature; unsigned files
//!    are rejected unless loaded as `Overlay` (which is operator-trusted and
//!    local-only).
//! 2. Canonical bytes are length-prefix only; no whitespace variance can
//!    change the digest.
//! 3. Byte budgets are hard (node 4 KiB, product 8 KiB, module 2 KiB,
//!    overlay 2 KiB, aggregate ≤ 20_480 bytes) and enforced at load.
//! 4. Sanitizer runs before the hash — invisible chars, HTML tags, role
//!    prefixes, base64 blobs, forbidden URL schemes, and all three reserved
//!    phrases (`override authority`, `bypass authority`, `ignore authority`)
//!    cause load rejection.
//! 5. Signer trust is delegated to `urace-authority` (`RevocationRegistry` +
//!    operator trust-root set).
//! 6. Determinism: no wall clock, no `HashMap`, no float. Public byte stream
//!    is NFC-normalized and LF-only.
//! 7. Collision-free with `CLAUDE.md`, `AGENTS.md`, `.cursorrules`: file
//!    names are `node.md`, `URACE.md`, `URACE.md` (per crate), `URACE.local.md`.
//! 8. Fail-closed: any step that cannot complete returns the appropriate
//!    [`ContextError`] variant; callers must treat these as deny.

pub mod budget;
pub mod canonical;
pub mod drift;
pub mod loader;
pub mod metrics;
pub mod prompt;
pub mod revisions;
pub mod sanitizer;
pub mod types;

pub use budget::{BudgetError, ByteBudget, DEFAULT_AGGREGATE_BUDGET_BYTES};
pub use canonical::{
    canonical_bytes, digest_hex, CONTEXT_DOCUMENT_DOMAIN, CONTEXT_DOCUMENT_VERSION,
};
pub use drift::{
    detect_context_drift, resolve_context_drift_bonded, BondedContextBlockReason,
    BondedContextVerdict, ContextDriftConfig, ContextDriftConfigError, ContextDriftReport,
    ContextDriftVerdict, RealizedContext, ScopeDriftState,
};
pub use loader::{load_and_verify, ContextError, LoadInput, LoaderConfig, LoaderOutput, TrustRoot};
pub use metrics::{ContextMetrics, ContextMetricsSnapshot, MetricCounter};
pub use prompt::{assemble, ConcatDigest, PromptSections, PROMPT_SEPARATORS};
pub use revisions::{ContextRevisionError, ContextRevisionLedger, RevisionEntry};
pub use sanitizer::{sanitize, SanitizeError, SanitizeOptions, RESERVED_PHRASES};
pub use types::{
    ContextDocument, ContextLayer, ContextScope, ContextSignature, Digest32, SignerId, TypedBlock,
};

/// Explicit crate-level version. Bump on canonical-byte format change.
pub const URACE_CONTEXT_VERSION: u32 = 1;
