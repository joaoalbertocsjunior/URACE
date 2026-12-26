# urace-artifacts

## Role
Content-addressed artifact storage: chunk store, OCI layout + packaging, encrypted artifact store, DSSE/in-toto provenance, derived-artifact tracking.

## Entry points
- src/lib.rs — module surface
- src/artifact_store.rs, src/content_store.rs, src/chunk_store.rs — core storage
- src/encrypted_artifact.rs, src/encrypted_store.rs — encrypted path
- src/oci_layout.rs, src/oci_package.rs — OCI packaging
- src/dsse_provenance.rs, src/intoto_attestation.rs, src/intoto_verify.rs, src/provenance.rs, src/provenance_tier.rs — provenance
- src/mime.rs, src/remote_assets.rs, src/subset.rs, src/derived_artifacts.rs

## Local commands
cd core && cargo build -p urace-artifacts -j1
cd core && cargo test --lib -p urace-artifacts -j1

## Owned invariants
None owned at root-CLAUDE.md invariant level.

## Pitfalls
- Content-addressed: chunk hashes must be stable across platforms; do not use non-deterministic serializers.
- `intoto_verify.rs` verifies attestations; a verified artifact is not the same as an accepted claim — do not conflate with `urace-qualification` evidence grading.
- Encrypted and plaintext stores share an index but separate payload paths; do not mix them in a single write.
