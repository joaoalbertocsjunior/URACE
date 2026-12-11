# URACE CLI Reference

Quick reference for all `urace` subcommands. For full flags run `urace <command> --help`.

---

## Runtime

| Command | Description | Example |
|---------|-------------|---------|
| `urace run` | Start the daemon loop | `urace run --safe` |
| `urace run --p2p` | Start with P2P networking | `urace run --p2p --no-wait` |
| `urace run --max-cycles N` | Run N cycles then exit | `urace run --max-cycles 1` |
| `urace run --template NAME` | Use an operator goal template | `urace run --template daily-review` |
| `urace stop` | Write shutdown sentinel | `urace stop` |
| `urace status` | Show loop status | `urace status --full` |
| `urace status --network` | Show P2P network state | `urace status --network` |
| `urace version` | Print version | `urace version` |
| `urace doctor` | Health check all subsystems | `urace doctor` |
| `urace update` | Check for runtime updates | `urace update` |

---

## Setup

| Command | Description | Example |
|---------|-------------|---------|
| `urace init` | Interactive setup wizard | `urace init` |
| `urace setup` | Apply config defaults | `urace setup` |
| `urace config validate` | Validate config file | `urace config validate` |
| `urace config set KEY VALUE` | Update a config field | `urace config set auto_goals.enabled true` |
| `urace configure attestation-threshold N` | Set attestation threshold | `urace configure attestation-threshold 3` |

---

## Goals and planning

| Command | Description | Example |
|---------|-------------|---------|
| `urace goals` | List active goals | `urace goals` |
| `urace goals add TITLE` | Add a goal | `urace goals add "Improve test coverage"` |
| `urace goals template-add` | Add operator goal template | `urace goals template-add --template-name daily --intent "review open PRs"` |
| `urace goals template-list` | List goal templates | `urace goals template-list` |
| `urace plan` | Show current plan | `urace plan` |
| `urace check` | Run quality checks | `urace check` |

---

## Work market

| Command | Description | Example |
|---------|-------------|---------|
| `urace work list` | List pending work tasks | `urace work list` |
| `urace work price CAP` | Show market clearing price | `urace work price code_generation` |

---

## P2P network

| Command | Description | Example |
|---------|-------------|---------|
| `urace network peers` | List connected peers | `urace network peers` |
| `urace network status` | Show DHT and routing state | `urace network status` |
| `urace features` | List feature index | `urace features` |
| `urace features --query TERM` | Search feature index | `urace features --query "code_gen"` |

---

## Settlement and balance

| Command | Description | Example |
|---------|-------------|---------|
| `urace balance` | Show UCR balance | `urace balance` |
| `urace settle lightning generate-invoice` | Generate Lightning invoice | `urace settle lightning generate-invoice --amount-sats 1000` |
| `urace settle lightning pay` | Pay a Lightning invoice | `urace settle lightning pay --bolt11 lnbc...` |

---

## Telemetry and audit

| Command | Description | Example |
|---------|-------------|---------|
| `urace telemetry --tail N` | Tail recent telemetry events | `urace telemetry --tail 20` |
| `urace audit` | Show audit ledger | `urace audit` |
| `urace vitals` | Show runtime vitals | `urace vitals` |
| `urace trace` | Show execution traces | `urace trace` |

---

## Governance

| Command | Description | Example |
|---------|-------------|---------|
| `urace evidence` | List governance evidence | `urace evidence` |
| `urace decision` | Show decisions | `urace decision` |
| `urace compliance` | Compliance report | `urace compliance` |
| `urace rules` | Show active rules | `urace rules` |
| `urace inbox` | Show governance inbox | `urace inbox` |
