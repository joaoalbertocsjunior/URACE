fn main() {
    println!("cargo:rerun-if-changed=src/cli.rs");

    let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let man_dir = out_dir.join("man");
    std::fs::create_dir_all(&man_dir).unwrap();

    let cmd = build_cli();

    // Write top-level man page
    let man = clap_mangen::Man::new(cmd.clone());
    let mut buf = Vec::new();
    man.render(&mut buf).unwrap();
    std::fs::write(man_dir.join("urace.1"), &buf).unwrap();

    // Write per-subcommand man pages
    for sub in cmd.get_subcommands() {
        let name: &'static str = Box::leak(format!("urace-{}", sub.get_name()).into_boxed_str());
        let sub_man = clap_mangen::Man::new(sub.clone().name(name));
        let mut sub_buf = Vec::new();
        sub_man.render(&mut sub_buf).unwrap();
        std::fs::write(man_dir.join(format!("{name}.1")), &sub_buf).unwrap();
    }

    // Export man dir path for tests
    println!("cargo:rustc-env=URACE_MAN_DIR={}", man_dir.display());
}

fn build_cli() -> clap::Command {
    clap::Command::new("urace")
        .version("0.1.0")
        .about("URACE — governance-first P2P runtime for autonomous product improvement")
        .arg(
            clap::Arg::new("config")
                .long("config")
                .global(true)
                .help("Override config file path (default: ~/.urace/config.json)")
                .num_args(1),
        )
        .arg(
            clap::Arg::new("root")
                .long("root")
                .global(true)
                .help("Override runtime root directory (default: ~/.urace)")
                .num_args(1),
        )
        .arg(
            clap::Arg::new("json")
                .long("json")
                .short('j')
                .global(true)
                .help("Output in JSON (machine-readable)")
                .action(clap::ArgAction::SetTrue),
        )
        // ── Daemon ────────────────────────────────────────────────────────────
        .subcommand(clap::Command::new("run")
            .about("Start the autonomous daemon loop"))
        .subcommand(clap::Command::new("stop")
            .about("Signal the running daemon to stop cleanly"))
        // ── Status / introspection ────────────────────────────────────────────
        .subcommand(clap::Command::new("status")
            .about("Show runtime status (reads ~/.urace/state.json)"))
        .subcommand(clap::Command::new("vitals")
            .about("Show runtime vitals (lifecycle, APS score, cycle count, counts)"))
        .subcommand(clap::Command::new("inspect")
            .about("Inspect current product state (goals, KPIs, ROI) as a live snapshot"))
        .subcommand(clap::Command::new("telemetry")
            .about("Print recent runtime events from state/telemetry.jsonl"))
        .subcommand(clap::Command::new("traces")
            .about("Show OTel-style trace spans recorded in state/traces.jsonl"))
        // ── Config ────────────────────────────────────────────────────────────
        .subcommand(clap::Command::new("config")
            .about("Get, set, or validate configuration keys")
            .subcommand(clap::Command::new("show").about("Print current configuration"))
            .subcommand(clap::Command::new("get").about("Get a single config value by dotted path"))
            .subcommand(clap::Command::new("set").about("Set a config value"))
            .subcommand(clap::Command::new("validate").about("Validate config against schema"))
            .subcommand(clap::Command::new("path").about("Print the config file path")))
        .subcommand(clap::Command::new("configure")
            .about("Adjust operator configuration values (attestation-threshold, …)")
            .subcommand(clap::Command::new("attestation-threshold")
                .about("Set the minimum attestor peer count required before qualification")))
        .subcommand(clap::Command::new("version")
            .about("Print version information"))
        // ── Onboarding ────────────────────────────────────────────────────────
        .subcommand(clap::Command::new("doctor")
            .about("Run pre-flight health checks and print actionable fixes"))
        .subcommand(clap::Command::new("setup")
            .about("Check configuration and show what would happen (operator setup helper)"))
        .subcommand(clap::Command::new("init")
            .about("Write a starter config to ~/.urace/config.yaml (or --config path)"))
        // ── Sources ───────────────────────────────────────────────────────────
        .subcommand(clap::Command::new("source")
            .about("Source adapter management (add / list / remove)")
            .subcommand(clap::Command::new("add").about("Register a new source adapter"))
            .subcommand(clap::Command::new("list").about("List registered sources"))
            .subcommand(clap::Command::new("remove").about("Remove a source by ID"))
            .subcommand(clap::Command::new("sync").about("Sync a source immediately")))
        // ── Work ──────────────────────────────────────────────────────────────
        .subcommand(clap::Command::new("work")
            .about("Work market management (list / bid / assign)")
            .subcommand(clap::Command::new("list").about("List open work items"))
            .subcommand(clap::Command::new("bid").about("Submit a bid for a work item"))
            .subcommand(clap::Command::new("assign").about("Assign a work item to this peer"))
            .subcommand(clap::Command::new("clear-quarantine").about("Remove a task from the quarantine log"))
            .subcommand(clap::Command::new("price").about("Show the market clearing price for a capability")))
        // ── TUI / Web ─────────────────────────────────────────────────────────
        .subcommand(clap::Command::new("tui")
            .about("Launch the TUI dashboard (requires a running daemon)"))
        .subcommand(clap::Command::new("web")
            .about("Start the web dashboard (axum + HTMX)"))
        // ── Governance ────────────────────────────────────────────────────────
        .subcommand(clap::Command::new("evidence")
            .about("Browse evidence records"))
        .subcommand(clap::Command::new("blocker")
            .about("Manage blockers (list / resolve)"))
        .subcommand(clap::Command::new("decision")
            .about("Browse decision records"))
        .subcommand(clap::Command::new("milestone")
            .about("Browse milestones"))
        .subcommand(clap::Command::new("compliance")
            .about("Browse compliance records"))
        .subcommand(clap::Command::new("rules")
            .about("Browse governance rules"))
        .subcommand(clap::Command::new("inbox")
            .about("Manage patch proposal inbox (list / apply / reject / count)"))
        .subcommand(clap::Command::new("governance")
            .about("Governance token and path management (issue-token / list-protected-paths)"))
        // ── Metrics ───────────────────────────────────────────────────────────
        .subcommand(clap::Command::new("audit")
            .about("Browse the audit log"))
        .subcommand(clap::Command::new("goals")
            .about("Manage goals / objectives"))
        .subcommand(clap::Command::new("data")
            .about("Browse data records"))
        .subcommand(clap::Command::new("trace")
            .about("Show the lifecycle audit trace"))
        .subcommand(clap::Command::new("kpi")
            .about("KPI and ROI queries from provenance data (roi / savings-by-class / goal-completion-rate)"))
        // ── Reporting ─────────────────────────────────────────────────────────
        .subcommand(clap::Command::new("usage")
            .about("Show executor usage patterns and summary"))
        .subcommand(clap::Command::new("report")
            .about("Generate or display runtime reports (vitals / cycle / audit)"))
        // ── Exchange ──────────────────────────────────────────────────────────
        .subcommand(clap::Command::new("exchange")
            .about("Feature market commands (status, list, show, rank, ask, fill, …)"))
        // ── Work / plan / quality ─────────────────────────────────────────────
        .subcommand(clap::Command::new("github")
            .about("GitHub integration (status / connect / push-goals / trigger-workflow)"))
        .subcommand(clap::Command::new("plan")
            .about("Work planning (show / create / status)"))
        .subcommand(clap::Command::new("check")
            .about("Run pre-flight checks"))
        .subcommand(clap::Command::new("quality")
            .about("Show or run quality gates"))
        .subcommand(clap::Command::new("context")
            .about("Show cognitive context summary"))
        .subcommand(clap::Command::new("classify")
            .about("Classify a work item or string"))
        .subcommand(clap::Command::new("derive")
            .about("Derive system manifest from patterns"))
        .subcommand(clap::Command::new("propose")
            .about("Propose a change (requires authority)"))
        .subcommand(clap::Command::new("skills")
            .about("Export qualified capabilities as SKILL.md"))
        // ── Runtime / trial / upgrade ─────────────────────────────────────────
        .subcommand(clap::Command::new("trial")
            .about("Run qualification trial or show trial status"))
        .subcommand(clap::Command::new("update")
            .about("Upgrade runtime (check / apply / rollback)"))
        .subcommand(clap::Command::new("features")
            .about("List or toggle runtime feature flags"))
        .subcommand(clap::Command::new("crc")
            .about("Compute content-addressable CRC of runtime state"))
        // ── Product management ────────────────────────────────────────────────
        .subcommand(clap::Command::new("product")
            .about("Product registry management"))
        .subcommand(clap::Command::new("content")
            .about("Content store management"))
        .subcommand(clap::Command::new("rollback")
            .about("Rollback to a previous product snapshot"))
        .subcommand(clap::Command::new("peer-review")
            .about("Submit or list peer review requests"))
        // ── Settlement ────────────────────────────────────────────────────────
        .subcommand(clap::Command::new("settle")
            .about("Trigger or simulate a settlement cycle"))
        .subcommand(clap::Command::new("balance")
            .about("Show current UCR balance and estimated USD value"))
        .subcommand(clap::Command::new("withdraw")
            .about("Withdraw UCR from local ledger to on-chain ERC20"))
        .subcommand(clap::Command::new("token")
            .about("UCR token management (balance / history / withdraw / stake)")
            .subcommand(clap::Command::new("balance").about("Show UCR balance"))
            .subcommand(clap::Command::new("history").about("Show recent UCR transfer history"))
            .subcommand(clap::Command::new("withdraw").about("Withdraw UCR to on-chain ERC20"))
            .subcommand(clap::Command::new("stake").about("Stake UCR as sybil-resistance collateral")))
        // ── Executor ──────────────────────────────────────────────────────────
        .subcommand(clap::Command::new("executor")
            .about("Executor configuration and status")
            .subcommand(clap::Command::new("configure").about("Configure the executor"))
            .subcommand(clap::Command::new("status").about("Show current executor mode and status")))
        // ── Market ────────────────────────────────────────────────────────────
        .subcommand(clap::Command::new("market")
            .about("Live capability marketplace (browse / price)")
            .subcommand(clap::Command::new("browse").about("Browse live peers and their capabilities"))
            .subcommand(clap::Command::new("price").about("Show the market clearing price for a capability")))
        // ── Network ───────────────────────────────────────────────────────────
        .subcommand(clap::Command::new("network")
            .about("P2P network management (bootstrap / peers / status)")
            .subcommand(clap::Command::new("bootstrap").about("Add a bootstrap peer and probe reachability"))
            .subcommand(clap::Command::new("peers").about("List currently visible P2P peers"))
            .subcommand(clap::Command::new("status").about("Show P2P network status"))
            .subcommand(clap::Command::new("reputation").about("Show top peers by average quality score"))
            .subcommand(clap::Command::new("bootstrap-node")
                .about("Manage a discovery-only bootstrap node")
                .subcommand(clap::Command::new("start").about("Start a discovery-only bootstrap node"))
                .subcommand(clap::Command::new("status").about("Show bootstrap node status"))
                .subcommand(clap::Command::new("addr").about("Print the peer address string"))))
        // ── Spec-driven synthesis ─────────────────────────────────────────────
        .subcommand(clap::Command::new("synthesise")
            .about("Synthesise a feature from a natural-language spec file (A11)"))
        // ── Solo loop ─────────────────────────────────────────────────────────
        .subcommand(clap::Command::new("improve")
            .about("Synthesize + accept one claim (no unattended loop needed)"))
        .subcommand(clap::Command::new("explain")
            .about("Full provenance + optional deterministic replay for one claim"))
        .subcommand(clap::Command::new("replay")
            .about("Replay a captured tape offline"))
        .subcommand(clap::Command::new("claim-review")
            .about("Review pending HITL claims; prompt accept/reject"))
}
