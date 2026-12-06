# Sprint 95 — Best-default config wizard: `urace init` interactive setup

**Date:** 2026-12-06
**Status:** Planned

## Goal

`urace init` guides a new operator through a 5-question interactive setup: API key → executor URL → settlement rail → safe mode toggle → confirm. The resulting config is written to `~/.urace/config.yaml` and immediately validated. The wizard runs in under 2 minutes.

## Background

`urace init` exists as a `Commands::Init(InitArgs)` variant in `cli.rs`. Its handler `handle_init` in `main.rs` likely initialises the state directory. No interactive prompting exists.

`RuntimeConfig::optimized()` and `RuntimeConfig::safe_mode()` are the named presets (after Sprint 92). The wizard should produce one of these or a custom variant.

The `readline`-style prompting can use the `dialoguer` crate (not currently a dependency).

## Gap

1. `handle_init` does not prompt the operator interactively.
2. No question flow for API keys, executor URL, settlement rail.
3. Config is written but not validated before writing.
4. No confirmation step showing the final config before it is applied.

## Changes required

### `core/crates/urace/Cargo.toml`

Add dependency:
```toml
dialoguer = { version = "0.11", optional = true }
```
Add feature `interactive-init = ["dialoguer"]`.

### `core/crates/urace/src/main.rs` — `handle_init`

Implement the 5-question wizard when `--non-interactive` is not set:

```
1. "ANTHROPIC_API_KEY detected: sk-ant-... Use it? [Y/n]"
2. "OpenHands executor URL (leave blank to skip):"
3. "Settlement rail [none/managed_lightning/evm]: (default: managed_lightning)"
4. "Safe mode (Balanced autonomy, $1/day budget)? [y/N]"
5. Preview config → "Write to ~/.urace/config.yaml? [Y/n]"
```

For non-interactive (CI/scripts): `urace init --non-interactive --api-key sk-ant-... --safe` uses flags only.

After writing: run `config.validate()` and print any warnings.

### `core/crates/urace/src/cli.rs`

Extend `InitArgs`:
```rust
pub struct InitArgs {
    #[arg(long)]
    pub non_interactive: bool,
    #[arg(long)]
    pub api_key: Option<String>,
    #[arg(long)]
    pub safe: bool,
    #[arg(long)]
    pub executor_url: Option<String>,
}
```

### `core/crates/urace/tests/init_non_interactive.rs` (new)

```
1. Run handle_init with non_interactive=true, api_key="sk-test", safe=true.
2. Assert config.yaml written to tempdir.
3. Assert loaded config has max_total_usd=1.0 and auto_deploy=false.
```

## Acceptance criteria

```sh
# Non-interactive:
urace init --non-interactive --safe
# → writes config.yaml; prints "Config written OK"

# Interactive (manual test):
urace init
# → prompts 5 questions; writes config

cargo test -p urace -- init_non_interactive
cargo test  # workspace green
```

## Dependencies

Sprint 92 (safe mode preset), Sprint 67 (config validation)
