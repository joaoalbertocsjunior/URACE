# URACE — Crate Dependency DAG

44 crates · arrows point from dependency → dependent (`A --> B` means `B` depends on `A`).

Shows **regular `[dependencies]`** only; `[dev-dependencies]` are elided so the DAG stays acyclic. Known dev-only edges (used only by `cargo test`): `urace-ledger → urace-authority`, `urace-ledger → urace-p2p`, `urace-benchmarking → urace-authority`, `urace-benchmarking → urace-p2p`, `urace → urace-audit`, `urace → urace-audit-types`, `urace → urace-artifacts`, `urace → urace-adapters`, `urace → urace-chaos`, `urace → urace-governance`, `urace → urace-economics`, `urace → urace-qualification`, `urace → urace-executor`, `urace → urace-p2p`, `urace → urace-types`, `urace → urace-cost`, `urace → urace-web`.

## Overview — key bottlenecks

The six crates everything flows through:

```mermaid
graph TD
    types["urace-types\n(24 dependents)"]
    auth["urace-authority\n(16 dependents)"]
    ldgr["urace-ledger\n(16 dependents)"]
    econ["urace-economics\n(15 dependents)"]
    cfg["urace-config\n(12 dependents)"]
    p2p["urace-p2p\n(8 dependents)"]
    rt["urace-runtime"]
    bin(["urace ⬡ binary"])

    types --> auth
    cfg   --> auth
    econ  --> auth
    econ  --> ldgr
    cfg   --> ldgr
    auth  --> p2p
    econ  --> p2p
    p2p   --> rt
    ldgr  --> rt
    auth  --> rt
    econ  --> rt
    cfg   --> rt
    types --> rt
    rt    --> bin

    style ldgr  fill:#b45309,color:#fff
    style types fill:#1d4ed8,color:#fff
    style auth  fill:#1d4ed8,color:#fff
    style econ  fill:#065f46,color:#fff
    style cfg   fill:#0369a1,color:#fff
    style p2p   fill:#6d28d9,color:#fff
    style bin   fill:#111,color:#fff
```

> To understand where to add a new dependency, check the layer it sits in — a crate can only depend on crates in lower layers. See the full DAG below.

---

## Full DAG

```mermaid
graph TD
    subgraph F["Foundation (no workspace deps)"]
        adp["urace-adapters"]
        chaos["urace-chaos"]
        conf["urace-conformance"]
        crypt["urace-crypto"]
        fuzz["urace-fuzz-gate"]
        lints["urace-lints"]
        proptest["urace-proptest-gate"]
        semdiff["urace-semdiff-gate"]
        specdsl["urace-spec-dsl"]
    end

    subgraph L1["Layer 1 — Types & thin wrappers (depend only on urace-crypto)"]
        types["urace-types"]
    end

    subgraph L1b["Layer 1b — Thin types-consumers"]
        audt["urace-audit-types"]
        cap["urace-capabilities"]
        cfg["urace-config"]
        net["urace-net"]
        sch["urace-schema"]
        tui["urace-tui"]
    end

    subgraph L1c["Layer 1c — Economics primitive"]
        econ["urace-economics"]
    end

    subgraph L2["Layer 2"]
        auth["urace-authority"]
    end

    subgraph L3["Layer 3 — Ledger + narrow authority consumers"]
        ldgr["urace-ledger"]
        credb["urace-credential-broker"]
        ctx["urace-context"]
    end

    subgraph L4["Layer 4"]
        art["urace-artifacts"]
        cost["urace-cost"]
        exec["urace-executor"]
        goals["urace-goals"]
        id["urace-identity"]
        intake["urace-intake"]
        sett["urace-settlement"]
    end

    subgraph L5["Layer 5"]
        aud["urace-audit"]
        p2p["urace-p2p"]
    end

    subgraph L6["Layer 6"]
        p2pa["urace-p2p-analysis"]
        work["urace-work"]
    end

    subgraph L7["Layer 7"]
        exch["urace-exchange"]
        qual["urace-qualification"]
    end

    subgraph L8["Layer 8"]
        bench["urace-benchmarking"]
        pw["urace-project-work"]
        state["urace-state"]
    end

    subgraph L9["Layer 9"]
        gov["urace-governance"]
        mcp["urace-mcp"]
        upg["urace-upgrade"]
    end

    subgraph L10["Layer 10"]
        prod["urace-product"]
        web["urace-web"]
    end

    subgraph L11["Layer 11 — Runtime library"]
        rt["urace-runtime"]
    end

    bin(["urace ⬡ binary"])

    %% Foundation → L1
    crypt --> types

    %% L1 → L1b (every thin wrapper consumes urace-types)
    types --> audt
    types --> cap
    types --> cfg
    types --> net
    types --> sch
    types --> tui

    %% L1/L1b → L1c
    cfg   --> econ
    types --> econ

    %% L1b/L1c → L2
    crypt --> auth
    types --> auth
    sch   --> auth
    cfg   --> auth
    econ  --> auth

    %% L2/L1c/L1b → L3  (urace-authority + urace-p2p are DEV deps of urace-ledger only, so elided)
    crypt --> ldgr
    econ  --> ldgr
    types --> ldgr
    cfg   --> ldgr

    auth  --> credb

    auth  --> ctx
    cfg   --> ctx
    econ  --> ctx

    %% → L4
    auth  --> art
    crypt --> art
    ldgr  --> art
    types --> art

    ldgr  --> cost
    cfg   --> cost
    types --> cost

    auth  --> exec
    ldgr  --> exec
    types --> exec
    cfg   --> exec
    sett  --> exec

    auth  --> goals
    econ  --> goals
    ldgr  --> goals
    types --> goals
    cfg   --> goals

    crypt --> id
    ldgr  --> id

    auth  --> intake
    types --> intake
    credb --> intake

    cfg   --> sett
    econ  --> sett
    ldgr  --> sett
    types --> sett
    crypt --> sett

    %% → L5
    audt  --> aud
    ldgr  --> aud
    sett  --> aud

    auth  --> p2p
    cost  --> p2p
    crypt --> p2p
    econ  --> p2p
    net   --> p2p
    types --> p2p

    %% → L6
    p2p   --> p2pa

    auth  --> work
    cost  --> work
    ldgr  --> work
    p2p   --> work
    types --> work

    %% → L7
    auth  --> exch
    econ  --> exch
    p2p   --> exch
    types --> exch
    work  --> exch
    sett  --> exch

    auth  --> qual
    cost  --> qual
    econ  --> qual
    ldgr  --> qual
    p2p   --> qual
    work  --> qual

    %% → L8  (urace-authority + urace-p2p are DEV deps of urace-benchmarking only, so elided)
    cost  --> bench
    econ  --> bench
    ldgr  --> bench
    qual  --> bench

    econ  --> pw
    qual  --> pw

    auth  --> state
    ldgr  --> state
    p2p   --> state
    qual  --> state
    types --> state

    %% → L9
    econ  --> gov
    p2p   --> gov
    qual  --> gov
    state --> gov
    cfg   --> gov
    sch   --> gov
    audt  --> gov
    types --> gov

    aud   --> mcp
    auth  --> mcp
    exec  --> mcp
    goals --> mcp
    ldgr  --> mcp
    types --> mcp
    work  --> mcp

    auth  --> upg
    econ  --> upg
    gov   --> upg
    ldgr  --> upg

    %% → L10
    art   --> prod
    auth  --> prod
    bench --> prod
    exec  --> prod
    goals --> prod
    ldgr  --> prod
    sett  --> prod
    types --> prod

    cfg   --> web
    econ  --> web
    goals --> web
    mcp   --> web

    %% → L11
    aud   --> rt
    auth  --> rt
    bench --> rt
    crypt --> rt
    cost  --> rt
    econ  --> rt
    exch  --> rt
    exec  --> rt
    goals --> rt
    gov   --> rt
    id    --> rt
    ldgr  --> rt
    net   --> rt
    p2p   --> rt
    qual  --> rt
    sett  --> rt
    state --> rt
    types --> rt
    upg   --> rt
    work  --> rt
    cfg   --> rt

    %% → binary
    aud   --> bin
    auth  --> bin
    bench --> bin
    cost  --> bin
    crypt --> bin
    econ  --> bin
    exch  --> bin
    exec  --> bin
    goals --> bin
    gov   --> bin
    id    --> bin
    ldgr  --> bin
    mcp   --> bin
    net   --> bin
    p2p   --> bin
    prod  --> bin
    qual  --> bin
    rt    --> bin
    sett  --> bin
    state --> bin
    tui   --> bin
    types --> bin
    upg   --> bin
    web   --> bin
    work  --> bin
    cfg   --> bin
    conf  --> bin

    %% Highlight high fan-in bottlenecks
    style types fill:#1d4ed8,color:#fff
    style auth  fill:#1d4ed8,color:#fff
    style ldgr  fill:#b45309,color:#fff
    style econ  fill:#065f46,color:#fff
    style cfg   fill:#0369a1,color:#fff
    style p2p   fill:#6d28d9,color:#fff
    style bin   fill:#111,color:#fff
```

> **Colour key (fan-in reflects 44-crate workspace as of Phase 10a; counts exclude `[dev-dependencies]`)**
> - Blue — `urace-types` (24 dependents, highest) / `urace-authority` (16)
> - Brown — `urace-ledger` (16 dependents)
> - Green — `urace-economics` (15 dependents)
> - Sky — `urace-config` (12 dependents)
> - Purple — `urace-p2p` (8 dependents)
> - Black — binary entry point
>
> **Layer notes**
> - Foundation now holds 9 no-workspace-dep crates: `urace-adapters`, `urace-chaos`, `urace-conformance`, `urace-crypto`, `urace-fuzz-gate`, `urace-lints`, `urace-proptest-gate`, `urace-semdiff-gate`, `urace-spec-dsl`. Only `urace-crypto` and `urace-conformance` are surfaced in the runtime; the *-gate crates are build-time lint harnesses, and `urace-spec-dsl`/`urace-lints` are tooling.
> - `urace-ledger` references `urace-authority` + `urace-p2p` only through `[dev-dependencies]` for cross-layer integration tests; those edges are elided here to keep the DAG acyclic for production builds. Same pattern for `urace-benchmarking` → `{auth, p2p}`.
> - Phase 10a / LAYOUT.md: `/impl` is the normative alias for `core/`. Every path above (`core/crates/<name>`) is also reachable as `impl/crates/<name>`.
