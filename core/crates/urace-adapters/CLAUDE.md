# urace-adapters

## Role
Tier-2/Tier-3 external adapter interfaces and no-op stubs: policy engines (Cedar, OPA), provenance (in-toto, Sigstore), identity (SPIFFE), workflow (Temporal, LangGraph), inference/LLM routers, settlement, OTel.

## Entry points
- src/lib.rs — module surface and feature-gated re-exports
- src/cedar_policy.rs, src/opa_policy.rs, src/policy.rs, src/policy_switcher.rs — policy engine adapters
- src/intoto.rs, src/provenance.rs, src/provenance_attestation.rs, src/sigstore_verifier.rs — provenance
- src/llm_api.rs, src/llm_api_router.rs, src/inference.rs, src/mesh_llm.rs — model/inference
- src/spiffe.rs, src/openbao.rs, src/immudb.rs, src/olas.rs — identity/secrets/oracle
- src/temporal.rs, src/temporal_workflow.rs, src/langgraph.rs — workflow

## Local commands
cd core && cargo build -p urace-adapters -j1
cd core && cargo test --lib -p urace-adapters -j1

## Owned invariants
None owned.

## Pitfalls
- Adapters here are stubs by default; real implementations are feature-gated in Cargo.toml. Check features before writing code that assumes a live service.
- Policy decisions must still pass through `urace-authority::AuthorizationPipeline`; adapters never grant authority on their own.
- Many stubs return no-op success; tests must assert both the call path and the decision, not just the return value.
