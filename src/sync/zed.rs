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
//! This adapter is scaffolded and ready; fill in the SQL once you have
//! confirmed the schema with `oxtrack inspect`.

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

            for row in rows.filter_map(|r| r.ok()) {
                let (id, raw_provider, model, input, output, ts) = row;
                let provider = normalise_provider(&raw_provider);
                let cost = cfg.calc_cost(&model, input, output);
                records.push(builder.build(
                    provider,
                    &model,
                    None, // Zed doesn't expose cwd per-completion easily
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
