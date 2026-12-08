# URACE Quickstart

Three paths to a working run, in order of setup complexity.

---

## 1. Zero-config demo (no API key needed)

Builds URACE, runs two cycles against `examples/demo-repo`, and shows cache-hit savings on the second run.

```sh
git clone <repo>
cd URACE
cd core && cargo build && cd ..
bash scripts/demo.sh
```

Expected output:

```
=== Results ===
  UCR mints recorded:    0          (stub mode — no AI key)
  Features in cache:     1
  Cache hits (free):     0 / 4 calls

  [info] Stub mode: UCR minting requires ANTHROPIC_API_KEY.
```

The loop ran, tasks were dispatched and completed via `NativeBootstrapExecutor`, and features were indexed. Set `ANTHROPIC_API_KEY` to enable the Claude planner and UCR minting.

---

## 2. Single-node with real executor

Runs three cycles against `examples/demo-repo` using a live OpenHands instance and the Claude planner.

**Prerequisites:**
- `ANTHROPIC_API_KEY` set
- OpenHands running: `docker run -p 3000:3000 ghcr.io/all-hands-ai/openhands:latest`
- URACE release binary: `cd core && cargo build --release && cd ..`

```sh
export ANTHROPIC_API_KEY=sk-ant-...
export URACE_OPENHANDS_URL=http://localhost:3000   # default

bash scripts/real_executor_test.sh examples/demo-repo
```

Expected output:

```
[ok] OpenHands reachable at http://localhost:3000
[ok] ANTHROPIC_API_KEY set
[ok] Target repo: examples/demo-repo
...
=== Real executor test results ===
  UCR mints recorded:    1
  Features in cache:     1

  [ok] UCR minted — improvement loop completed successfully
  [ok] Feature indexed — asset registry populated for future cache hits
```

---

## 3. What to look for

| Output | Meaning |
|---|---|
| `UCR mints recorded: N` | N improvements were accepted; UCR was earned |
| `Features in cache: N` | N results were published to the local asset registry |
| `Cache hits: N (N%)` | N tasks were served from cache at zero executor cost |
| `Goals requeued: N` | N goals were retried (quality score below threshold on first attempt) |

Run `urace --root <state-dir> status --full` at any time to see the full operator dashboard.

---

## Next steps

- Multi-node setup: see `docs/P2P.md`
- Lightning settlement: see `docs/SETTLEMENT_LIVE_TEST.md`
- Real executor proof: see `docs/REAL_EXECUTOR.md`
- Configuration reference: `urace config show`
