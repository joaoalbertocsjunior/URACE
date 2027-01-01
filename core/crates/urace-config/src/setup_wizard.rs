//! Setup wizard manifest + coverage audit.
//!
//! The wizard (`urace setup` CLI, not shipped by this crate) walks an
//! operator through every rail URACE needs wired before the runtime
//! starts. This module owns:
//!
//!   - The `WizardManifest` schema: an ordered list of `WizardStep`s,
//!     each tagged with the rail it wires.
//!   - A canonical manifest (`canonical_manifest()`) that lists the
//!     current required set of rails. New rails must add a step here;
//!     the `wizard_covers_every_rail` test fails fast when coverage
//!     slips.
//!   - A coverage auditor (`check_wizard_coverage`) that CI / the CLI
//!     can call to assert any custom manifest still covers all required
//!     rails and has no duplicate ids.
//!
//! Pure-policy: no filesystem, no I/O.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Rails the wizard must cover to produce a runnable node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Rail {
    Authority,
    Economics,
    Executor,
    Governance,
    Ledger,
    P2P,
    Settlement,
    Reserve,
    Observability,
}

impl Rail {
    pub fn all() -> &'static [Rail] {
        &[
            Rail::Authority,
            Rail::Economics,
            Rail::Executor,
            Rail::Governance,
            Rail::Ledger,
            Rail::P2P,
            Rail::Settlement,
            Rail::Reserve,
            Rail::Observability,
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WizardStep {
    pub id: String,
    pub title: String,
    pub required_rail: Rail,
    /// Components wired by this step (module paths, feature flags, etc.).
    /// Free-form; used by the CLI for display, not by the audit.
    pub wires_components: Vec<String>,
}

impl Default for WizardStep {
    fn default() -> Self {
        WizardStep {
            id: String::new(),
            title: String::new(),
            required_rail: Rail::Authority,
            wires_components: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WizardManifest {
    pub steps: Vec<WizardStep>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverageReport {
    pub covered_rails: Vec<Rail>,
    pub missing_rails: Vec<Rail>,
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum WizardError {
    #[error("duplicate wizard step id `{id}`")]
    DuplicateId { id: String },
    #[error("wizard step `{id}` has empty title")]
    EmptyTitle { id: String },
    #[error("wizard step has empty id")]
    EmptyId,
}

/// Verifies the manifest is well-formed and reports rail coverage against
/// `required_rails`. An empty `missing_rails` vec means coverage is
/// complete.
pub fn check_wizard_coverage(
    manifest: &WizardManifest,
    required_rails: &[Rail],
) -> Result<CoverageReport, WizardError> {
    let mut seen_ids: BTreeSet<&str> = BTreeSet::new();
    for s in &manifest.steps {
        if s.id.is_empty() {
            return Err(WizardError::EmptyId);
        }
        if s.title.is_empty() {
            return Err(WizardError::EmptyTitle { id: s.id.clone() });
        }
        if !seen_ids.insert(s.id.as_str()) {
            return Err(WizardError::DuplicateId { id: s.id.clone() });
        }
    }
    let covered: BTreeSet<Rail> = manifest.steps.iter().map(|s| s.required_rail).collect();
    let required: BTreeSet<Rail> = required_rails.iter().copied().collect();
    let missing: Vec<Rail> = required.difference(&covered).copied().collect();
    let mut covered_vec: Vec<Rail> = covered.into_iter().collect();
    covered_vec.sort();
    Ok(CoverageReport {
        covered_rails: covered_vec,
        missing_rails: missing,
    })
}

fn step(id: &str, title: &str, rail: Rail, wires: &[&str]) -> WizardStep {
    WizardStep {
        id: id.into(),
        title: title.into(),
        required_rail: rail,
        wires_components: wires.iter().map(|s| (*s).into()).collect(),
    }
}

/// Canonical wizard manifest. Every URACE rail has exactly one step.
/// When a new rail ships, append its step here — the
/// `wizard_covers_every_rail` test enforces it.
pub fn canonical_manifest() -> WizardManifest {
    WizardManifest {
        steps: vec![
            step(
                "authority",
                "Configure governance guard and authority pipeline",
                Rail::Authority,
                &[
                    "urace-authority::GovernanceGuard",
                    "urace-authority::AuthorizationPipeline",
                ],
            ),
            step(
                "ledger",
                "Initialize HMAC-chained ledger and audit store",
                Rail::Ledger,
                &["urace-ledger", "urace-audit-types"],
            ),
            step(
                "economics",
                "Set economy mode (paid/off) and sub-pool split",
                Rail::Economics,
                &[
                    "urace-config::EconomyMode",
                    "urace-economics::SubPoolRegistry",
                ],
            ),
            step(
                "executor",
                "Pick executor roster preset and provision API keys",
                Rail::Executor,
                &["urace-config::ExecutorRosterConfig", "urace-executor"],
            ),
            step(
                "governance",
                "Activate epoch anchor, breaker, and emergency dispatch",
                Rail::Governance,
                &[
                    "urace-governance::EpochAnchor",
                    "urace-governance::EmergencyDispatch",
                ],
            ),
            step(
                "p2p",
                "Join DHT and declare relay / sybil collateral",
                Rail::P2P,
                &["urace-p2p"],
            ),
            step(
                "settlement",
                "Choose settlement rail (USDC default; lightning behind feature flag)",
                Rail::Settlement,
                &["urace-settlement", "urace-config::PegConfig"],
            ),
            step(
                "reserve",
                "Wire cold-reserve oracle and reconciliation cadence",
                Rail::Reserve,
                &[
                    "urace-economics::ReserveOracle",
                    "urace-settlement::CustodyReconciler",
                ],
            ),
            step(
                "observability",
                "Bring up tracing, reserve dashboard, and proof-of-reserves endpoints",
                Rail::Observability,
                &["urace-web::routes::reserve"],
            ),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wizard_canonical_manifest_validates() {
        let m = canonical_manifest();
        let report = check_wizard_coverage(&m, Rail::all()).unwrap();
        assert!(
            report.missing_rails.is_empty(),
            "canonical manifest is missing rails: {:?}",
            report.missing_rails
        );
    }

    #[test]
    fn wizard_covers_every_rail() {
        let m = canonical_manifest();
        let covered: BTreeSet<Rail> = m.steps.iter().map(|s| s.required_rail).collect();
        for &r in Rail::all() {
            assert!(
                covered.contains(&r),
                "canonical manifest missing rail {:?}",
                r
            );
        }
    }

    #[test]
    fn wizard_duplicate_id_rejected() {
        let m = WizardManifest {
            steps: vec![
                step("a", "A", Rail::Authority, &[]),
                step("a", "B", Rail::Ledger, &[]),
            ],
        };
        assert!(matches!(
            check_wizard_coverage(&m, &[]),
            Err(WizardError::DuplicateId { .. })
        ));
    }

    #[test]
    fn wizard_empty_id_rejected() {
        let m = WizardManifest {
            steps: vec![step("", "title", Rail::Authority, &[])],
        };
        assert!(matches!(
            check_wizard_coverage(&m, &[]),
            Err(WizardError::EmptyId)
        ));
    }

    #[test]
    fn wizard_empty_title_rejected() {
        let m = WizardManifest {
            steps: vec![step("x", "", Rail::Authority, &[])],
        };
        assert!(matches!(
            check_wizard_coverage(&m, &[]),
            Err(WizardError::EmptyTitle { .. })
        ));
    }

    #[test]
    fn wizard_partial_coverage_reported() {
        let m = WizardManifest {
            steps: vec![step("x", "Authority only", Rail::Authority, &[])],
        };
        let report = check_wizard_coverage(&m, Rail::all()).unwrap();
        assert_eq!(report.covered_rails, vec![Rail::Authority]);
        assert!(report.missing_rails.contains(&Rail::Ledger));
        assert!(report.missing_rails.contains(&Rail::Executor));
    }

    #[test]
    fn wizard_empty_manifest_misses_everything() {
        let m = WizardManifest::default();
        let report = check_wizard_coverage(&m, Rail::all()).unwrap();
        assert!(report.covered_rails.is_empty());
        assert_eq!(report.missing_rails.len(), Rail::all().len());
    }

    #[test]
    fn wizard_step_ids_unique_in_canonical() {
        let m = canonical_manifest();
        let mut ids: Vec<&str> = m.steps.iter().map(|s| s.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), m.steps.len());
    }

    #[test]
    fn wizard_rails_all_has_no_duplicates() {
        let mut seen: Vec<Rail> = Rail::all().to_vec();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), Rail::all().len());
    }

    #[test]
    fn wizard_serde_roundtrip_manifest() {
        let m = canonical_manifest();
        let j = serde_json::to_string(&m).unwrap();
        let back: WizardManifest = serde_json::from_str(&j).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn wizard_canonical_step_count_matches_rails() {
        let m = canonical_manifest();
        assert_eq!(
            m.steps.len(),
            Rail::all().len(),
            "wizard must have one step per rail"
        );
    }
}
