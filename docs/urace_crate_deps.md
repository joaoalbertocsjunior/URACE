# URACE — Crate Dependency DAG

34 crates · arrows point from dependent → dependency

## Overview — key bottlenecks

The five crates everything flows through:

```mermaid
graph TD
    ldgr["urace-ledger\n(17 dependents)"]
    types["urace-types\n(16 dependents)"]
    auth["urace-authority\n(14 dependents)"]
    econ["urace-economics\n(12 dependents)"]
    p2p["urace-p2p\n(9 dependents)"]
    rt["urace-runtime"]
    bin(["urace ⬡ binary"])

    econ --> ldgr
    auth --> ldgr
    ldgr --> p2p
    auth --> p2p
    p2p --> rt
    ldgr --> rt
    auth --> rt
    econ --> rt
    rt --> bin

    style ldgr  fill:#b45309,color:#fff
    style types fill:#1d4ed8,color:#fff
    style auth  fill:#1d4ed8,color:#fff
    style econ  fill:#065f46,color:#fff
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
        audt["urace-audit-types"]
        cap["urace-capabilities"]
        cfg["urace-config"]
        crypt["urace-crypto"]
        econ["urace-economics"]
    end

    subgraph L1["Layer 1 — Types & thin wrappers"]
        types["urace-types"]
        net["urace-net"]
        sch["urace-schema"]
        tui["urace-tui"]
    end

    subgraph L2["Layer 2"]
        auth["urace-authority"]
    end

    subgraph L3["Layer 3"]
        ldgr["urace-ledger"]
    end

    subgraph L4["Layer 4"]
        art["urace-artifacts"]
        cost["urace-cost"]
        exec["urace-executor"]
        goals["urace-goals"]
        id["urace-identity"]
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

    %% L1 → L2
    crypt --> auth
    types --> auth

    %% L2/Foundation → L3
    auth  --> ldgr
    crypt --> ldgr
    econ  --> ldgr
    types --> ldgr

    %% → L4
    auth  --> art
    crypt --> art
    ldgr  --> art
    types --> art

    ldgr  --> cost

    auth  --> exec
    ldgr  --> exec
    types --> exec

    auth  --> goals
    econ  --> goals
    ldgr  --> goals
    types --> goals

    crypt --> id
    ldgr  --> id

    cfg   --> sett
    econ  --> sett
    ldgr  --> sett
    types --> sett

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

    auth  --> qual
    cost  --> qual
    econ  --> qual
    ldgr  --> qual
    p2p   --> qual
    work  --> qual

    %% → L8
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

    %% Highlight high fan-in bottlenecks
    style ldgr  fill:#b45309,color:#fff
    style types fill:#1d4ed8,color:#fff
    style auth  fill:#1d4ed8,color:#fff
    style econ  fill:#065f46,color:#fff
    style p2p   fill:#6d28d9,color:#fff
    style bin   fill:#111,color:#fff
```

> **Colour key**
> - Brown — `urace-ledger` (highest fan-in: 17 dependents)
> - Blue — `urace-types` / `urace-authority` (16 / 14 dependents)
> - Green — `urace-economics` (12 dependents)
> - Purple — `urace-p2p` (9 dependents)
> - Black — binary entry point
