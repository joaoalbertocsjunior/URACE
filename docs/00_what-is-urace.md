# What URACE Is

← [Back to README](../README.md) · [How It Works →](01_how-it-works.md)

---

## The problem it solves

You have a software product. You want it to get better over time — new features, fixes, improvements. Today, that requires people to notice problems, decide what to fix, write code, verify it works, and merge it. This is slow, expensive, and depends on human availability.

AI can write code now. But there's a problem: **AI without governance is dangerous.** An AI agent that can freely modify your product, accept its own work as correct, and credit itself with rewards is a liability, not an asset. It can break things, hallucinate improvements, or simply drift from what you actually want.

URACE solves this. It is a **governance and coordination layer** that lets AI agents continuously improve your software product — but always under your rules, with verified results, and with fair credit for real contributions.

---

## The simplest way to understand it

Imagine you hire a team of contractors to improve your product:

- You give them a brief: *"I want this product to do X."*
- They propose and do work.
- You (or an independent reviewer) decide whether the work is good enough to accept.
- Accepted contributors get paid. Rejected work earns nothing.
- The cycle repeats automatically, forever.

URACE is that system — except the contractors are AI agents (Claude, OpenHands, Codex, etc.), the brief is called **Intent**, the independent review is automated and evidence-based, and payment is tracked in an internal ledger with optional real-money settlement.

---

## What URACE actually contains

| Piece | What it does (plain language) |
|-------|-------------------------------|
| **Intent** | Your stated goal for the product — the north star that everything must align with |
| **Authority** | The rule that nothing happens without permission — no AI can override this |
| **Executors** | The AI agents (Claude Code, OpenHands, Codex) that actually do the work |
| **Acceptance gate** | The step that decides whether work is good enough — AI can't skip this |
| **Ledger** | The permanent, tamper-evident record of everything that happened and who contributed |
| **Economic layer** | Tracks who deserves credit; can pay out via Lightning or stablecoins |
| **P2P network** | Lets multiple independently operated nodes collaborate, share work, and earn together |
| **Semantic engine** | Understands what capabilities exist, what's missing, and how to combine them |
| **Solo mode** | Full governance, acceptance, and ledger on a single machine — no P2P network required |
| **Auto-approval** | Optional policy that accepts P2P-sourced features automatically when evidence and quality thresholds pass |

---

## What URACE is NOT

This matters, because URACE can be confused with many other things:

| It is NOT | Why not |
|-----------|---------|
| An AI agent | It *governs* agents. It doesn't do the work itself. |
| A coding tool | It manages the lifecycle of a product. Tools are just one input. |
| A blockchain | It has an internal ledger and can *settle* on chains, but it's not a chain. |
| A workflow engine | Workflows are infrastructure. URACE governs the meaning of outcomes. |
| A CI/CD pipeline | CI/CD runs your tests. URACE decides what should be built, verifies it, and attributes credit. |
| An agent orchestrator | Orchestrators schedule tasks. URACE enforces authority, acceptance, and economic accountability. |

---

## Why this matters

The world is moving toward AI-generated software. The missing piece isn't more capable AI — it's **accountability infrastructure**. Who authorized this change? Was it verified? Who gets credit? Can it be audited? Can you roll it back?

URACE is that infrastructure. It is to AI-driven product development what financial clearing houses are to trading — the system that makes trust possible between parties who don't fully trust each other.

---

## What makes URACE worth using

**You earn by outcompeting, not by self-certifying.**

A contribution earns revenue only if it clears independent verification, holds quality above continuous decay, and attracts borrowers away from alternatives. The contributor cannot authorize their own work, cannot accept it, and cannot credit themselves. Revenue flows from borrowers to contributors proportionally to adoption — not by declaration, but by sustained competitive performance on a quality-gated ledger.

This is what gives the marketplace integrity: quality signals cannot be gamed by the producer, so borrowers can trust what they pay for.

---

[How It Works →](01_how-it-works.md)
