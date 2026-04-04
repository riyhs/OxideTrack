mod app;
mod config;
mod db;
mod export;
mod pricing;
mod sync;
mod ui;

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "oxtrack", about = "AI token usage tracker", long_about = None)]
struct Cli {
    /// Path to config file (default: %APPDATA%/oxidetrack/config.toml)
    #[arg(short, long)]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Pull latest token data from all configured sources
    Sync,
    /// Export usage report to HTML (or CSV with --csv)
    Export {
        /// Output file path (default: from config or data_dir/report.html)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Number of days to include (default: 30)
        #[arg(short, long, default_value = "30")]
        days: i64,
        /// Export as CSV instead of HTML
        #[arg(long)]
        csv: bool,
    },
    /// Show interactive TUI dashboard (default)
    Dashboard,
    /// Print a schema discovery report for a source DB
    Inspect {
        /// Path to an OpenCode or Zed SQLite database
        path: PathBuf,
    },
    /// Recalculate costs for all stored records using current pricing config
    Recalc,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    let cfg = config::Config::load(cli.config.as_deref())?;
    let db_path = cfg.data_dir().join("usage.db");
    std::fs::create_dir_all(db_path.parent().unwrap())?;

    let db = db::Database::open(&db_path)?;

    match cli.command.unwrap_or(Commands::Dashboard) {
        Commands::Sync => {
            println!("Syncing from all configured sources...");
            let count = sync::sync_all(&cfg, &db)?;
            println!("Done. {} new records.", count);
        }
        Commands::Export { output, days, csv } => {
            let output = output.unwrap_or_else(|| cfg.export_file_path());
            if let Some(parent) = output.parent() {
                std::fs::create_dir_all(parent).ok();
            }
            if csv {
                let csv_path = output.with_extension("csv");
                export::write_csv(&db, &cfg, days, &csv_path)?;
                println!("CSV written to {}", csv_path.display());
            } else {
                let report = export::build_report(&db, &cfg, days)?;
                export::write_html(&report, &output)?;
                println!("Report written to {}", output.display());
            }
        }
        Commands::Dashboard => {
            ui::run(cfg, db).await?;
        }
        Commands::Inspect { path } => {
            sync::inspect_schema(&path)?;
        }
        Commands::Recalc => {
            println!("Recalculating costs for all records...");
            let updated = db.recalculate_costs(&cfg)?;
            println!("Done. {} records updated.", updated);
        }
    }

    Ok(())
}
