pub mod copilot;
pub mod opencode;
pub mod zed;

use anyhow::Result;
use rusqlite::Connection;
use std::path::Path;

use crate::config::Config;
use crate::db::{Database, UsageRecord};

/// Run all enabled source syncs and return total new records inserted.
pub fn sync_all(cfg: &Config, db: &Database) -> Result<usize> {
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
        if let Ok(n) = copilot::sync(cfg, db) {
            total += n;
        }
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
        let mut col_stmt = conn.prepare(&format!("PRAGMA table_info(\"{}\")", table))?;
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

            #[cfg(test)]
            mod tests {
                use super::*;

                #[test]
                fn test_normalise_provider_anthropic() {
                    assert_eq!(normalise_provider("Anthropic"), "anthropic");
                    assert_eq!(normalise_provider("claude-sonnet-4"), "anthropic");
                    assert_eq!(normalise_provider("CLAUDE"), "anthropic");
                }

                #[test]
                fn test_normalise_provider_openai() {
                    assert_eq!(normalise_provider("OpenAI"), "openai");
                    assert_eq!(normalise_provider("gpt-4o"), "openai");
                    assert_eq!(normalise_provider("o1"), "openai");
                    assert_eq!(normalise_provider("o1-mini"), "openai");
                    assert_eq!(normalise_provider("o3-mini"), "openai");
                    assert_eq!(normalise_provider("o4-mini"), "openai");
                }

                #[test]
                fn test_normalise_provider_no_false_positive_o1() {
                    // "solo1" should NOT match as openai
                    let result = normalise_provider("solo1-model");
                    assert_ne!(result, "openai");
                }

                #[test]
                fn test_normalise_provider_google() {
                    assert_eq!(normalise_provider("Google"), "google");
                    assert_eq!(normalise_provider("gemini-1.5-pro"), "google");
                }

                #[test]
                fn test_normalise_provider_others() {
                    assert_eq!(normalise_provider("ollama"), "ollama");
                    assert_eq!(normalise_provider("Groq"), "groq");
                    assert_eq!(normalise_provider("deepseek-chat"), "deepseek");
                    assert_eq!(normalise_provider("mistral-large"), "mistral");
                }

                #[test]
                fn test_normalise_provider_passthrough() {
                    assert_eq!(
                        normalise_provider("some-custom-provider"),
                        "some-custom-provider"
                    );
                }

                #[test]
                fn test_record_builder() {
                    let builder = RecordBuilder { source: "test" };
                    let record = builder.build(
                        "anthropic",
                        "claude-3",
                        Some("MyProject".into()),
                        100,
                        200,
                        0.5,
                        "test:123",
                        "2025-01-01T00:00:00Z",
                    );
                    assert_eq!(record.source, "test");
                    assert_eq!(record.provider, "anthropic");
                    assert_eq!(record.model, "claude-3");
                    assert_eq!(record.project, Some("MyProject".to_string()));
                    assert_eq!(record.input_tokens, 100);
                    assert_eq!(record.output_tokens, 200);
                    assert_eq!(record.session_id, Some("test:123".to_string()));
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
    } else if r.contains("openai")
        || r.contains("gpt")
        || r == "o1"
        || r.starts_with("o1-")
        || r.starts_with("o3")
        || r.starts_with("o4")
    {
        "openai".into()
    } else if r.contains("google") || r.contains("gemini") {
        "google".into()
    } else if r.contains("ollama") {
        "ollama".into()
    } else if r.contains("groq") {
        "groq".into()
    } else if r.contains("deepseek") {
        "deepseek".into()
    } else if r.contains("mistral") {
        "mistral".into()
    } else {
        r
    }
}

/// A record builder that the sync adapters fill in.
pub struct RecordBuilder {
    pub source: &'static str,
}

impl RecordBuilder {
    #[allow(clippy::too_many_arguments)]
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
