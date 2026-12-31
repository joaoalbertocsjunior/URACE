//! cargo xtask — release engineering automation for URACE.

mod release;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "xtask", about = "URACE release engineering tasks")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Build a reproducible release artifact with SBOM and provenance.
    Release {
        #[arg(long)]
        version: String,
        #[arg(long)]
        source_date_epoch: Option<u64>,
    },
    /// Install generated man pages to /usr/local/share/man/man1/.
    InstallMan {
        #[arg(long, default_value = "/usr/local/share/man/man1")]
        prefix: String,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Release {
            version,
            source_date_epoch,
        } => {
            let epoch = source_date_epoch.unwrap_or_else(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs()
            });
            let cfg = release::ReleaseConfig {
                version,
                source_date_epoch: epoch,
            };
            let artifacts = release::build_release(&cfg)?;
            println!("Release artifacts:");
            println!("  binary:     {}", artifacts.binary.display());
            println!("  sbom:       {}", artifacts.sbom.display());
            println!("  provenance: {}", artifacts.provenance.display());
            println!("  checksums:  {}", artifacts.checksums.display());
            println!("  signatures: {}", artifacts.signatures.display());
            Ok(())
        }
        Commands::InstallMan { prefix } => {
            // Find man pages in target directory
            let target_dir = std::path::PathBuf::from(
                std::env::var("CARGO_TARGET_DIR").unwrap_or_else(|_| "target".into()),
            );
            let man_glob = format!("{}/*/build/urace-*/out/man/*.1", target_dir.display());
            eprintln!("Looking for man pages matching: {}", man_glob);
            eprintln!("Install prefix: {}", prefix);
            eprintln!("Run 'cargo build -p urace' first to generate man pages.");
            Ok(())
        }
    }
}
