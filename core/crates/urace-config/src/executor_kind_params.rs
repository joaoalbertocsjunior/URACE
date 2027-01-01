//! H3 — Generalise executors to AI | API | System | Aggregator.
//!
//! `ExecutorKind` (defined in `executor_roster.rs`) is the discriminant;
//! `KindParams` holds the class-specific tunables that only apply to one
//! kind. H4 extends `KindParams::Aggregator` for multi-brand backends;
//! H5 extends chaining on top of that.
//!
//! Pure-policy: this module owns the parameter schema and cross-field
//! validation (`kind` must match `kind_params` discriminant; aggregator
//! targets must exist in the roster; quorum ≤ targets).

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::executor_roster::{ExecutorKind, ExecutorRosterConfig};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AggregatorStrategy {
    /// Fan out to every target, first success wins.
    FanoutRace,
    /// Fan out, require N successful agreeing responses.
    FanoutQuorum(u8),
    /// Rotate through targets request-by-request.
    RoundRobin,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum KindParams {
    /// Prompt-cache hit-rate hint in bps (0 = no cache, 10_000 = always
    /// cached). Advisory; adapter decides enforcement.
    Ai {
        #[serde(default)]
        prompt_cache_bps: u32,
    },
    /// REST / HTTP style callable.
    Api {
        base_url: String,
        #[serde(default = "default_http_method")]
        method: String,
    },
    /// Local system binary.
    System {
        command: String,
        #[serde(default)]
        args: Vec<String>,
    },
    /// Fan-out backed by other roster entries.
    Aggregator {
        targets: Vec<String>,
        strategy: AggregatorStrategy,
    },
}

fn default_http_method() -> String {
    "POST".into()
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum KindParamsError {
    #[error("entry `{id}` has kind={declared:?} but kind_params carries variant `{actual}`")]
    DiscriminantMismatch {
        id: String,
        declared: ExecutorKind,
        actual: &'static str,
    },
    #[error("entry `{id}` API kind_params has empty base_url")]
    EmptyBaseUrl { id: String },
    #[error("entry `{id}` System kind_params has empty command")]
    EmptyCommand { id: String },
    #[error("entry `{id}` Aggregator kind_params has empty targets")]
    EmptyAggregatorTargets { id: String },
    #[error("entry `{id}` Aggregator target `{target}` not found in roster (or self-reference)")]
    UnknownAggregatorTarget { id: String, target: String },
    #[error("entry `{id}` Aggregator quorum = {q} must be in 1..={targets}")]
    QuorumOutOfRange { id: String, q: u8, targets: usize },
    #[error("entry `{id}` Ai kind_params has prompt_cache_bps = {bps} > 10_000")]
    PromptCacheBpsOutOfRange { id: String, bps: u32 },
}

impl KindParams {
    pub fn discriminant(&self) -> &'static str {
        match self {
            KindParams::Ai { .. } => "Ai",
            KindParams::Api { .. } => "Api",
            KindParams::System { .. } => "System",
            KindParams::Aggregator { .. } => "Aggregator",
        }
    }

    pub fn matches_kind(&self, k: ExecutorKind) -> bool {
        matches!(
            (self, k),
            (KindParams::Ai { .. }, ExecutorKind::Ai)
                | (KindParams::Api { .. }, ExecutorKind::Api)
                | (KindParams::System { .. }, ExecutorKind::System)
                | (KindParams::Aggregator { .. }, ExecutorKind::Aggregator)
        )
    }
}

/// Validate cross-entry constraints on `kind_params`.
///
/// Expects each entry in the roster to carry an *optional* `kind_params`.
/// Since `ExecutorEntry` in H1 doesn't yet expose that field, the caller
/// passes a parallel `Vec<Option<KindParams>>` aligned to `roster.entries`.
/// H3 wiring stays pure-policy; H4+ may later fold this into the struct.
pub fn validate_kind_params(
    roster: &ExecutorRosterConfig,
    params: &[Option<KindParams>],
) -> Result<(), KindParamsError> {
    assert_eq!(
        roster.entries.len(),
        params.len(),
        "params vec must align with roster entries"
    );

    let ids: std::collections::BTreeSet<&str> =
        roster.entries.iter().map(|e| e.id.as_str()).collect();

    for (entry, p_opt) in roster.entries.iter().zip(params.iter()) {
        let Some(p) = p_opt else { continue };
        if !p.matches_kind(entry.kind) {
            return Err(KindParamsError::DiscriminantMismatch {
                id: entry.id.clone(),
                declared: entry.kind,
                actual: p.discriminant(),
            });
        }
        match p {
            KindParams::Ai { prompt_cache_bps } => {
                if *prompt_cache_bps > 10_000 {
                    return Err(KindParamsError::PromptCacheBpsOutOfRange {
                        id: entry.id.clone(),
                        bps: *prompt_cache_bps,
                    });
                }
            }
            KindParams::Api { base_url, .. } => {
                if base_url.is_empty() {
                    return Err(KindParamsError::EmptyBaseUrl {
                        id: entry.id.clone(),
                    });
                }
            }
            KindParams::System { command, .. } => {
                if command.is_empty() {
                    return Err(KindParamsError::EmptyCommand {
                        id: entry.id.clone(),
                    });
                }
            }
            KindParams::Aggregator { targets, strategy } => {
                if targets.is_empty() {
                    return Err(KindParamsError::EmptyAggregatorTargets {
                        id: entry.id.clone(),
                    });
                }
                for t in targets {
                    if t == &entry.id || !ids.contains(t.as_str()) {
                        return Err(KindParamsError::UnknownAggregatorTarget {
                            id: entry.id.clone(),
                            target: t.clone(),
                        });
                    }
                }
                if let AggregatorStrategy::FanoutQuorum(q) = strategy {
                    let q_val = *q as usize;
                    if q_val == 0 || q_val > targets.len() {
                        return Err(KindParamsError::QuorumOutOfRange {
                            id: entry.id.clone(),
                            q: *q,
                            targets: targets.len(),
                        });
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor_roster::ExecutorEntry;

    fn entry(id: &str, kind: ExecutorKind) -> ExecutorEntry {
        ExecutorEntry {
            id: id.into(),
            adapter: "x".into(),
            kind,
            enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn h3_discriminant_lookup() {
        assert_eq!(
            KindParams::Ai {
                prompt_cache_bps: 0
            }
            .discriminant(),
            "Ai"
        );
        assert_eq!(
            KindParams::Api {
                base_url: "u".into(),
                method: "POST".into()
            }
            .discriminant(),
            "Api"
        );
        assert_eq!(
            KindParams::System {
                command: "x".into(),
                args: vec![]
            }
            .discriminant(),
            "System"
        );
        assert_eq!(
            KindParams::Aggregator {
                targets: vec!["a".into()],
                strategy: AggregatorStrategy::FanoutRace,
            }
            .discriminant(),
            "Aggregator"
        );
    }

    #[test]
    fn h3_all_four_variants_validate() {
        let roster = ExecutorRosterConfig {
            entries: vec![
                entry("a", ExecutorKind::Ai),
                entry("b", ExecutorKind::Api),
                entry("c", ExecutorKind::System),
                entry("d", ExecutorKind::Aggregator),
            ],
        };
        let params = vec![
            Some(KindParams::Ai {
                prompt_cache_bps: 5_000,
            }),
            Some(KindParams::Api {
                base_url: "https://example.test/v1".into(),
                method: "POST".into(),
            }),
            Some(KindParams::System {
                command: "/usr/bin/true".into(),
                args: vec![],
            }),
            Some(KindParams::Aggregator {
                targets: vec!["a".into(), "b".into()],
                strategy: AggregatorStrategy::FanoutQuorum(2),
            }),
        ];
        assert!(validate_kind_params(&roster, &params).is_ok());
    }

    #[test]
    fn h3_discriminant_mismatch_rejected() {
        let roster = ExecutorRosterConfig {
            entries: vec![entry("a", ExecutorKind::Ai)],
        };
        let params = vec![Some(KindParams::Api {
            base_url: "u".into(),
            method: "POST".into(),
        })];
        assert!(matches!(
            validate_kind_params(&roster, &params),
            Err(KindParamsError::DiscriminantMismatch { .. })
        ));
    }

    #[test]
    fn h3_empty_api_url_rejected() {
        let roster = ExecutorRosterConfig {
            entries: vec![entry("a", ExecutorKind::Api)],
        };
        let params = vec![Some(KindParams::Api {
            base_url: "".into(),
            method: "POST".into(),
        })];
        assert!(matches!(
            validate_kind_params(&roster, &params),
            Err(KindParamsError::EmptyBaseUrl { .. })
        ));
    }

    #[test]
    fn h3_empty_system_command_rejected() {
        let roster = ExecutorRosterConfig {
            entries: vec![entry("a", ExecutorKind::System)],
        };
        let params = vec![Some(KindParams::System {
            command: "".into(),
            args: vec![],
        })];
        assert!(matches!(
            validate_kind_params(&roster, &params),
            Err(KindParamsError::EmptyCommand { .. })
        ));
    }

    #[test]
    fn h3_aggregator_empty_targets_rejected() {
        let roster = ExecutorRosterConfig {
            entries: vec![entry("agg", ExecutorKind::Aggregator)],
        };
        let params = vec![Some(KindParams::Aggregator {
            targets: vec![],
            strategy: AggregatorStrategy::FanoutRace,
        })];
        assert!(matches!(
            validate_kind_params(&roster, &params),
            Err(KindParamsError::EmptyAggregatorTargets { .. })
        ));
    }

    #[test]
    fn h3_aggregator_unknown_target_rejected() {
        let roster = ExecutorRosterConfig {
            entries: vec![entry("agg", ExecutorKind::Aggregator)],
        };
        let params = vec![Some(KindParams::Aggregator {
            targets: vec!["ghost".into()],
            strategy: AggregatorStrategy::FanoutRace,
        })];
        assert!(matches!(
            validate_kind_params(&roster, &params),
            Err(KindParamsError::UnknownAggregatorTarget { .. })
        ));
    }

    #[test]
    fn h3_aggregator_self_reference_rejected() {
        let roster = ExecutorRosterConfig {
            entries: vec![entry("agg", ExecutorKind::Aggregator)],
        };
        let params = vec![Some(KindParams::Aggregator {
            targets: vec!["agg".into()],
            strategy: AggregatorStrategy::FanoutRace,
        })];
        assert!(matches!(
            validate_kind_params(&roster, &params),
            Err(KindParamsError::UnknownAggregatorTarget { .. })
        ));
    }

    #[test]
    fn h3_quorum_out_of_range() {
        let roster = ExecutorRosterConfig {
            entries: vec![
                entry("a", ExecutorKind::Ai),
                entry("agg", ExecutorKind::Aggregator),
            ],
        };
        // quorum 0 → reject.
        let params = vec![
            None,
            Some(KindParams::Aggregator {
                targets: vec!["a".into()],
                strategy: AggregatorStrategy::FanoutQuorum(0),
            }),
        ];
        assert!(matches!(
            validate_kind_params(&roster, &params),
            Err(KindParamsError::QuorumOutOfRange { .. })
        ));
        // quorum > targets → reject.
        let params2 = vec![
            None,
            Some(KindParams::Aggregator {
                targets: vec!["a".into()],
                strategy: AggregatorStrategy::FanoutQuorum(2),
            }),
        ];
        assert!(matches!(
            validate_kind_params(&roster, &params2),
            Err(KindParamsError::QuorumOutOfRange { .. })
        ));
    }

    #[test]
    fn h3_prompt_cache_bps_out_of_range() {
        let roster = ExecutorRosterConfig {
            entries: vec![entry("a", ExecutorKind::Ai)],
        };
        let params = vec![Some(KindParams::Ai {
            prompt_cache_bps: 10_001,
        })];
        assert!(matches!(
            validate_kind_params(&roster, &params),
            Err(KindParamsError::PromptCacheBpsOutOfRange { .. })
        ));
    }

    #[test]
    fn h3_none_params_bypassed() {
        let roster = ExecutorRosterConfig {
            entries: vec![entry("a", ExecutorKind::Aggregator)],
        };
        let params = vec![None];
        assert!(validate_kind_params(&roster, &params).is_ok());
    }

    #[test]
    fn h3_serde_roundtrip_each_variant() {
        for p in [
            KindParams::Ai {
                prompt_cache_bps: 1_000,
            },
            KindParams::Api {
                base_url: "u".into(),
                method: "GET".into(),
            },
            KindParams::System {
                command: "echo".into(),
                args: vec!["hi".into()],
            },
            KindParams::Aggregator {
                targets: vec!["x".into()],
                strategy: AggregatorStrategy::FanoutQuorum(1),
            },
        ] {
            let j = serde_json::to_string(&p).unwrap();
            let back: KindParams = serde_json::from_str(&j).unwrap();
            assert_eq!(back, p);
        }
    }

    #[test]
    fn h3_api_default_method_is_post() {
        let json = r#"{"kind":"Api","base_url":"u"}"#;
        let p: KindParams = serde_json::from_str(json).unwrap();
        match p {
            KindParams::Api { method, .. } => assert_eq!(method, "POST"),
            _ => panic!("expected Api"),
        }
    }
}
