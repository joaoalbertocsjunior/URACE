# Glossary — Every Term Explained Simply

← [Getting Started](04_getting-started.md) · [Live Network →](06_live-network.md)

---

**Acceptance Gate**
The checkpoint that decides whether AI-produced work is good enough to become part of the product. Work that doesn't pass the acceptance gate changes nothing and earns no credit. The gate is not bypassable — not even by the system itself.

**Auto-Approval (AutoApprovalPolicy)**
An optional operator policy (`urace-config::AutoApprovalPolicy`) that accepts P2P-sourced features without manual review when all configured thresholds pass simultaneously: minimum evidence grade, minimum peer attestations, minimum score delta, and an epoch budget cap. A single threshold miss forces manual review. Disabled per-node by setting `enabled: false`.

**Acceptance Quality Score (APS)**
A numeric measure of how much a contribution improved the product. Higher improvement = higher score = more credit. The score prevents "accept everything" gaming — trivial changes earn trivial credit.

**Artifact**
A concrete, distributable piece of work: compiled code, a dataset, a trained model, documentation. Artifacts carry provenance (where they came from, who made them, what evidence supports them).

**Authority**
The governance rule at the center of URACE. Before any action — running code, writing files, crediting an account — the system checks whether the acting party has explicit permission from a legitimate authority. If not, the action is denied. This is not a soft policy; it's enforced architecturally.

**Authority Attenuation**
The rule that permissions can only get narrower as they pass down a chain. If you give an agent permission to "read and write source files," that agent cannot give a sub-agent permission to "modify anything." The sub-agent can receive "read source files only," or less, but never more than what was given.

**Bootstrap Peer**
A seed node that helps new peers find the network. When a bootstrap peer introduces a new node, that introducing peer earns 1% of the new node's first borrow fee — a one-time reward.

**Burn-on-Redemption**
Every UCR→USDC redemption burns the redeemed UCR and decrements the token supply in the same atomic step. Outstanding UCR and outstanding USDC obligations never diverge — no phantom UCR exists after its backing has been paid out. Enforced by `BurnOnRedemptionLedger` in `urace-ledger`.

**Bootstrap subsidy**
The pool-funded payment that early contributors receive during the bootstrap period, before borrow volume is sufficient to sustain market earnings. The subsidy rate is pool-relative (larger genesis pool = more generous rewards), quality-proportional (higher improvement = larger subsidy), and multiplied by up to 3× for first movers (the multiplier decays as the pool is consumed). The bootstrap period ends on the first of: adoption threshold reached, pool naturally depleted, or 2000-epoch governance ceiling hit.

**Capability**
What a software component or feature *can do* — independent of how it does it. "Tokenize text" is a capability. The specific implementation might be in Rust, Python, or run on a GPU — those are implementations of the capability. Capabilities are persisted in a file-backed `LocalCapabilityStore` (in `urace-exchange`) so they survive node restarts.

**Cedar**
An authorization policy language and engine from Amazon, written in Rust, Apache-2.0 licensed. URACE uses Cedar for evaluating fine-grained authorization policies (what is this principal allowed to do, with what constraints?).

**Composition Engine**
The subsystem that understands how capabilities fit together. It can detect when Capability A and Capability C exist but no Capability B bridges them, and can dispatch an AI to build that bridge.

**Contribution Claim**
A statement by a contributor: "I did this work, and it improved the product." The claim is validated independently before any credit is issued.

**Delegation**
The process of passing authority from one party to another, with constraints. "I delegate to Agent A the authority to run tests in this workspace, but not to modify source files." Delegation always attenuates — the delegatee gets less than the delegator has.

**Double-Entry Accounting**
Every economic event creates both a debit (from one account) and a credit (to another). This means the ledger always balances and no value appears from nowhere. The same principle has been used in financial accounting since the 15th century.

**DSSE (Dead Simple Signing Envelope)**
A standard format for cryptographically signed records. When an artifact is accepted or a work result is recorded, it's wrapped in a DSSE envelope: the content + a signature that anyone can verify independently.

**capability_tags**
Routing keys declared by a publisher on a feature atom (e.g. `["text-generation", "code"]`). The network dispatcher uses these tags to match borrow requests to capable features without reading capability text or MIME types. MIME types remain on artifact payloads for format validation only — they are not used for routing.

**Economic Entitlement**
A right to receive payment — not payment itself. After accepted work, a contributor earns an entitlement. That entitlement is later settled (converted to real payment) via USDC on Base. For investors, redemption returns market value (shares × current pool price per share, floored at original principal) — pool growth is included in the payout.

**Executor**
An AI agent that does work: Claude Code, OpenHands, Codex, or any compatible agent. URACE governs executors — it assigns work, enforces boundaries, collects evidence, and decides if the result is acceptable. The executor does the work; URACE decides if it counts.

**Fragment**
The smallest semantically meaningful unit of a capability. If "process a document" is a capability, "extract text from PDF" might be a fragment — it makes sense on its own and can be combined with other fragments.

**Gossipsub**
The protocol URACE uses to broadcast announcements across the P2P network. When a peer publishes a new capability, that announcement propagates to all connected nodes via Gossipsub.

**in-toto**
An open standard for recording software supply chain provenance. When URACE accepts an artifact, it generates an in-toto statement: who built it, what tools were used, what the evidence was. This record can be independently verified.

**Intent**
Your stated direction for the product — not a task list, but a normative goal. "I want this tool to reliably extract structured data from unstructured text." Everything URACE does must align with Intent. No AI can change Intent without your explicit authority.

**Kademlia**
The peer discovery protocol URACE uses. When a new node joins the network, Kademlia helps it find nearby peers and capabilities. It's the same protocol used by BitTorrent and IPFS.

**Ledger**
The permanent, append-only, cryptographically signed record of everything that happened in URACE. Every accepted contribution, every economic event, every peer interaction is recorded here. Records are signed so tampering is detectable.

**libp2p**
The networking library URACE uses for P2P communication. libp2p handles encrypted connections (via Noise protocol), peer discovery (Kademlia), and message broadcasting (Gossipsub). It's the same networking stack used by IPFS and Ethereum.

**Merkle Tree**
A mathematical structure that lets you verify any single record in a large dataset without reading the whole dataset. URACE uses Merkle trees for the audit ledger — you can prove any ledger entry is authentic without downloading everything.

**Multi-Dimensional Quality Score (QualityDimensions)**
A decomposition of the APS into four axes: correctness (40%), security (30%), performance (15%), and maintainability (15%). The composite score is a weighted sum. Each axis is independently evaluated so a strong correctness score cannot compensate for a failing security score.

**Mint-Side Vesting**
UCR minted through acceptance-reward paths vests linearly over a configurable number of epochs (default 72). Unvested UCR can be used for borrows and governance votes but cannot be redeemed for USDC until it vests. Prevents a large reward mint from immediately draining the pool. Owned by `MintVestingLedger` in `urace-economics`.

**MessageEnvelope**
Every security-relevant message in URACE is wrapped in a standard envelope: who sent it, when, to whom, what the content is, and a cryptographic signature. Any recipient can verify the envelope without trusting the sender.

**Noise Protocol**
The cryptographic handshake protocol used for P2P connections. When two URACE nodes connect, they perform a Noise handshake that establishes mutual authentication and encrypted communication.

**OCI (Open Container Initiative)**
A standard format for packaging and distributing software artifacts. When URACE packages a capability, it uses OCI format — the same format used by Docker containers. This means URACE artifacts can be distributed using any OCI-compatible registry.

**PDP (Policy Decision Point)**
The component that decides whether an action is authorized. It evaluates the full chain: who is asking, with what authority, for what resource, under what constraints.

**PEP (Policy Enforcement Point)**
The component that actually blocks or allows an action based on the PDP's decision. URACE has PEPs at every important boundary: CLI, HTTP API, P2P messages, economic ledger operations, executor requests.

**Peer**
An independently operated URACE node. Each peer has its own identity, ledger, and product. Peers collaborate via P2P protocols — sharing capabilities, relaying work, earning rewards together.

**Provenance**
The traceable history of where something came from: who created it, what process produced it, what evidence supports its quality. URACE records provenance for every accepted artifact.

**Relay**
When a peer routes a borrow request to another peer who has the right capability. The relay peer earns **3% of the borrow fee** (single-hop) or **3%/N** in multi-hop routes where N is the number of hops. Adding more hops divides the pool — relay nodes cannot game their earnings by inflating hop counts. See also: *RelayPath*, *Relay node subsidy*.

**RelayPath**
The ordered sequence of peers that forward a single borrow request from requester to capable peer. Each hop is recorded with the peer's identity. The 3% relay fee splits evenly across all hops: a three-hop path pays 1% per node. Future versions will attach per-hop cryptographic receipts (proof of forwarding) to close audit gaps.

**Relay node subsidy**
During the bootstrap period, relay infrastructure operators receive a flat per-epoch payment from the genesis pool, independent of route volume. This compensates early infrastructure operators before borrow volume is sufficient to make relay fees meaningful on their own.

**Redemption Queue**
A single epoch-paced queue that services all redemption requests (investor share redemptions and UCR→USDC conversions). Claims are serviced in priority order — Genesis floor first, Standard floor second, contributor redemptions pro-rata third — with a per-epoch unit throughput cap. Prevents bank-run dynamics by spreading redemption pressure across multiple epochs. Owned by `RedemptionQueue` in `urace-economics`.

**Reputation**
A score reflecting a peer's historical behavior: contributions accepted vs. rejected, relay success rate, time in network. Reputation is one input to trust decisions but never the only factor — a reputable peer can still be unauthorized for a specific operation.

**Rate limit (anti-gaming)**
A maximum of 3 contribution claims per participant per epoch, enforced by the bootstrap subsidy ledger. Prevents flooding the network with low-effort submissions to extract subsidy payments. A minimum quality threshold (score delta ≥ 0.1) also applies — contributions below this threshold earn no subsidy regardless of count.

**Settlement**
The process of converting internal UCR entitlements into real payment. USDC on Base is the active settlement rail (1 UCR base unit = 1 microUSDC = $0.000001), suitable for all borrow fees.

**Sub-Pool**
A compartment of the reserve with isolated accounting. URACE splits the reserve into three sub-pools: **Operations** (protocol operating costs, never touched by yield flow), **Insurance** (covers floor-APY shortfalls after Yield is drained), and **Yield** (primary source of investor floor APY). Owned by `SubPoolRegistry` in `urace-economics`.

**SLSA (Supply Chain Levels for Software Artifacts)**
A security framework for software supply chain integrity. URACE aims for SLSA Level 1+: build provenance recorded for every artifact.

**Score Decay**
Exponential erosion of a capability's quality score over time (default 2% per epoch, floor 0.0). Each adoption event applies a boost (default +0.05) and partially offsets the decay. Prevents stale features from blocking newer, better ones. Governed by `ScoreDecayConfig` in `urace-economics`.

**Settlement Sink (SettlementSink)**
A trait in `urace-p2p` that decouples the P2P layer from the settlement implementation. The binary wires a real adapter; tests and the P2P crate itself use `NoopSettlementSink`. Methods: `on_relay_credited`, `on_bootstrap_credited`, `on_entitlement_earned`.

**Solo Mode**
Running URACE on a single machine without connecting to any P2P network. Full governance, acceptance gates, ledger, and executor integration — just without network collaboration. Initialized with `urace init --solo`; started with `urace run --solo`. A single self-attestation is sufficient; P2P quorum is bypassed.

**urace-runtime**
A library crate extracted from the `urace` binary that owns the runtime loop, circuit breaker, health server, and loop context. The binary crate depends on it and re-exports its public surface. Separating the loop into a library enables integration testing without spawning a full process.

**Temporal**
A durable workflow engine (MIT license, Rust SDK available). Recommended for URACE production deployments to provide crash-safe, long-running workflow persistence.

**Treasury Breaker**
A circuit breaker that monitors the reserve ratio each epoch. After `N` consecutive stress epochs (default 3), the breaker trips and an `EmergencyProposal::FreezeMinting` is automatically emitted under a reserved governance role. Minting resumes only after governance closes the breaker. Caps subsidy drain during reserve stress. Owned by `TreasuryBreaker` in `urace-economics`.

**UCAN (User Controlled Authorization Networks)**
A protocol for cryptographically verifiable, offline-verifiable delegation credentials. URACE uses a UCAN-inspired delegation format for authority grants — the credentials can be verified without calling home.

**UCR**
URACE's internal accounting unit. 1 UCR = 100,000,000 base units (similar to how 1 Bitcoin = 100,000,000 satoshis). UCR is not a cryptocurrency — it's an internal credit that represents a contribution entitlement.

**Wasmtime**
A runtime for executing WebAssembly (WASM) programs in an isolated sandbox. URACE uses Wasmtime to run untrusted code from AI executors safely — the WASM module can't access host credentials, arbitrary files, or unrestricted network.

---

← [Getting Started](04_getting-started.md) · [Live Network →](06_live-network.md)
