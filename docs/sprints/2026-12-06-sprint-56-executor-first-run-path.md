# Sprint 56 — Executor first-run path + doctor integration

**Date:** 2026-12-06  
**Branch:** main

## Goal

An operator can configure a real AI executor in one command and immediately verify it
is active. `urace doctor` distinguishes mock from real execution. An integration test
validates the full path against a stub OpenHands HTTP server.

## Root cause

OpenHands integration exists (`OpenHandsAdapter`, config field `executor.openhands_base_url`)
but there is no CLI helper, no doctor check, and no integration test against a real
(or stubbed) HTTP server. The default is the silent `NativeBootstrapExecutor` mock.
Operators have no way to know they are running a mock without reading source code.

## Phases

### Phase A — urace executor configure command

New subcommand `urace executor configure --openhands-url <url>`:

- Writes `executor.openhands_base_url = url` to operator config file.
- Sends a `GET /health` to `<url>` and prints `OK` or `UNREACHABLE`.
- Prints "Restart `urace run` to apply."

### Phase B — urace doctor executor check

Extend `urace doctor` output with an executor section:

```
Executor:
  Mode:     mock (NativeBootstrapExecutor)   ← if no URL configured
  Mode:     OpenHands @ http://localhost:8080 [reachable]  ← if configured + reachable
  Warning:  mock executor cannot perform real code changes
```

### Phase C — OpenHands stub integration test

Add `urace-executor/tests/openhands_stub.rs`:

1. Spin a minimal `axum` HTTP server that implements `/api/v1/agents` (creates session)
   and `/api/v1/agents/{id}/events` (returns a fake `AgentStateChangedObservation`).
2. Configure `OpenHandsAdapter` with stub URL.
3. Submit a task; assert result is `AcceptedResult` (not mock echo).
4. Assert stub received the correct request payload.

## Falsifiable success criterion

```sh
urace executor configure --openhands-url http://localhost:8080
# writes config; prints UNREACHABLE (server not running yet)

urace doctor
# shows "Mode: OpenHands @ http://localhost:8080 [unreachable]"

cargo test -p urace-executor -- openhands_stub
# stub server accepts request; adapter returns AcceptedResult
```

## Status

- [ ] Phase A: urace executor configure command
- [ ] Phase B: urace doctor executor check
- [ ] Phase C: OpenHands stub integration test
- [ ] `cargo test` clean
