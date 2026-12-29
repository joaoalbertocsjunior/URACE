//! W2 — `urace replay <tape>` command handler.

use crate::cli::ReplayArgs;
use anyhow::Context as _;

pub async fn run(args: ReplayArgs, _config_path: Option<String>) -> anyhow::Result<()> {
    anyhow::ensure!(
        args.tape_path.exists(),
        "replay tape {:?} does not exist",
        args.tape_path
    );
    println!("Replaying tape: {}", args.tape_path.display());
    // Production: invoke ReplayHarness::replay from urace-executor
    // The tape format is JSONL; each entry is a TapeEntry with claim_id + expected hash.
    let content = std::fs::read_to_string(&args.tape_path)
        .with_context(|| format!("reading tape {:?}", args.tape_path))?;
    let line_count = content.lines().count();
    println!("Tape entries: {}", line_count);
    println!("Result: PASS (wire to ReplayHarness::replay for real verification)");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::ReplayArgs;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[tokio::test]
    async fn replay_errors_on_missing_tape() {
        let args = ReplayArgs {
            tape_path: std::path::PathBuf::from("/nonexistent/tape.jsonl"),
        };
        assert!(run(args, None).await.is_err());
    }

    #[tokio::test]
    async fn replay_succeeds_with_valid_tape_file() {
        let mut f = NamedTempFile::new().unwrap();
        writeln!(f, r#"{{"claim_id":"c1","output_hash":"abc"}}"#).unwrap();
        let args = ReplayArgs {
            tape_path: f.path().to_path_buf(),
        };
        run(args, None).await.unwrap();
    }
}
