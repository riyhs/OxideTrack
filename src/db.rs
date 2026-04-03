use anyhow::Result;
use chrono::{Duration, Utc};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

// ─── Domain types ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageRecord {
    pub source: String,      // "opencode" | "zed" | "copilot"
    pub provider: String,    // "anthropic" | "openai" | "google" | "ollama"
    pub model: String,
    pub project: Option<String>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_usd: f64,
    pub session_id: Option<String>, // dedup key from source
    pub recorded_at: String,        // RFC 3339
}

#[derive(Debug, Clone, Default)]
pub struct UsageSummary {
    pub total_tokens: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_usd: f64,
    pub request_count: i64,
}

#[derive(Debug, Clone)]
pub struct ModelRow {
    pub model: String,
    pub provider: String,
    pub total_tokens: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_usd: f64,
    pub request_count: i64,
}

#[derive(Debug, Clone)]
pub struct ProviderRow {
    pub provider: String,
    pub total_tokens: i64,
    pub cost_usd: f64,
    pub request_count: i64,
}

#[derive(Debug, Clone)]
pub struct ProjectRow {
    pub project: String,
    pub total_tokens: i64,
    pub cost_usd: f64,
    pub request_count: i64,
}

#[derive(Debug, Clone)]
pub struct SourceRow {
    pub source: String,
    pub total_tokens: i64,
    pub cost_usd: f64,
}

#[derive(Debug, Clone)]
pub struct DailyUsage {
    pub date: String, // "YYYY-MM-DD"
    pub total_tokens: i64,
    pub cost_usd: f64,
}

// ─── Database ─────────────────────────────────────────────────────────────────

pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn open(path: &PathBuf) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
        let db = Database { conn };
        db.migrate()?;
        Ok(db)
    }

    fn migrate(&self) -> Result<()> {
        self.conn.execute_batch("
            CREATE TABLE IF NOT EXISTS usage_records (
                id           INTEGER PRIMARY KEY AUTOINCREMENT,
                source       TEXT    NOT NULL,
                provider     TEXT    NOT NULL,
                model        TEXT    NOT NULL,
                project      TEXT,
                input_tokens  INTEGER NOT NULL DEFAULT 0,
                output_tokens INTEGER NOT NULL DEFAULT 0,
                cost_usd     REAL    NOT NULL DEFAULT 0.0,
                session_id   TEXT,
                recorded_at  TEXT    NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_recorded_at ON usage_records(recorded_at);
            CREATE INDEX IF NOT EXISTS idx_source      ON usage_records(source);
            CREATE INDEX IF NOT EXISTS idx_project     ON usage_records(project);

            -- Prevent duplicate imports of the same message
            CREATE UNIQUE INDEX IF NOT EXISTS idx_dedup
                ON usage_records(source, session_id)
                WHERE session_id IS NOT NULL;

            CREATE TABLE IF NOT EXISTS sync_state (
                source    TEXT PRIMARY KEY,
                last_sync TEXT NOT NULL
            );
        ")?;
        Ok(())
    }

    // ─── Writes ───────────────────────────────────────────────────────────────

    /// Inserts records, skipping any that already exist (by session_id uniqueness).
    /// Returns how many were actually inserted.
    pub fn insert_records(&self, records: &[UsageRecord]) -> Result<usize> {
        let mut inserted = 0usize;
        for r in records {
            let n = self.conn.execute(
                "INSERT OR IGNORE INTO usage_records
                 (source, provider, model, project, input_tokens, output_tokens,
                  cost_usd, session_id, recorded_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![
                    r.source,
                    r.provider,
                    r.model,
                    r.project,
                    r.input_tokens,
                    r.output_tokens,
                    r.cost_usd,
                    r.session_id,
                    r.recorded_at,
                ],
            )?;
            inserted += n;
        }
        Ok(inserted)
    }

    pub fn update_sync_state(&self, source: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO sync_state (source, last_sync) VALUES (?1, ?2)",
            params![source, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn get_last_sync(&self, source: &str) -> Result<Option<String>> {
        match self.conn.query_row(
            "SELECT last_sync FROM sync_state WHERE source = ?1",
            params![source],
            |row| row.get(0),
        ) {
            Ok(s) => Ok(Some(s)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    // ─── Reads ────────────────────────────────────────────────────────────────

    fn since(days: i64) -> String {
        (Utc::now() - Duration::days(days)).to_rfc3339()
    }

    pub fn summary(&self, days: i64) -> Result<UsageSummary> {
        let since = Self::since(days);
        self.conn.query_row(
            "SELECT
                COALESCE(SUM(input_tokens + output_tokens), 0),
                COALESCE(SUM(input_tokens), 0),
                COALESCE(SUM(output_tokens), 0),
                COALESCE(SUM(cost_usd), 0.0),
                COUNT(*)
             FROM usage_records WHERE recorded_at >= ?1",
            params![since],
            |row| {
                Ok(UsageSummary {
                    total_tokens: row.get(0)?,
                    input_tokens: row.get(1)?,
                    output_tokens: row.get(2)?,
                    cost_usd: row.get(3)?,
                    request_count: row.get(4)?,
                })
            },
        ).map_err(Into::into)
    }

    pub fn by_model(&self, days: i64) -> Result<Vec<ModelRow>> {
        let since = Self::since(days);
        let mut stmt = self.conn.prepare(
            "SELECT model, provider,
                SUM(input_tokens + output_tokens),
                SUM(input_tokens),
                SUM(output_tokens),
                SUM(cost_usd),
                COUNT(*)
             FROM usage_records
             WHERE recorded_at >= ?1
             GROUP BY model, provider
             ORDER BY SUM(input_tokens + output_tokens) DESC",
        )?;
        let rows = stmt.query_map(params![since], |row| {
            Ok(ModelRow {
                model: row.get(0)?,
                provider: row.get(1)?,
                total_tokens: row.get(2)?,
                input_tokens: row.get(3)?,
                output_tokens: row.get(4)?,
                cost_usd: row.get(5)?,
                request_count: row.get(6)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn by_provider(&self, days: i64) -> Result<Vec<ProviderRow>> {
        let since = Self::since(days);
        let mut stmt = self.conn.prepare(
            "SELECT provider,
                SUM(input_tokens + output_tokens),
                SUM(cost_usd),
                COUNT(*)
             FROM usage_records
             WHERE recorded_at >= ?1
             GROUP BY provider
             ORDER BY SUM(input_tokens + output_tokens) DESC",
        )?;
        let rows = stmt.query_map(params![since], |row| {
            Ok(ProviderRow {
                provider: row.get(0)?,
                total_tokens: row.get(1)?,
                cost_usd: row.get(2)?,
                request_count: row.get(3)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn by_project(&self, days: i64) -> Result<Vec<ProjectRow>> {
        let since = Self::since(days);
        let mut stmt = self.conn.prepare(
            "SELECT COALESCE(project, 'Unknown') as proj,
                SUM(input_tokens + output_tokens),
                SUM(cost_usd),
                COUNT(*)
             FROM usage_records
             WHERE recorded_at >= ?1
             GROUP BY proj
             ORDER BY SUM(input_tokens + output_tokens) DESC",
        )?;
        let rows = stmt.query_map(params![since], |row| {
            Ok(ProjectRow {
                project: row.get(0)?,
                total_tokens: row.get(1)?,
                cost_usd: row.get(2)?,
                request_count: row.get(3)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn daily_usage(&self, days: i64) -> Result<Vec<DailyUsage>> {
        let since = Self::since(days);
        let mut stmt = self.conn.prepare(
            "SELECT date(recorded_at) as day,
                SUM(input_tokens + output_tokens),
                SUM(cost_usd)
             FROM usage_records
             WHERE recorded_at >= ?1
             GROUP BY day
             ORDER BY day ASC",
        )?;
        let rows = stmt.query_map(params![since], |row| {
            Ok(DailyUsage {
                date: row.get(0)?,
                total_tokens: row.get(1)?,
                cost_usd: row.get(2)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn by_source(&self, days: i64) -> Result<Vec<SourceRow>> {
        let since = Self::since(days);
        let mut stmt = self.conn.prepare(
            "SELECT source,
                SUM(input_tokens + output_tokens),
                SUM(cost_usd)
             FROM usage_records
             WHERE recorded_at >= ?1
             GROUP BY source
             ORDER BY SUM(input_tokens + output_tokens) DESC",
        )?;
        let rows = stmt.query_map(params![since], |row| {
            Ok(SourceRow {
                source: row.get(0)?,
                total_tokens: row.get(1)?,
                cost_usd: row.get(2)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }
}
