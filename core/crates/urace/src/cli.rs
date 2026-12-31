//! `clap`-based CLI definition for the `urace` binary.
//!
//! Subcommands mirror the Python CLI in `runtime/urace/cli/__init__.py`.
//!
//! Subcommands:
//!   run        — start the daemon runtime loop
//!   status     — read state from ~/.urace/state.json
//!   config     — get/set/validate config keys
//!   version    — print version info
//!   source     — add / list / remove sources
//!   work       — list / bid / assign work items
//!   tui        — launch the interactive TUI dashboard
//!   evidence   — browse evidence records
//!   blocker    — manage blockers
//!   decision   — browse decision records
//!   milestone  — browse milestones
//!   compliance — browse compliance records
//!   rules      — browse governance rules
//!   inbox      — manage patch proposal inbox
//!   vitals     — show runtime vitals
//!   audit      — browse audit log
//!   goals      — manage goals / objectives
//!   data       — browse data records
//!   trace      — show lifecycle audit trace
//!   usage      — show executor usage patterns
//!   report     — generate runtime reports
//!   exchange   — feature market commands (status, list, show, rank, ask, …)

use clap::{Args, Parser, Subcommand};

pub use crate::cli_exchange::{AssetCommands, ExchangeArgs, ExchangeCommands, PeersCommands};
pub use crate::cli_governance::{
    BlockerArgs, ComplianceArgs, DecisionArgs, EvidenceArgs, GovernanceArgs, InboxArgs,
    MilestoneArgs, RulesArgs,
};
pub use crate::cli_metrics::{AuditArgs, DataArgs, GoalsArgs, KpiArgs, TraceArgs, VitalsArgs};
pub use crate::cli_product::{ContentArgs, PeerReviewArgs, ProductArgs, RollbackArgs};
pub use crate::cli_reporting::{ReportArgs, UsageArgs};
pub use crate::cli_runtime::{CrcArgs, FeaturesArgs, TrialArgs, UpdateArgs};
pub use crate::cli_work::{
    CheckArgs, ClassifyArgs, ContextArgs, DeriveArgs, GithubArgs, PlanArgs, ProposeArgs,
    QualityArgs, SkillsArgs,
};

// ── Top-level CLI ─────────────────────────────────────────────────────────────

#[derive(Parser)]
#[command(
    name = "urace",
    version = crate::version::VERSION,
    about = "URACE — governance-first P2P runtime for autonomous product improvement"
)]
pub struct Cli {
    /// Override config file path (default: ~/.urace/config.json)
    #[arg(long, global = true)]
    pub config: Option<String>,

    /// Override runtime root directory (default: ~/.urace)
    #[arg(long, global = true)]
    pub root: Option<String>,

    /// Output in JSON (machine-readable)
    #[arg(long, global = true, short = 'j')]
    pub json: bool,

    #[command(subcommand)]
    pub command: Commands,
}

// ── Subcommands ───────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum Commands {
    /// Start the autonomous daemon loop
    #[command(
        long_about = "Start the autonomous daemon loop.\n\n[authority-gated: requires runtime delegation for goal creation and spending]"
    )]
    Run(RunArgs),

    /// Show runtime status (reads ~/.urace/state.json)
    Status(StatusArgs),

    /// Get, set, or validate configuration keys
    Config(ConfigArgs),

    /// Print version information
    Version,

    /// Source adapter management (add / list / remove)
    Source {
        #[command(subcommand)]
        cmd: SourceCommands,
    },

    /// Work market management (list / bid / assign)
    Work {
        #[command(subcommand)]
        cmd: WorkCommands,
    },

    /// Launch the TUI dashboard (requires a running daemon)
    Tui(TuiArgs),

    /// Start the web dashboard (axum + HTMX)
    Web(WebArgs),

    // ── Governance ────────────────────────────────────────────────────────────
    /// Browse evidence records
    Evidence(EvidenceArgs),

    /// Manage blockers (list / resolve)
    Blocker(BlockerArgs),

    /// Browse decision records
    Decision(DecisionArgs),

    /// Browse milestones
    Milestone(MilestoneArgs),

    /// Browse compliance records
    Compliance(ComplianceArgs),

    /// Browse governance rules
    Rules(RulesArgs),

    /// Manage patch proposal inbox (list / apply / reject / count)
    Inbox(InboxArgs),

    /// Governance token and path management (issue-token / list-protected-paths)
    Governance(GovernanceArgs),

    // ── Metrics ───────────────────────────────────────────────────────────────
    /// Show runtime vitals (lifecycle, APS score, cycle count, counts)
    Vitals(VitalsArgs),

    /// Browse the audit log
    Audit(AuditArgs),

    /// Manage goals / objectives
    Goals(GoalsArgs),

    /// Browse data records
    Data(DataArgs),

    /// Show the lifecycle audit trace
    Trace(TraceArgs),

    /// KPI and ROI queries from provenance data (roi / savings-by-class / goal-completion-rate)
    Kpi(KpiArgs),

    // ── Reporting ─────────────────────────────────────────────────────────────
    /// Show executor usage patterns and summary
    Usage(UsageArgs),

    /// Generate or display runtime reports (vitals / cycle / audit)
    Report(ReportArgs),

    // ── Exchange / feature market ─────────────────────────────────────────────
    /// Feature market commands (status, list, show, rank, ask, fill, …)
    Exchange(ExchangeArgs),

    // ── Work / plan / quality ─────────────────────────────────────────────────
    /// GitHub integration (status / connect / push-goals / trigger-workflow)
    #[command(
        long_about = "GitHub integration.\n\npush-goals: [authority-gated: requires implementation delegation]"
    )]
    Github(GithubArgs),
    /// Work planning (show / create / status)
    Plan(PlanArgs),
    /// Run pre-flight checks
    Check(CheckArgs),
    /// Show or run quality gates
    Quality(QualityArgs),
    /// Show cognitive context summary
    Context(ContextArgs),
    /// Classify a work item or string
    Classify(ClassifyArgs),
    /// Derive system manifest from patterns
    Derive(DeriveArgs),
    /// Propose a change (requires authority)
    #[command(
        long_about = "Propose a change.\n\n[authority-gated: requires implementation delegation]"
    )]
    Propose(ProposeArgs),
    /// Export qualified capabilities as SKILL.md
    Skills(SkillsArgs),

    // ── Runtime / trial / upgrade ─────────────────────────────────────────────
    /// Run qualification trial or show trial status
    Trial(TrialArgs),
    /// Upgrade runtime (check / apply / rollback)
    Update(UpdateArgs),
    /// List or toggle runtime feature flags
    Features(FeaturesArgs),
    /// Compute content-addressable CRC of runtime state
    Crc(CrcArgs),

    // ── Product management ────────────────────────────────────────────────────
    /// Product registry management
    Product(ProductArgs),
    /// Content store management
    Content(ContentArgs),
    /// Rollback to a previous product snapshot
    Rollback(RollbackArgs),
    /// Submit or list peer review requests
    PeerReview(PeerReviewArgs),

    // ── Settlement ────────────────────────────────────────────────────────────
    /// Trigger or simulate a settlement cycle
    #[command(
        long_about = "Trigger or simulate a settlement cycle.\n\n[authority-gated: requires financial delegation]"
    )]
    Settle(SettleArgs),

    /// Show current UCR balance and estimated USD value
    Balance,

    /// Withdraw UCR from local ledger to on-chain ERC20 (§62z-gated: requires financial delegation)
    #[command(
        long_about = "Withdraw UCR from the local HMAC-chained ledger to an on-chain ERC20 balance.\n\n[authority-gated: requires financial_operations delegation]"
    )]
    Withdraw(WithdrawArgs),

    /// UCR token management (balance / history / withdraw / stake)
    Token {
        #[command(subcommand)]
        cmd: TokenCommands,
    },

    // ── Executor ──────────────────────────────────────────────────────────────
    /// Executor configuration and status
    Executor {
        #[command(subcommand)]
        cmd: ExecutorCommands,
    },

    // ── Market ────────────────────────────────────────────────────────────────
    /// Live capability marketplace (browse / price)
    Market {
        #[command(subcommand)]
        cmd: MarketCommands,
    },

    // ── Network ───────────────────────────────────────────────────────────────
    /// P2P network management (bootstrap / peers / status)
    Network {
        #[command(subcommand)]
        cmd: NetworkCommands,
    },

    // ── Onboarding ────────────────────────────────────────────────────────────
    /// Run pre-flight health checks and print actionable fixes
    Doctor,

    /// Check configuration and show what would happen (operator setup helper)
    Setup,

    /// Write a starter config to ~/.urace/config.yaml (or --config path)
    Init(InitArgs),

    /// Signal the running daemon to stop cleanly (writes state/shutdown sentinel)
    Stop,

    /// Print recent runtime events from state/telemetry.jsonl
    Telemetry(TelemetryArgs),

    /// Adjust operator configuration values (attestation-threshold, …)
    Configure {
        #[command(subcommand)]
        cmd: ConfigureCommands,
    },

    /// Inspect current product state (goals, KPIs, ROI) as a live snapshot
    Inspect(InspectArgs),

    /// Show OTel-style trace spans recorded in state/traces.jsonl
    Traces(TracesArgs),

    // ── Spec-driven synthesis ─────────────────────────────────────────────────
    /// Synthesise a feature from a natural-language spec file (A11)
    #[command(
        long_about = "Run a natural-language feature spec through the synthesis pipeline.\n\nPipeline: NL spec → TaskSpec(refine_enabled) → authority gate → RefineLoop → ClaimId.\n\n[authority-gated: requires implementation delegation]"
    )]
    Synthesise(SynthesiseArgs),

    // ── Solo loop (O4, W1, W2) ───────────────────────────────────────────────
    /// Synthesize + accept one claim (no unattended loop needed)
    Improve(ImproveArgs),

    /// Full provenance + optional deterministic replay for one claim
    Explain(ExplainArgs),

    /// Replay a captured tape offline
    Replay(ReplayArgs),

    /// Review pending HITL claims; prompt accept/reject
    ClaimReview(ClaimReviewArgs),

    /// Install optional-but-recommended helper tools (serena, ast-grep, caveman)
    Install(InstallArgs),

    /// Run URACE conformance vector sets (C6)
    Conformance {
        #[command(subcommand)]
        cmd: ConformanceCommands,
    },

    /// Inspect, explain, and tune the drift / bonded-drift gate (Drift #H)
    Drift {
        #[command(subcommand)]
        cmd: DriftCommands,
    },
}

// ── drift ─────────────────────────────────────────────────────────────────────

/// Subcommands under `urace drift`.
#[derive(Subcommand)]
pub enum DriftCommands {
    /// Show the current drift config + live breaker state
    Status(DriftStatusArgs),
    /// Explain why the last bonded verdict fired (clean / warn / block + bond outcome)
    Explain(DriftExplainArgs),
    /// Apply a named preset profile (Strict / Default / Lenient)
    SetProfile(DriftSetProfileArgs),
    /// Submit a single-field `ConfigTune` proposal (Soft / Hard / Constitutional)
    Tune(DriftTuneArgs),
}

#[derive(Debug, clap::Args)]
pub struct DriftStatusArgs {
    /// Optional path to a drift-breaker state file (default: state/drift_breaker.json)
    #[arg(long, value_name = "PATH")]
    pub state: Option<std::path::PathBuf>,
}

#[derive(Debug, clap::Args)]
pub struct DriftExplainArgs {
    /// Scope digest (hex) to explain. Latest verdict is used when omitted.
    #[arg(long, value_name = "HEX")]
    pub digest: Option<String>,
}

#[derive(Debug, clap::Args)]
pub struct DriftSetProfileArgs {
    /// Preset name: strict | default | lenient
    #[arg(long, value_name = "NAME")]
    pub profile: String,
    /// Dry-run; print the resulting config but do not apply.
    #[arg(long, default_value_t = false)]
    pub dry_run: bool,
}

#[derive(Debug, clap::Args)]
pub struct DriftTuneArgs {
    /// Config field path, e.g. `base.warn_bps` or `per_class.ExecLow.deny_bps`
    #[arg(long, value_name = "PATH")]
    pub field: String,
    /// New integer value for the field
    #[arg(long, value_name = "N")]
    pub value: u64,
    /// Authority tier: soft | hard | constitutional
    #[arg(long, value_name = "TIER")]
    pub tier: String,
}

// ── conformance ───────────────────────────────────────────────────────────────

/// Subcommands under `urace conformance`.
#[derive(Subcommand)]
pub enum ConformanceCommands {
    /// Run a conformance vector set (file or directory of files).
    Run(ConformanceRunArgs),
}

/// Arguments for `urace conformance run`.
#[derive(Debug, clap::Args)]
pub struct ConformanceRunArgs {
    /// Path to a vectors file or directory. If omitted, runs all bundled sets.
    #[arg(long, value_name = "PATH")]
    pub vectors: Option<std::path::PathBuf>,

    /// Write the JSON report to this path (prints a table to stdout either way).
    #[arg(long, value_name = "PATH")]
    pub out: Option<std::path::PathBuf>,

    /// Treat skipped vectors as failures (fails the run if any vector is Skip).
    #[arg(long, default_value_t = false)]
    pub strict: bool,
}

// ── withdraw ──────────────────────────────────────────────────────────────────

#[derive(Debug, clap::Args)]
pub struct WithdrawArgs {
    /// Amount in UCR atomic units (1 UCR = 10^8 units)
    #[arg(long)]
    pub amount: u64,

    /// Destination on-chain address (0x + 40 hex chars)
    #[arg(long)]
    pub to: String,

    /// Target EVM network: sepolia | mainnet (default: sepolia)
    #[arg(long, default_value = "sepolia")]
    pub network: String,
}

// ── token ─────────────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum TokenCommands {
    /// Show UCR balance (ledger + on-chain if EVM is configured)
    Balance,
    /// Show recent UCR transfer history from the ledger
    History {
        /// Number of recent entries to show (default: 20)
        #[arg(long, default_value = "20")]
        limit: usize,
    },
    /// Withdraw UCR to on-chain ERC20 (§62z-gated: requires financial_operations delegation)
    Withdraw(WithdrawArgs),
    /// Stake UCR as sybil-resistance collateral for P2P routing trust
    Stake {
        /// Amount in UCR atomic units to stake
        #[arg(long)]
        amount: u64,
    },
}

// ── configure ─────────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum ConfigureCommands {
    /// Set the minimum attestor peer count required before qualification.
    AttestationThreshold {
        /// New threshold value (e.g. 2).
        threshold: u8,
    },
}

// ── executor ──────────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum ExecutorCommands {
    /// Configure the executor (write config and health-check the URL).
    Configure {
        /// OpenHands server URL to configure (e.g. http://localhost:3000).
        #[arg(long)]
        openhands_url: String,
    },
    /// Show current executor mode and status.
    Status,
}

// ── init ──────────────────────────────────────────────────────────────────────

#[derive(Args, Debug)]
pub struct InitArgs {
    /// OpenHands server URL to pre-configure (optional).
    #[arg(long)]
    pub openhands_url: Option<String>,
    /// Overwrite if config already exists.
    #[arg(long)]
    pub force: bool,
    /// Skip interactive prompts (for CI / scripts).
    #[arg(long)]
    pub non_interactive: bool,
    /// Anthropic API key to embed as a hint in the config comment (not stored in file).
    #[arg(long)]
    pub api_key: Option<String>,
    /// Enable safe mode preset (Balanced autonomy, $1/day budget ceiling).
    #[arg(long)]
    pub safe: bool,
    /// Executor URL (alias for --openhands-url, used in non-interactive mode).
    #[arg(long)]
    pub executor_url: Option<String>,
    /// Run in solo mode: single-node operation without P2P quorum.
    #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
    pub solo: bool,
    /// Directory to initialise (default: ~/.urace).
    #[arg(long)]
    pub project_dir: Option<std::path::PathBuf>,
    /// Generate language-specific starter agent scaffold (python | node | go | rust).
    #[arg(long)]
    pub lang: Option<String>,
}

// ── run ───────────────────────────────────────────────────────────────────────

#[derive(Args)]
pub struct RunArgs {
    /// State directory (default: ~/.urace/state)
    #[arg(long, default_value = "state")]
    pub state_dir: String,

    /// Run only N cycles then exit (0 = run forever)
    #[arg(long, default_value = "0")]
    pub max_cycles: u64,

    /// Alias for --max-cycles (shorthand used by onboarding scripts)
    #[arg(long)]
    pub cycles: Option<u64>,

    /// Allow execution (default: true)
    #[arg(long, default_value = "true")]
    pub allow_execution: bool,

    /// Base URL of a live OpenHands server (overrides config file value).
    /// Example: --openhands-url http://localhost:3000
    #[arg(long)]
    pub openhands_url: Option<String>,

    /// Launch the TUI dashboard subscribed to live runtime events.
    #[arg(long)]
    pub tui: bool,

    /// Run in safe mode: Balanced autonomy, $1/day budget ceiling, no auto-deploy.
    #[arg(long)]
    pub safe: bool,

    /// Load a named operator template and pass its intent to the planner,
    /// skipping the project inspection phase.
    #[arg(long)]
    pub template: Option<String>,

    /// Skip peer discovery wait on startup (start immediately with 0 peers).
    #[arg(long)]
    pub no_wait: bool,

    /// Run in solo mode: single-node operation without P2P quorum (1 self-attestation suffices).
    #[arg(long, default_value_t = false)]
    pub solo: bool,

    /// Dual-rail economy mode: `on` | `off` | `hybrid`. Default = hybrid.
    /// Overrides `economy.mode` from the config file when set.
    #[arg(long, value_name = "MODE")]
    pub economy: Option<String>,
}

// ── telemetry ────────────────────────────────────────────────────────────────

#[derive(Args)]
pub struct TelemetryArgs {
    /// Number of recent events to display (default: 20)
    #[arg(long, default_value = "20")]
    pub tail: usize,
}

// ── traces ────────────────────────────────────────────────────────────────────

#[derive(Args)]
pub struct TracesArgs {
    /// Filter by domain: lifecycle, p2p, settlement, authority
    #[arg(long)]
    pub domain: Option<String>,

    /// Show only the most recent N spans (default: 20)
    #[arg(long, default_value = "20")]
    pub last: usize,

    /// Output raw JSON
    #[arg(long, short = 'j')]
    pub json: bool,
}

// ── inspect ───────────────────────────────────────────────────────────────────

#[derive(Args)]
pub struct InspectArgs {
    /// Output raw JSON snapshot instead of human table
    #[arg(long, short = 'j')]
    pub json: bool,
}

// ── status ────────────────────────────────────────────────────────────────────

#[derive(Args)]
pub struct StatusArgs {
    /// Show full detail including circuit breakers
    #[arg(long, short = 'v')]
    pub verbose: bool,
    /// Show full operator dashboard summary (all subsystems)
    #[arg(long)]
    pub full: bool,
    /// Show P2P network state: peers, NAT type, DHT size, remote cache
    #[arg(long)]
    pub network: bool,
}

// ── config ────────────────────────────────────────────────────────────────────

#[derive(Args)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub cmd: ConfigCommands,
}

#[derive(Subcommand)]
pub enum ConfigCommands {
    /// Print current configuration
    Show,

    /// Get a single config value by dotted path (e.g. network.port)
    Get {
        /// Dotted config path
        path: String,
    },

    /// Set a config value — requires authority check before saving
    Set {
        /// Dotted config path
        path: String,
        /// New value (string, coerced to target type)
        value: String,
    },

    /// Validate config against schema and print any errors
    Validate,

    /// Print the config file path
    Path,
}

// ── source ────────────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum SourceCommands {
    /// Register a new source adapter
    Add {
        /// Source kind (e.g. directory, github, git)
        #[arg(long)]
        kind: String,

        /// Explicit source ID (auto-generated if omitted)
        #[arg(long)]
        id: Option<String>,

        /// Extra config in key=value format (repeatable)
        #[arg(long = "set", value_parser = parse_kv)]
        config: Vec<(String, String)>,
    },

    /// List registered sources
    List,

    /// Remove a source by ID
    Remove {
        /// Source ID
        id: String,
    },

    /// Sync a source immediately
    Sync {
        /// Source ID
        id: String,
    },
}

// ── work ──────────────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum WorkCommands {
    /// List open work items
    List {
        /// Filter by status (open, assigned, completed)
        #[arg(long)]
        status: Option<String>,
    },

    /// Submit a bid for a work item
    Bid {
        /// Work item ID
        id: String,

        /// Bid amount in UCR
        #[arg(long)]
        amount: u64,
    },

    /// Assign a work item to this peer
    Assign {
        /// Work item ID
        id: String,
    },

    /// Remove a task from the quarantine log and allow it to be retried
    ClearQuarantine {
        /// Task ID to unblock
        task_id: String,
    },

    /// Show the market clearing price for a capability
    Price {
        /// Capability to query (e.g. "code-gen", "rust", "python")
        #[arg(long)]
        capability: String,
    },
}

// ── market ────────────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum MarketCommands {
    /// Browse live peers and their capabilities
    Browse {
        /// Filter by capability (optional)
        #[arg(long)]
        capability: Option<String>,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Show the market clearing price for a capability
    Price {
        /// Capability to query (e.g. "code-gen", "rust")
        capability: String,
    },
}

// ── network ───────────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum NetworkCommands {
    /// Add a bootstrap peer and probe reachability
    Bootstrap {
        /// Peer address in peer_id@host:port format
        addr: String,
    },
    /// List currently visible P2P peers
    Peers,
    /// Show P2P network status
    Status,
    /// Show top peers by average quality score
    Reputation,
    /// Manage a discovery-only bootstrap node for the URACE network
    BootstrapNode {
        #[command(subcommand)]
        cmd: BootstrapNodeCmd,
    },
}

#[derive(Subcommand)]
pub enum BootstrapNodeCmd {
    /// Start a discovery-only bootstrap node (runs in the foreground; Ctrl-C to stop)
    Start {
        /// UDP port to listen on
        #[arg(long, default_value = "9090")]
        port: u16,
    },
    /// Show bootstrap node status (running, peer count, addr)
    Status,
    /// Print the peer address string for use in DNS TXT records and config files
    Addr,
}

// ── settle ────────────────────────────────────────────────────────────────────

#[derive(Args)]
#[command(
    long_about = "Trigger or simulate a settlement cycle.\n\n[authority-gated: requires financial delegation]"
)]
pub struct SettleArgs {
    /// Show settlement status (rail, pending balance, next steps).
    #[command(subcommand)]
    pub cmd: Option<SettleSubcmd>,

    /// Simulate only — do not submit any real transaction.
    ///
    /// Prints estimated gas, fee, and rail status without touching the network.
    #[arg(long)]
    pub dry_run: bool,

    /// Amount to settle in UCR smallest units (default: 100 UCR = 10_000_000_000 units).
    #[arg(long, default_value_t = 100)]
    pub amount: u64,
}

#[derive(Subcommand)]
pub enum SettleSubcmd {
    /// Show current rail, pending UCR balance, and next steps.
    Status,
    /// Direct ldk-node Lightning operations (generate-invoice, pay).
    Lightning(LightningSettleArgs),
    /// Interactive wizard to select and validate a settlement rail.
    #[command(
        long_about = "Configure the settlement rail.\n\n[authority-gated: requires financial delegation]"
    )]
    Configure {
        /// Rail to configure non-interactively (lightning/evm/none). Omit for interactive wizard.
        #[arg(long)]
        rail: Option<String>,
        /// Credential or RPC URL for the selected rail (skips credential prompt).
        #[arg(long)]
        credential: Option<String>,
    },
}

#[derive(Args)]
pub struct LightningSettleArgs {
    #[command(subcommand)]
    pub cmd: LightningSettleSubcmd,
}

#[derive(Subcommand)]
pub enum LightningSettleSubcmd {
    /// Generate a BOLT-11 invoice via the local ldk-node.
    GenerateInvoice {
        /// Amount in satoshis.
        #[arg(long)]
        amount_sats: u64,
        /// Invoice description.
        #[arg(long, default_value = "URACE settlement")]
        description: String,
    },
    /// Pay a BOLT-11 invoice via the local ldk-node.
    Pay {
        /// BOLT-11 invoice string.
        bolt11: String,
    },
}

// ── tui ───────────────────────────────────────────────────────────────────────

#[derive(Args)]
pub struct TuiArgs {
    /// Polling interval in milliseconds (how often to refresh data from state files)
    #[arg(long, default_value = "500")]
    pub interval_ms: u64,
}

// ── Helpers ───────────────────────────────────────────────────────────────────

// ── web ───────────────────────────────────────────────────────────────────────

#[derive(Debug, clap::Args)]
pub struct WebArgs {
    /// TCP port for the web UI (default: 7400)
    #[arg(long, default_value = "7400")]
    pub port: u16,

    /// Bind address
    #[arg(long, default_value = "127.0.0.1")]
    pub bind: String,

    /// Bearer token (auto-generated if not set)
    #[arg(long)]
    pub token: Option<String>,
}

// ── Helpers ───────────────────────────────────────────────────────────────────

// ── synthesise ────────────────────────────────────────────────────────────────

#[derive(Args, Debug)]
pub struct SynthesiseArgs {
    /// Path to natural-language specification file.
    #[arg(long)]
    pub spec: std::path::PathBuf,
}

// ── O4/W1/W2 arg types ────────────────────────────────────────────────────────

#[derive(Args)]
pub struct ImproveArgs {
    /// Natural language spec text.
    pub spec: String,
    /// Do not mint UCR even on passing gate (dry run).
    #[arg(long)]
    pub dry_run: bool,
    /// Sandbox directory (default: .urace/sandbox-manual).
    #[arg(long)]
    pub sandbox: Option<std::path::PathBuf>,
    /// Disable benchmark gate for this run.
    #[arg(long)]
    pub no_benchmark_gate: bool,
    /// Write signed provenance to this path after acceptance.
    #[arg(long)]
    pub emit_provenance: Option<std::path::PathBuf>,
}

#[derive(Args)]
pub struct ExplainArgs {
    /// Claim ID to explain.
    pub claim_id: String,
    /// Run the replay tape and print PASS/FAIL.
    #[arg(long)]
    pub replay: bool,
}

#[derive(Args)]
pub struct ReplayArgs {
    /// Path to a captured replay tape file.
    pub tape_path: std::path::PathBuf,
}

#[derive(Args)]
pub struct ClaimReviewArgs {
    /// Specific claim ID to review. Omit to list pending claims.
    #[arg(long)]
    pub claim_id: Option<String>,
    /// Approve all pending claims without prompting.
    #[arg(long)]
    pub approve_all: bool,
}

#[derive(Debug, Args)]
pub struct InstallArgs {
    /// Install the full recommended set (serena, ast-grep, caveman).
    #[arg(long)]
    pub recommended: bool,

    /// Install a specific tool. Repeatable: `--with serena --with ast-grep`.
    #[arg(long, value_name = "TOOL")]
    pub with: Vec<String>,
}

/// Parse a `key=value` string into a tuple.
fn parse_kv(s: &str) -> Result<(String, String), String> {
    s.split_once('=')
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .ok_or_else(|| format!("expected KEY=VALUE, got {s:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_debug_assert() {
        // clap's debug_assert validates the CLI structure at test time
        Cli::command().debug_assert();
    }

    #[test]
    fn version_subcommand_parses() {
        let cli = Cli::try_parse_from(["urace", "version"]).unwrap();
        assert!(matches!(cli.command, Commands::Version));
    }

    #[test]
    fn status_parses() {
        let cli = Cli::try_parse_from(["urace", "status"]).unwrap();
        assert!(matches!(cli.command, Commands::Status(_)));
    }

    #[test]
    fn run_parses_defaults() {
        let cli = Cli::try_parse_from(["urace", "run"]).unwrap();
        if let Commands::Run(args) = cli.command {
            assert_eq!(args.max_cycles, 0);
            assert!(args.allow_execution);
            assert!(!args.solo, "solo must default to false");
        } else {
            panic!("expected Run");
        }
    }

    #[test]
    fn run_parses_solo_flag() {
        let cli = Cli::try_parse_from(["urace", "run", "--solo"]).unwrap();
        if let Commands::Run(args) = cli.command {
            assert!(args.solo, "--solo flag must be parsed as true");
        } else {
            panic!("expected Run");
        }
    }

    #[test]
    fn source_add_parses() {
        let cli = Cli::try_parse_from(["urace", "source", "add", "--kind", "directory"]).unwrap();
        if let Commands::Source {
            cmd: SourceCommands::Add { kind, id, .. },
        } = cli.command
        {
            assert_eq!(kind, "directory");
            assert!(id.is_none());
        } else {
            panic!("expected source add");
        }
    }

    #[test]
    fn config_set_parses() {
        let cli = Cli::try_parse_from(["urace", "config", "set", "network.port", "7302"]).unwrap();
        if let Commands::Config(ConfigArgs {
            cmd: ConfigCommands::Set { path, value },
        }) = cli.command
        {
            assert_eq!(path, "network.port");
            assert_eq!(value, "7302");
        } else {
            panic!("expected config set");
        }
    }

    #[test]
    fn work_bid_parses() {
        let cli =
            Cli::try_parse_from(["urace", "work", "bid", "work-001", "--amount", "100"]).unwrap();
        if let Commands::Work {
            cmd: WorkCommands::Bid { id, amount },
        } = cli.command
        {
            assert_eq!(id, "work-001");
            assert_eq!(amount, 100);
        } else {
            panic!("expected work bid");
        }
    }

    #[test]
    fn json_flag_is_global() {
        let cli = Cli::try_parse_from(["urace", "--json", "version"]).unwrap();
        assert!(cli.json);
    }

    #[test]
    fn doctor_parses() {
        let cli = Cli::try_parse_from(["urace", "doctor"]).unwrap();
        assert!(matches!(cli.command, Commands::Doctor));
    }

    #[test]
    fn tui_parses() {
        let cli = Cli::try_parse_from(["urace", "tui"]).unwrap();
        assert!(matches!(cli.command, Commands::Tui(_)));
    }

    #[test]
    fn exchange_status_parses() {
        let cli = Cli::try_parse_from(["urace", "exchange", "status"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Exchange(ExchangeArgs {
                cmd: ExchangeCommands::Status { .. }
            })
        ));
    }

    #[test]
    fn exchange_ask_parses() {
        let cli = Cli::try_parse_from(["urace", "exchange", "ask", "feat-001", "--price", "500"])
            .unwrap();
        if let Commands::Exchange(ExchangeArgs {
            cmd: ExchangeCommands::Ask { atom_id, price, .. },
        }) = cli.command
        {
            assert_eq!(atom_id, "feat-001");
            assert_eq!(price, 500);
        } else {
            panic!("expected exchange ask");
        }
    }

    #[test]
    fn init_solo_defaults() {
        let cli = Cli::try_parse_from(["urace", "init"]).unwrap();
        if let Commands::Init(args) = cli.command {
            assert!(args.solo, "solo must default to true");
            assert!(args.project_dir.is_none());
            assert!(!args.force);
        } else {
            panic!("expected init");
        }
    }

    #[test]
    fn init_solo_with_project_dir() {
        let cli = Cli::try_parse_from(["urace", "init", "--project-dir", "/tmp/myproj"]).unwrap();
        if let Commands::Init(args) = cli.command {
            assert_eq!(
                args.project_dir.as_deref(),
                Some(std::path::Path::new("/tmp/myproj"))
            );
        } else {
            panic!("expected init");
        }
    }

    #[test]
    fn init_no_solo() {
        let cli = Cli::try_parse_from(["urace", "init", "--solo=false"]).unwrap();
        if let Commands::Init(args) = cli.command {
            assert!(!args.solo, "--solo=false must set solo to false");
        } else {
            panic!("expected init");
        }
    }

    #[test]
    fn synthesise_parses() {
        let cli =
            Cli::try_parse_from(["urace", "synthesise", "--spec", "/tmp/feature.txt"]).unwrap();
        if let Commands::Synthesise(args) = cli.command {
            assert_eq!(args.spec, std::path::PathBuf::from("/tmp/feature.txt"));
        } else {
            panic!("expected Synthesise");
        }
    }

    #[test]
    fn init_lang_flag_parses() {
        let cli = Cli::try_parse_from(["urace", "init", "--lang", "python"]).unwrap();
        if let Commands::Init(args) = cli.command {
            assert_eq!(args.lang.as_deref(), Some("python"));
        } else {
            panic!("expected Init");
        }
    }

    #[test]
    fn init_lang_absent_is_none() {
        let cli = Cli::try_parse_from(["urace", "init"]).unwrap();
        if let Commands::Init(args) = cli.command {
            assert!(args.lang.is_none());
        } else {
            panic!("expected Init");
        }
    }
}
