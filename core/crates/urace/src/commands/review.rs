//! W2 — `urace claim-review` command handler.

use crate::cli::ClaimReviewArgs;

pub async fn run(args: ClaimReviewArgs, _config_path: Option<String>) -> anyhow::Result<()> {
    if let Some(claim_id) = &args.claim_id {
        println!("Reviewing claim: {}", claim_id);
        println!("Status: Pending");
        println!("Action: (wire to ledger pending claims in production)");
    } else if args.approve_all {
        println!("Approving all pending claims...");
        println!("(wire to ledger pending claims in production)");
    } else {
        println!("Pending claims:");
        println!("  (none — wire to ledger in production)");
        println!("Use --claim-id <id> to review a specific claim");
        println!("Use --approve-all to approve all pending claims");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::ClaimReviewArgs;

    #[tokio::test]
    async fn review_list_runs_without_error() {
        let args = ClaimReviewArgs {
            claim_id: None,
            approve_all: false,
        };
        run(args, None).await.unwrap();
    }

    #[tokio::test]
    async fn review_specific_claim_runs_without_error() {
        let args = ClaimReviewArgs {
            claim_id: Some("synth-abc12345".into()),
            approve_all: false,
        };
        run(args, None).await.unwrap();
    }
}
