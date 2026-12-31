# 07 — Wire Schemas — DRAFT

Normative source: `docs/spec/wire/` (this directory). Rust bindings generated under `core/crates/urace-executor/src/wire/` (Phase 4).

## 7.1 Scope

This clause set defines the on-wire schemas used for cross-language and cross-process boundaries. In-process Rust types are not normative here — only the wire format.

## 7.2 Executor ABI

The executor ABI **SHALL** be gRPC via tonic (Phase 4). The normative schema is `docs/spec/wire/executor.proto` (empty placeholder in Phase 1; populated in Phase 4).

### 7.2.1 TaskSpec

`TaskSpec` **MUST** carry:

- `plan_id: string`
- `intent_anchor_id: string`
- `capability_profile: CapabilityProfile`
- `audit_mode: AuditMode` — enum `{ Standard = 0, Pessimistic = 1, Adversarial = 2 }`
- `authority_token: AuthorityToken` — see clause 2.6
- `prompt_payload: bytes` — opaque; content-type governed by profile

### 7.2.2 Rule B — key isolation

`TaskSpec` **MUST NOT** contain any field whose name matches `/key|nonce|credential|secret/i`. A build-time proto-compliance test (`conformance/wire_schema_tests`) **MUST** assert this. Decryption happens borrower-side at `AuthorizedKeyBroker`; only plaintext passes to adapters.

### 7.2.3 ExecutorResult

`ExecutorResult` **MUST** carry a tagged output enum `{ Text, Json, Empty }`. Raw bytes variants are forbidden. Binary output **MUST** require an explicit policy permit through the PDP.

### 7.2.4 Audit mode support

Each executor **MUST** advertise its supported `audit_mode` set on admission. Admission tests **MUST** exercise every claimed mode. Mismatched behavior **MUST** be slashable via `urace-economics::duties`.

Adversarial mode **MUST** run only in the `baseline_isolation` sandbox with network disabled. Audit budget per `plan_id` **MUST** be enforced; exceeded budget **MUST** fall back to Standard with a flag emitted.

## 7.3 P2P wire

DHT, gossip, relay path, bridge gossip schemas are normative-under-`wire/`; drafted in later phases.

## 7.4 Version discipline

Every serialized schema **MUST** carry a `version: u32`. Forward-compat **MUST** ignore unknown fields. Field removal **MUST** require a major version bump.
