//! TriggerChain → in-toto supply chain link sequence.
//!
//! Each element of the trigger chain becomes a material entry in the link
//! record, enabling full provenance tracing from root goal to final output.
//! Sigstore attestations gain a `urace.trigger_chain_root` claim.

use serde_json::{json, Value};

/// Generate an in-toto link record for a dispatch step, threading the
/// trigger chain through as materials.
///
/// Returns a JSON string conforming to the in-toto link schema.
pub fn generate_link_record(
    step_name: &str,
    trigger_chain: &[String],
    executor_id: &str,
) -> String {
    let materials: Vec<Value> = trigger_chain
        .iter()
        .map(|id| {
            json!({
                "uri": format!("urace://goal/{}", id),
                "digest": { "sha256": id }
            })
        })
        .collect();

    let root = trigger_chain.first().cloned().unwrap_or_default();

    json!({
        "_type": "https://in-toto.io/Link/v0.9",
        "name": step_name,
        "command": [],
        "materials": materials,
        "products": {},
        "byproducts": {},
        "environment": {
            "executor": executor_id,
            "urace.trigger_chain_root": root,
            "urace.trigger_chain_depth": trigger_chain.len()
        }
    })
    .to_string()
}

/// Add `urace.trigger_chain_root` claim to a Sigstore attestation JSON object.
/// Returns the enriched JSON string.
pub fn enrich_sigstore_attestation(attestation_json: &str, trigger_chain: &[String]) -> String {
    let mut val: Value = serde_json::from_str(attestation_json).unwrap_or_else(|_| json!({}));
    let root = trigger_chain.first().cloned().unwrap_or_default();
    if let Some(pred) = val.get_mut("predicate") {
        pred["urace.trigger_chain_root"] = json!(root);
        pred["urace.trigger_chain_depth"] = json!(trigger_chain.len());
    }
    val.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_record_includes_trigger_chain() {
        let chain = vec![
            "goal-1".to_string(),
            "goal-2".to_string(),
            "goal-3".to_string(),
        ];
        let record = generate_link_record("impl-step", &chain, "executor-openh");
        let val: Value = serde_json::from_str(&record).unwrap();

        assert_eq!(val["name"], "impl-step");
        let env = &val["environment"];
        assert_eq!(env["urace.trigger_chain_root"], "goal-1");
        assert_eq!(env["urace.trigger_chain_depth"], 3);

        let materials = val["materials"].as_array().unwrap();
        assert_eq!(materials.len(), 3);
        assert!(materials[0]["uri"].as_str().unwrap().contains("goal-1"));
    }

    #[test]
    fn link_record_empty_chain_has_empty_root() {
        let record = generate_link_record("step", &[], "exec-1");
        let val: Value = serde_json::from_str(&record).unwrap();
        assert_eq!(val["environment"]["urace.trigger_chain_root"], "");
        assert_eq!(val["environment"]["urace.trigger_chain_depth"], 0);
    }

    #[test]
    fn enrich_sigstore_adds_root_claim() {
        let attestation = r#"{"predicate":{"buildType":"urace/v1"}}"#;
        let chain = vec!["root-goal".to_string()];
        let enriched = enrich_sigstore_attestation(attestation, &chain);
        let val: Value = serde_json::from_str(&enriched).unwrap();
        assert_eq!(val["predicate"]["urace.trigger_chain_root"], "root-goal");
    }
}
