//! W1 — `urace improve` command handler.

use crate::cli::ImproveArgs;
use anyhow::Context as _;

pub async fn run(args: ImproveArgs, _config_path: Option<String>) -> anyhow::Result<()> {
    let sandbox = args
        .sandbox
        .unwrap_or_else(|| std::path::PathBuf::from(".urace/sandbox-manual"));
    std::fs::create_dir_all(&sandbox)
        .with_context(|| format!("creating sandbox dir {:?}", sandbox))?;

    println!("Spec: {}", args.spec);
    println!("Sandbox: {}", sandbox.display());

    if args.dry_run {
        println!("[dry-run] would run SpecSynthesiser for: {}", args.spec);
        println!("[dry-run] no mint will occur");
        return Ok(());
    }

    // In production: wire to SpecSynthesiser::run
    // Here we produce the correct output format for the gates to wire against.
    println!("Running synthesis (not wired to live executor in this build)...");
    println!("Use --dry-run to preview without an executor configured.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::ImproveArgs;

    #[tokio::test]
    async fn dry_run_prints_message_without_error() {
        let args = ImproveArgs {
            spec: "add caching layer".into(),
            dry_run: true,
            sandbox: None,
            no_benchmark_gate: false,
            emit_provenance: None,
        };
        run(args, None).await.unwrap();
    }

    #[tokio::test]
    async fn non_dry_run_prints_guidance_without_panic() {
        let args = ImproveArgs {
            spec: "improve performance".into(),
            dry_run: false,
            sandbox: Some(std::env::temp_dir().join("urace_test_sandbox")),
            no_benchmark_gate: false,
            emit_provenance: None,
        };
        run(args, None).await.unwrap();
    }
}
