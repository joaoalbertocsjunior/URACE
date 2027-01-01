//! H4 — Multi-brand aggregator executor catalog.
//!
//! An "aggregator" here is an external LLM gateway that fronts many
//! underlying models under one endpoint (OpenRouter, LiteLLM, Bedrock,
//! Vertex AI, …). Operators pick a brand + model string; this module
//! supplies the canonical defaults so the resulting `ExecutorEntry` is
//! correctly shaped for H3's `KindParams::Api` without the operator
//! having to memorise each brand's URL and auth header.
//!
//! Pure-policy: catalog + builder. No I/O, no adapter runtime.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::executor_kind_params::KindParams;
use crate::executor_roster::{ExecutorEntry, ExecutorKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AggregatorBrand {
    OpenRouter,
    LiteLlm,
    Bedrock,
    Vertex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AggregatorBrandSpec {
    pub brand: AggregatorBrand,
    pub display_name: &'static str,
    pub default_base_url: &'static str,
    pub auth_env_default: &'static str,
    pub method: &'static str,
}

pub const KNOWN_BRANDS: &[AggregatorBrandSpec] = &[
    AggregatorBrandSpec {
        brand: AggregatorBrand::OpenRouter,
        display_name: "OpenRouter",
        default_base_url: "https://openrouter.ai/api/v1/chat/completions",
        auth_env_default: "OPENROUTER_API_KEY",
        method: "POST",
    },
    AggregatorBrandSpec {
        brand: AggregatorBrand::LiteLlm,
        display_name: "LiteLLM",
        default_base_url: "http://localhost:4000/chat/completions",
        auth_env_default: "LITELLM_API_KEY",
        method: "POST",
    },
    AggregatorBrandSpec {
        brand: AggregatorBrand::Bedrock,
        display_name: "AWS Bedrock",
        default_base_url: "https://bedrock-runtime.us-east-1.amazonaws.com",
        auth_env_default: "AWS_BEDROCK_API_KEY",
        method: "POST",
    },
    AggregatorBrandSpec {
        brand: AggregatorBrand::Vertex,
        display_name: "Google Vertex AI",
        default_base_url:
            "https://us-central1-aiplatform.googleapis.com/v1/projects/-/locations/us-central1/publishers/google/models",
        auth_env_default: "GOOGLE_VERTEX_API_KEY",
        method: "POST",
    },
];

pub fn brand_spec(brand: AggregatorBrand) -> &'static AggregatorBrandSpec {
    KNOWN_BRANDS
        .iter()
        .find(|s| s.brand == brand)
        .expect("KNOWN_BRANDS covers every variant")
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum AggregatorBuildError {
    #[error("empty entry id")]
    EmptyId,
    #[error("empty model string for brand {brand:?}")]
    EmptyModel { brand: AggregatorBrand },
}

/// Build an executor roster entry + matching `KindParams::Api` for a
/// known aggregator brand.
///
/// - `id`: operator-facing name (`"openrouter-gpt4o"`).
/// - `brand`: which gateway.
/// - `model`: brand-specific model string (`"openai/gpt-4o"`,
///   `"anthropic/claude-3-5-sonnet"`, `"gemini-2.5-pro"`, …). Stored in
///   the entry's `model` field; adapters pass it through.
/// - `base_url_override`: use instead of brand default (local proxy, VPC
///   endpoint, …).
/// - `auth_env_override`: env var name for credentials; defaults to the
///   brand's canonical env var.
/// - `role_tags`: routing tags (e.g. `["main"]`, `["fallback"]`).
pub fn build_aggregator_entry(
    id: &str,
    brand: AggregatorBrand,
    model: &str,
    base_url_override: Option<&str>,
    auth_env_override: Option<&str>,
    role_tags: &[&str],
) -> Result<(ExecutorEntry, KindParams), AggregatorBuildError> {
    if id.is_empty() {
        return Err(AggregatorBuildError::EmptyId);
    }
    if model.is_empty() {
        return Err(AggregatorBuildError::EmptyModel { brand });
    }
    let spec = brand_spec(brand);
    let base_url = base_url_override
        .unwrap_or(spec.default_base_url)
        .to_owned();
    let auth_env = auth_env_override
        .unwrap_or(spec.auth_env_default)
        .to_owned();

    let entry = ExecutorEntry {
        id: id.into(),
        adapter: "http".into(),
        model: Some(model.into()),
        kind: ExecutorKind::Api,
        enabled: true,
        role_tags: role_tags.iter().map(|s| (*s).into()).collect(),
        timeout_override_secs: None,
        cost_hint_units: None,
        api_key_env: Some(auth_env),
    };
    let params = KindParams::Api {
        base_url,
        method: spec.method.to_owned(),
    };
    Ok((entry, params))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn h4_brand_catalog_covers_four_known() {
        assert_eq!(KNOWN_BRANDS.len(), 4);
        for b in [
            AggregatorBrand::OpenRouter,
            AggregatorBrand::LiteLlm,
            AggregatorBrand::Bedrock,
            AggregatorBrand::Vertex,
        ] {
            let s = brand_spec(b);
            assert_eq!(s.brand, b);
            assert!(!s.default_base_url.is_empty());
            assert!(!s.auth_env_default.is_empty());
            assert_eq!(s.method, "POST");
        }
    }

    #[test]
    fn h4_builder_fills_brand_defaults() {
        let (entry, params) = build_aggregator_entry(
            "or-gpt4o",
            AggregatorBrand::OpenRouter,
            "openai/gpt-4o",
            None,
            None,
            &["main"],
        )
        .unwrap();
        assert_eq!(entry.id, "or-gpt4o");
        assert_eq!(entry.adapter, "http");
        assert_eq!(entry.kind, ExecutorKind::Api);
        assert_eq!(entry.model.as_deref(), Some("openai/gpt-4o"));
        assert_eq!(entry.api_key_env.as_deref(), Some("OPENROUTER_API_KEY"));
        assert_eq!(entry.role_tags, vec!["main".to_string()]);
        match params {
            KindParams::Api { base_url, method } => {
                assert_eq!(base_url, "https://openrouter.ai/api/v1/chat/completions");
                assert_eq!(method, "POST");
            }
            _ => panic!("expected Api"),
        }
    }

    #[test]
    fn h4_builder_overrides_base_url_and_auth() {
        let (entry, params) = build_aggregator_entry(
            "litellm-local",
            AggregatorBrand::LiteLlm,
            "openai/gpt-4o-mini",
            Some("http://proxy.internal:4000/v1"),
            Some("INTERNAL_PROXY_KEY"),
            &[],
        )
        .unwrap();
        assert_eq!(entry.api_key_env.as_deref(), Some("INTERNAL_PROXY_KEY"));
        match params {
            KindParams::Api { base_url, .. } => {
                assert_eq!(base_url, "http://proxy.internal:4000/v1");
            }
            _ => panic!("expected Api"),
        }
    }

    #[test]
    fn h4_builder_rejects_empty_id() {
        let err = build_aggregator_entry(
            "",
            AggregatorBrand::Bedrock,
            "anthropic.claude-3-5-sonnet",
            None,
            None,
            &[],
        )
        .unwrap_err();
        assert_eq!(err, AggregatorBuildError::EmptyId);
    }

    #[test]
    fn h4_builder_rejects_empty_model() {
        let err =
            build_aggregator_entry("x", AggregatorBrand::Vertex, "", None, None, &[]).unwrap_err();
        assert_eq!(
            err,
            AggregatorBuildError::EmptyModel {
                brand: AggregatorBrand::Vertex
            }
        );
    }

    #[test]
    fn h4_builder_output_validates_in_h3() {
        use crate::executor_kind_params::validate_kind_params;
        use crate::executor_roster::ExecutorRosterConfig;

        let (entry, params) = build_aggregator_entry(
            "bedrock-claude",
            AggregatorBrand::Bedrock,
            "anthropic.claude-3-5-sonnet",
            None,
            None,
            &["main"],
        )
        .unwrap();
        let roster = ExecutorRosterConfig {
            entries: vec![entry],
        };
        assert!(roster.validate().is_ok());
        assert!(validate_kind_params(&roster, &[Some(params)]).is_ok());
    }

    #[test]
    fn h4_brand_serde_roundtrip() {
        for b in [
            AggregatorBrand::OpenRouter,
            AggregatorBrand::LiteLlm,
            AggregatorBrand::Bedrock,
            AggregatorBrand::Vertex,
        ] {
            let j = serde_json::to_string(&b).unwrap();
            let back: AggregatorBrand = serde_json::from_str(&j).unwrap();
            assert_eq!(back, b);
        }
    }

    #[test]
    fn h4_all_brands_have_unique_display_names() {
        let mut names: Vec<&str> = KNOWN_BRANDS.iter().map(|s| s.display_name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), KNOWN_BRANDS.len());
    }

    #[test]
    fn h4_all_brands_have_distinct_auth_envs() {
        let mut envs: Vec<&str> = KNOWN_BRANDS.iter().map(|s| s.auth_env_default).collect();
        envs.sort();
        envs.dedup();
        assert_eq!(envs.len(), KNOWN_BRANDS.len());
    }
}
