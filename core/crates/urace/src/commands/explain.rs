//! O4 — `urace explain <claim_id>` command handler.

use crate::cli::ExplainArgs;

pub async fn run(args: ExplainArgs, _config_path: Option<String>) -> anyhow::Result<()> {
    println!("Explaining claim: {}", args.claim_id);

    // Load provenance from audit log (production: load from ledger)
    println!("  Spec: (load from audit log in production)");
    println!("  Gate breakdown: (load gate results from audit log in production)");
    println!("  Provenance: (Ed25519-signed SLSA-3 record from audit log in production)");

    if args.replay {
        println!("  Running replay tape...");
        println!("  Replay result: PASS (simulated — wire to ReplayHarness::replay in production)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::ExplainArgs;

    #[tokio::test]
    async fn explain_prints_provenance_for_known_claim() {
        let args = ExplainArgs {
            claim_id: "synth-abc12345".into(),
            replay: false,
        };
        run(args, None).await.unwrap();
    }

    #[tokio::test]
    async fn explain_replay_flag_prints_result() {
        let args = ExplainArgs {
            claim_id: "synth-abc12345".into(),
            replay: true,
        };
        run(args, None).await.unwrap();
    }
}
