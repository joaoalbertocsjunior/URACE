# Retirement notice

`joaoalbertocsjunior/URACE` is being retired as the public implementation of record. The Lab tree becomes the sole implementation locus.

## Three parts

1. **Integration boundary moves to RPC.** The Lab tree stops pulling `urace-*` crates and the `joaoalbertocsjunior/sources` git crate transitively. Integration happens over a versioned gRPC/`.proto` schema owned by the specification. Surface inventory precedes the schema freeze. Capability parity required: prost serialization, bidirectional streams for the executor and authority paths, explicit `Result<T, E>` encoding, a server-side `tonic` interceptor enforcing the `AuthorizationPipeline` / PEP invariant.

2. **`joaoalbertocsjunior/sources` is deprecated.** Removed from this workspace's `Cargo.toml` (commit landing with this notice). After the Lab's RPC path is wired, the `sources` repository is archived read-only. Post-reframe, zero `joaoalbertocsjunior/*` crate dependencies remain in any active repository associated with the Lab.

3. **This repository is retired as a Lab artifact.** Once the Lab's RPC path is live, `joaoalbertocsjunior/URACE` is archived (read-only) on GitHub. Commit history is preserved for provenance; nothing is deleted. There is no "external reference node" to coordinate with and no dual identity.

## Status in this repository

- [x] `sources = { git = "https://github.com/joaoalbertocsjunior/sources", version = "0.1" }` removed from `core/Cargo.toml`.
- [ ] Lab-side `.proto` schema frozen (owned by the specification repo).
- [ ] Archive `joaoalbertocsjunior/sources` on GitHub (manual, post-switch).
- [ ] Archive `joaoalbertocsjunior/URACE` on GitHub (manual, post-switch).

The two GitHub archival steps are performed manually by the repository owner once the Lab-side RPC path is operational. They are not automated from this tree.
