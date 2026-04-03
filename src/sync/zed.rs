//! Zed sync adapter.
//!
//! Zed stores AI completion metadata in a SQLite database under:
//!   Windows: %APPDATA%\Zed\db\0-stable\N\db    (where N is a numeric shard)
//!   Linux:   ~/.local/share/zed/db/0-stable/N/db
//!   macOS:   ~/Library/Application Support/Zed/db/0-stable/N/db
//!
//! Run `oxtrack inspect <path>` to see the exact schema. The tables of interest are
//! typically `language_model_usages` or similar.
//!
//! Zed also stores thread data in a separate `threads.db` which may contain
//! project folder paths. We attempt to extract project context from there.

use anyhow::{Context, Result};
use rusqlite::Connection;

use super::{normalise_provider, RecordBuilder};
use crate::config::Config;
use crate::db::Database;

pub fn sync(cfg: &Config, db: &Database) -> Result<usize> {
    let src_path = locate_db(cfg)?;
    let src = Connection::open(&src_path)
        .with_context(|| format!("Cannot open Zed DB at {}", src_path.display()))?;

    let last_sync = db.get_last_sync("zed")?.unwrap_or_default();
    let builder = RecordBuilder { source: "zed" };

    // ── Attempt known Zed schema ───────────────────────────────────────────────
    // Zed stores completions in `language_model_usages` (confirmed in zed v0.16x)
    // Columns: id, provider, model, input_tokens, output_tokens, timestamp
    let mut records = Vec::new();

    let query_result = src.prepare(
        "SELECT id, provider, model,
                COALESCE(input_tokens, 0),
                COALESCE(output_tokens, 0),
                timestamp
         FROM language_model_usages
         WHERE (timestamp > ?1 OR ?1 = '')
         ORDER BY timestamp ASC",
    );

    match query_result {
        Ok(mut stmt) => {
            let rows = stmt.query_map([&last_sync], |row| {
                Ok((
                    row.get::<_, i64>(0)?,    // id
                    row.get::<_, String>(1)?, // provider
                    row.get::<_, String>(2)?, // model
                    row.get::<_, i64>(3)?,    // input_tokens
                    row.get::<_, i64>(4)?,    // output_tokens
                    row.get::<_, String>(5)?, // timestamp
                ))
            })?;

            // Try to load project context from Zed's threads.db
            let project_ctx = load_zed_project_context();

            for row in rows.filter_map(|r| r.ok()) {
                let (id, raw_provider, model, input, output, ts) = row;
                let provider = normalise_provider(&raw_provider);
                let cost = cfg.calc_cost(&model, input, output);

                // Try to find a project from threads.db context
                let project = project_ctx.as_ref().and_then(|ctx| {
                    // Use the most recently active project as fallback
                    ctx.last().and_then(|folder| cfg.resolve_project(folder))
                });

                records.push(builder.build(
                    provider,
                    &model,
                    project,
                    input,
                    output,
                    cost,
                    format!("zed:{}", id),
                    &ts,
                ));
            }
        }
        Err(_) => {
            // Schema not recognised — tell the user how to fix it
            return Err(anyhow::anyhow!(
                "Zed schema not recognised. \
                 Run `oxtrack inspect {}` and update the SQL in src/sync/zed.rs.",
                src_path.display()
            ));
        }
    }

    let inserted = db.insert_records(&records)?;
    db.update_sync_state("zed")?;
    Ok(inserted)
}

/// Try to load project folder paths from Zed's threads.db.
/// Returns a list of folder paths from recent threads.
fn load_zed_project_context() -> Option<Vec<String>> {
    let threads_db = locate_threads_db()?;
    let conn = Connection::open(&threads_db).ok()?;

    // Try to get folder_paths from threads table
    let mut stmt = conn
        .prepare(
            "SELECT DISTINCT folder_paths FROM threads
             WHERE folder_paths IS NOT NULL AND folder_paths != ''
             ORDER BY updated_at DESC
             LIMIT 10",
        )
        .ok()?;

    let paths: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .ok()?
        .filter_map(|r| r.ok())
        .collect();

    if paths.is_empty() {
        None
    } else {
        Some(paths)
    }
}

/// Find Zed's threads.db file.
fn locate_threads_db() -> Option<std::path::PathBuf> {
    let base = if cfg!(target_os = "windows") {
        dirs::data_local_dir().map(|d| d.join("Zed").join("threads").join("threads.db"))
    } else if cfg!(target_os = "macos") {
        dirs::data_dir().map(|d| d.join("Zed").join("threads").join("threads.db"))
    } else {
        dirs::data_dir().map(|d| d.join("zed").join("threads").join("threads.db"))
    };

    base.filter(|p| p.exists())
}

fn locate_db(cfg: &Config) -> Result<std::path::PathBuf> {
    if let Some(p) = &cfg.sources.zed_db {
        return Ok(p.clone());
    }

    // Zed uses a sharded DB directory; find the first shard
    let base = if cfg!(target_os = "windows") {
        dirs::data_dir().map(|d| d.join("Zed").join("db").join("0-stable"))
    } else if cfg!(target_os = "macos") {
        dirs::data_dir().map(|d| d.join("Zed").join("db").join("0-stable"))
    } else {
        dirs::data_dir().map(|d| d.join("zed").join("db").join("0-stable"))
    };

    if let Some(stable_dir) = base {
        if stable_dir.exists() {
            // Find the first numeric shard directory
            if let Ok(mut entries) = std::fs::read_dir(&stable_dir) {
                while let Some(Ok(entry)) = entries.next() {
                    let db_path = entry.path().join("db");
                    if db_path.exists() {
                        return Ok(db_path);
                    }
                }
            }
        }
    }

    Err(anyhow::anyhow!(
        "Zed database not found. Set sources.zed_db in config.toml."
    ))
}
