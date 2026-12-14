# Security Policy

## Supported Versions

| Version | Supported |
|---------|-----------|
| 0.9.x   | ✅ Yes    |
| < 0.9   | ❌ No     |

## Reporting a Vulnerability

**Do not open a public GitHub issue for security vulnerabilities.**

Use GitHub's private vulnerability reporting:
1. Go to the Security tab of the repository → "Report a vulnerability".
2. Fill in the advisory form with as much detail as possible.
3. Maintainers will acknowledge within 48 hours.

Alternatively, email the maintainer directly (see [MAINTAINERS](MAINTAINERS)).

## Disclosure Policy

- Maintainers will confirm the issue and assess severity within 5 business days.
- A fix will be prepared in a private fork.
- A coordinated disclosure date will be agreed with the reporter (typically 90 days from report; shorter for critical issues).
- A CVE will be requested if applicable.
- The fix and advisory are published simultaneously.

## Threat Model — In Scope

| Threat | Where it manifests |
|--------|-------------------|
| Executor arbitrary code execution | `urace-executor`, adapter zoo in `urace-adapters` |
| Authority boundary escape | `urace-authority` — executor applying changes without an `AUTONOMOUSLY_AUTHORIZED` outcome |
| Ledger tampering | `urace-ledger` — append-only JSONL invariant bypass |
| Token economy manipulation | `urace-economics` — double-mint, credit forgery, score inflation |
| P2P identity forgery / sybil | `urace-p2p` — peer spoofing, `sybil_gate.rs` bypass |
| Wallet key exposure | `urace-identity` — private key leakage via logs, RPC, or executor output |
| Settlement rail manipulation | `urace-settlement` — fingerprint bypass, rail substitution |
| Fragment reassembly without valid borrow key | `urace-executor` / fragment layer — partial-possession attack |
| Semantic injection via LLM intent | `urace-authority` — prompt injection reaching governance decisions |

## Out of Scope

- Vulnerabilities in executor tools that URACE calls (report to the upstream tool)
- Social engineering attacks against operators
- Physical access attacks

## Security Architecture

| Property | Mechanism |
|----------|-----------|
| Authority gate | All execution paths resolve through `urace_authority::resolve()` before any action |
| Ledger integrity | Append-only HMAC-chained JSONL; no entry is modified or deleted after write |
| Wallet isolation | Private key stored at `~/.urace/wallet/`; never returned in RPC output or logs |
| P2P identity | Ed25519 keypair; peer certificates pinned before trust is granted |
| Quarantine model | Executor output is staged and never auto-applied to production state |
| Fragment access control | `reconstruct_atom_gated()` requires a valid `ReassemblyKey` from `acquire()` |
| Semantic injection detection | `urace-authority` injection detector gates all LLM-sourced intent before resolution |
| Settlement fingerprint | `SettlementConfigGuard` persists a hash of the active rail; mismatch on startup is fatal |
