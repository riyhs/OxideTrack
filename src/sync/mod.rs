pub mod opencode;
pub mod zed;

use anyhow::Result;
use rusqlite::Connection;
use std::path::Path;

use crate::config::Config;
use crate::db::{Database, UsageRecord};

/// Run all enabled source syncs and return total new records inserted.
pub async fn sync_all(cfg: &Config, db: &Database) -> Result<usize> {
    let mut total = 0usize;

    if cfg.sources.opencode {
        if let Ok(n) = opencode::sync(cfg, db) {
            total += n; // errors surface through the status bar in TUI; CLI sees the total
        }
    }

    if cfg.sources.zed {
        if let Ok(n) = zed::sync(cfg, db) {
            total += n;
        }
    }

    if cfg.sources.copilot {
        // Copilot sync not yet implemented; silently skip in sync_all.
        // The CLI `sync` command reports this separately.
    }

    Ok(total)
}

/// Print the table names and schemas of a SQLite database to stdout.
/// Use `oxtrack inspect <path>` to discover OpenCode / Zed DB layouts.
pub fn inspect_schema(path: &Path) -> Result<()> {
    let conn = Connection::open(path)?;
    println!("=== Schema: {} ===\n", path.display());

    let mut stmt =
        conn.prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")?;
    let tables: Vec<String> = stmt
        .query_map([], |row| row.get(0))?
        .filter_map(|r| r.ok())
        .collect();

    for table in &tables {
        println!("TABLE: {}", table);
        let mut col_stmt =
            conn.prepare(&format!("PRAGMA table_info(\"{}\")", table))?;
        let cols = col_stmt.query_map([], |row| {
            Ok(format!(
                "  {} {} {}",
                row.get::<_, String>(1)?, // name
                row.get::<_, String>(2)?, // type
                if row.get::<_, i64>(5)? == 1 { "PK" } else { "" }
            ))
        })?;
        for col in cols.filter_map(|c| c.ok()) {
            println!("{}", col);
        }

        // Show first 3 rows so we can see what data looks like
        if let Ok(mut s) = conn.prepare(&format!("SELECT * FROM \"{}\" LIMIT 3", table)) {
            let col_count = s.column_count();
            if let Ok(mut rows) = s.query([]) {
                while let Ok(Some(row)) = rows.next() {
                    let cells: Vec<String> = (0..col_count)
                        .map(|i| {
                            row.get::<_, rusqlite::types::Value>(i)
                                .map(|v| format!("{:?}", v))
                                .unwrap_or_default()
                        })
                        .collect();
                    println!("  ROW: {}", cells.join(" | "));
                }
            }
        }
        println!();
    }
    Ok(())
}

// ─── Shared helpers ────────────────────────────────────────────────────────────

/// Normalise provider names to lowercase consistent keys.
pub fn normalise_provider(raw: &str) -> String {
    let r = raw.to_lowercase();
    if r.contains("anthropic") || r.contains("claude") {
        "anthropic".into()
    } else if r.contains("openai") || r.contains("gpt") || r.contains("o1") {
        "openai".into()
    } else if r.contains("google") || r.contains("gemini") {
        "google".into()
    } else if r.contains("ollama") {
        "ollama".into()
    } else if r.contains("groq") {
        "groq".into()
    } else {
        r
    }
}

/// A record builder that the sync adapters fill in.
pub struct RecordBuilder {
    pub source: &'static str,
}

impl RecordBuilder {
    pub fn build(
        &self,
        provider: impl Into<String>,
        model: impl Into<String>,
        project: Option<String>,
        input: i64,
        output: i64,
        cost: f64,
        session_id: impl Into<String>,
        recorded_at: impl Into<String>,
    ) -> UsageRecord {
        UsageRecord {
            source: self.source.to_string(),
            provider: provider.into(),
            model: model.into(),
            project,
            input_tokens: input,
            output_tokens: output,
            cost_usd: cost,
            session_id: Some(session_id.into()),
            recorded_at: recorded_at.into(),
        }
    }
}
