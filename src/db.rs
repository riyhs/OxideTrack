use anyhow::Result;
use chrono::{Duration, FixedOffset, Local, NaiveDate, Utc};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::Path;

// ─── Domain types ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageRecord {
    pub source: String,   // "opencode" | "zed"
    pub provider: String, // "anthropic" | "openai" | "google" | "ollama"
    pub model: String,
    pub project: Option<String>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub cost_usd: f64,
    pub session_id: Option<String>, // dedup key ("opencode:<msg_id>")
    pub source_session_id: Option<String>, // OpenCode session FK for grouping
    pub recorded_at: String,        // RFC 3339
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionMeta {
    pub session_id: String,
    pub parent_session_id: Option<String>,
    pub total_tokens: i64,
    pub additions: i64,
    pub deletions: i64,
    pub files_changed: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolUsage {
    pub session_id: String,
    pub tool_name: String,
    pub call_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModeTime {
    pub session_id: String,
    pub mode: String,
    pub duration_secs: i64,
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
    #[allow(dead_code)]
    pub cache_read_tokens: i64,
    #[allow(dead_code)]
    pub cache_write_tokens: i64,
    /// Total recorded cost (stored at sync time).
    pub cost_usd: f64,
    /// Cost for input tokens at the current pricing rate (computed in App::reload).
    pub input_cost_usd: f64,
    /// Cost for output tokens at the current pricing rate (computed in App::reload).
    pub output_cost_usd: f64,
    pub request_count: i64,
}

/// One row in the Sessions tab: one OpenCode session aggregated.
#[derive(Debug, Clone)]
pub struct SessionRow {
    pub source_session_id: String,
    pub project: Option<String>,
    pub primary_model: String,
    pub model_count: i64,
    pub total_tokens: i64,
    pub cost_usd: f64,
    pub duration_secs: i64,
    pub request_count: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub parent_session_id: String,
    pub additions: i64,
    pub deletions: i64,
    pub files_changed: i64,
    pub started_at: String,
}

/// One bucket in the hourly heatmap (hour 0–23).
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct HourlyBucket {
    pub hour: u8, // 0-23
    pub total_tokens: i64,
}

/// Raw record for CSV export.
#[derive(Debug, Clone)]
pub struct RawRecord {
    pub recorded_at: String,
    pub source: String,
    pub provider: String,
    pub model: String,
    pub project: Option<String>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub cost_usd: f64,
    pub source_session_id: Option<String>,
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
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
        let db = Database { conn };
        db.migrate()?;
        Ok(db)
    }

    fn migrate(&self) -> Result<()> {
        self.conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS usage_records (
                id                 INTEGER PRIMARY KEY AUTOINCREMENT,
                source             TEXT    NOT NULL,
                provider           TEXT    NOT NULL,
                model              TEXT    NOT NULL,
                project            TEXT,
                input_tokens       INTEGER NOT NULL DEFAULT 0,
                output_tokens      INTEGER NOT NULL DEFAULT 0,
                cache_read_tokens  INTEGER NOT NULL DEFAULT 0,
                cache_write_tokens INTEGER NOT NULL DEFAULT 0,
                cost_usd           REAL    NOT NULL DEFAULT 0.0,
                session_id         TEXT,
                source_session_id TEXT,
                recorded_at        TEXT    NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_recorded_at ON usage_records(recorded_at);
            CREATE INDEX IF NOT EXISTS idx_source      ON usage_records(source);
            CREATE INDEX IF NOT EXISTS idx_project     ON usage_records(project);
            CREATE INDEX IF NOT EXISTS idx_source_session ON usage_records(source_session_id);

            -- Prevent duplicate imports of the same message
            CREATE UNIQUE INDEX IF NOT EXISTS idx_dedup
                ON usage_records(source, session_id)
                WHERE session_id IS NOT NULL;

            CREATE TABLE IF NOT EXISTS sync_state (
                source    TEXT PRIMARY KEY,
                last_sync TEXT NOT NULL
            );

            -- Session metadata for parent tracking and code diffs
            CREATE TABLE IF NOT EXISTS session_metas (
                session_id            TEXT PRIMARY KEY,
                parent_session_id    TEXT,
                total_tokens     INTEGER NOT NULL DEFAULT 0,
                additions      INTEGER NOT NULL DEFAULT 0,
                deletions     INTEGER NOT NULL DEFAULT 0,
                files_changed INTEGER NOT NULL DEFAULT 0
            );

            -- Tool usage per session (from part table)
            CREATE TABLE IF NOT EXISTS tool_usage_logs (
                session_id TEXT NOT NULL,
                tool_name TEXT NOT NULL,
                call_count INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (session_id, tool_name)
            );

            -- Agent mode time per session (built vs chat vs read vs etc)
            CREATE TABLE IF NOT EXISTS mode_times (
                session_id TEXT NOT NULL,
                mode TEXT NOT NULL,
                duration_secs INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (session_id, mode)
            );
        ",
        )?;

        // Idempotent column additions (ALTER TABLE ADD COLUMN IF NOT EXISTS not supported in SQLite).
        self.add_column_if_not_exists(
            "usage_records",
            "cache_read_tokens",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        self.add_column_if_not_exists(
            "usage_records",
            "cache_write_tokens",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        self.add_column_if_not_exists("usage_records", "source_session_id", "TEXT")?;

        Ok(())
    }

    /// Add a column to a table only if it doesn't already exist.
    /// SQLite does not support `ALTER TABLE ADD COLUMN IF NOT EXISTS`; we
    /// detect the "duplicate column name" error and treat it as success.
    fn add_column_if_not_exists(&self, table: &str, column: &str, def: &str) -> Result<()> {
        let sql = format!("ALTER TABLE {} ADD COLUMN {} {}", table, column, def);
        match self.conn.execute_batch(&sql) {
            Ok(_) => Ok(()),
            Err(e) => {
                let msg = e.to_string().to_lowercase();
                if msg.contains("duplicate column name") {
                    Ok(()) // already exists — fine
                } else {
                    Err(e.into())
                }
            }
        }
    }

    // ─── Writes ───────────────────────────────────────────────────────────────

    /// Inserts records, skipping any that already exist (by session_id uniqueness).
    /// Returns how many were actually inserted.
    /// Uses a transaction for performance (avoids per-row auto-commit).
    /// Automatically rolls back on error.
    pub fn insert_records(&self, records: &[UsageRecord]) -> Result<usize> {
        if records.is_empty() {
            return Ok(0);
        }
        self.conn.execute_batch("BEGIN")?;
        let result = self.insert_records_inner(records);
        match &result {
            Ok(_) => self.conn.execute_batch("COMMIT")?,
            Err(_) => {
                let _ = self.conn.execute_batch("ROLLBACK");
            }
        }
        result
    }

    fn insert_records_inner(&self, records: &[UsageRecord]) -> Result<usize> {
        let mut inserted = 0usize;
        for r in records {
            let n = self.conn.execute(
                "INSERT OR IGNORE INTO usage_records
                 (source, provider, model, project, input_tokens, output_tokens,
                  cache_read_tokens, cache_write_tokens,
                  cost_usd, session_id, source_session_id, recorded_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                params![
                    r.source,
                    r.provider,
                    r.model,
                    r.project,
                    r.input_tokens,
                    r.output_tokens,
                    r.cache_read_tokens,
                    r.cache_write_tokens,
                    r.cost_usd,
                    r.session_id,
                    r.source_session_id,
                    r.recorded_at,
                ],
            )?;
            inserted += n;
        }
        Ok(inserted)
    }

    /// Insert or update session metadata (parent tracking, code diffs).
    /// Uses INSERT OR REPLACE to upsert on session_id primary key.
    pub fn insert_session_metas(&self, metas: &[SessionMeta]) -> Result<usize> {
        let mut inserted = 0;
        for r in metas {
            self.conn.execute(
                "INSERT OR REPLACE INTO session_metas
                 (session_id, parent_session_id, total_tokens, additions, deletions, files_changed)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    r.session_id,
                    r.parent_session_id,
                    r.total_tokens,
                    r.additions,
                    r.deletions,
                    r.files_changed,
                ],
            )?;
            inserted += 1;
        }
        Ok(inserted)
    }

    /// Insert or update tool usage logs.
    /// Uses INSERT OR REPLACE to upsert on (session_id, tool_name) primary key.
    pub fn insert_tool_usage(&self, tools: &[ToolUsage]) -> Result<usize> {
        let mut inserted = 0;
        for t in tools {
            self.conn.execute(
                "INSERT OR REPLACE INTO tool_usage_logs
                 (session_id, tool_name, call_count)
                 VALUES (?1, ?2, ?3)",
                params![
                    t.session_id,
                    t.tool_name,
                    t.call_count,
                ],
            )?;
            inserted += 1;
        }
        Ok(inserted)
    }

    /// Insert or update mode time logs.
    pub fn insert_mode_times(&self, modes: &[ModeTime]) -> Result<usize> {
        let mut inserted = 0;
        for m in modes {
            self.conn.execute(
                "INSERT OR REPLACE INTO mode_times
                 (session_id, mode, duration_secs)
                 VALUES (?1, ?2, ?3)",
                params![
                    m.session_id,
                    m.mode,
                    m.duration_secs,
                ],
            )?;
            inserted += 1;
        }
        Ok(inserted)
    }

    /// Get tool usage breakdown for sessions within the time range.
    pub fn tool_usage_by_session(&self, days: i64) -> Result<Vec<(String, i64)>> {
        let since = Self::since(days);
        let mut stmt = self.conn.prepare(
            "SELECT session_id, SUM(call_count) as total_calls
             FROM tool_usage_logs
             WHERE session_id IN (
                 SELECT DISTINCT source_session_id FROM usage_records WHERE recorded_at >= ?1
             )
             GROUP BY session_id
             ORDER BY total_calls DESC",
        )?;
        let rows = stmt.query_map(params![since], |row| {
            Ok((row.get::<_, String>(0)?, row.get(1)?))
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// Recalculate costs for all records using the current pricing config.
    /// Returns how many records were updated.
    pub fn recalculate_costs(&self, cfg: &crate::config::Config) -> Result<usize> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, model, input_tokens, output_tokens FROM usage_records")?;
        let rows: Vec<(i64, String, i64, i64)> = stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .filter_map(|r| r.ok())
            .collect();

        self.conn.execute_batch("BEGIN")?;
        let result = (|| -> Result<usize> {
            let mut updated = 0usize;
            for (id, model, input, output) in &rows {
                let cost = cfg.calc_cost(model, *input, *output);
                let n = self.conn.execute(
                    "UPDATE usage_records SET cost_usd = ?1 WHERE id = ?2",
                    params![cost, id],
                )?;
                updated += n;
            }
            Ok(updated)
        })();
        match &result {
            Ok(_) => self.conn.execute_batch("COMMIT")?,
            Err(_) => {
                let _ = self.conn.execute_batch("ROLLBACK");
            }
        }
        result
    }

    /// Re-resolve project names for records that have NULL or 'Unknown' project
    /// but have a session_id we can use to look up the working directory from
    /// the source DB. This is called after config project mappings change.
    /// For records already in the DB, we update based on session_id prefix matching.
    #[allow(dead_code)]
    pub fn reindex_projects_from_source(
        &self,
        cfg: &crate::config::Config,
        source: &str,
        cwd_map: &[(String, String)], // (session_id, cwd)
    ) -> Result<usize> {
        self.conn.execute_batch("BEGIN")?;
        let result = (|| -> Result<usize> {
            let mut updated = 0usize;
            for (session_id, cwd) in cwd_map {
                if let Some(project) = cfg.resolve_project(cwd) {
                    let n = self.conn.execute(
                        "UPDATE usage_records SET project = ?1
                         WHERE session_id = ?2 AND source = ?3
                         AND (project IS NULL OR project = '')",
                        params![project, session_id, source],
                    )?;
                    updated += n;
                }
            }
            Ok(updated)
        })();
        match &result {
            Ok(_) => self.conn.execute_batch("COMMIT")?,
            Err(_) => {
                let _ = self.conn.execute_batch("ROLLBACK");
            }
        }
        result
    }

    /// Delete all records for a given source (e.g. "copilot").
    /// Used when a source provides aggregated data that must be re-imported
    /// from scratch rather than incrementally.
    /// Returns how many records were deleted.
    #[allow(dead_code)]
    pub fn delete_source_records(&self, source: &str) -> Result<usize> {
        let deleted = self.conn.execute(
            "DELETE FROM usage_records WHERE source = ?1",
            params![source],
        )?;
        Ok(deleted)
    }

    /// Delete ALL usage records and sync state, so the next sync re-imports
    /// everything fresh. Returns the number of usage records deleted.
    pub fn reset_records(&self) -> Result<usize> {
        self.conn.execute_batch("BEGIN")?;
        let result = (|| -> Result<usize> {
            let deleted = self.conn.execute("DELETE FROM usage_records", [])?;
            self.conn.execute("DELETE FROM sync_state", [])?;
            Ok(deleted)
        })();
        match &result {
            Ok(_) => self.conn.execute_batch("COMMIT")?,
            Err(_) => {
                let _ = self.conn.execute_batch("ROLLBACK");
            }
        }
        result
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
        self.conn
            .query_row(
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
            )
            .map_err(Into::into)
    }

    pub fn by_model(&self, days: i64) -> Result<Vec<ModelRow>> {
        let since = Self::since(days);
        let mut stmt = self.conn.prepare(
            "SELECT model, provider,
                SUM(input_tokens + output_tokens),
                SUM(input_tokens),
                SUM(output_tokens),
                SUM(cache_read_tokens),
                SUM(cache_write_tokens),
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
                cache_read_tokens: row.get(5)?,
                cache_write_tokens: row.get(6)?,
                cost_usd: row.get(7)?,
                input_cost_usd: 0.0,  // populated by App::reload()
                output_cost_usd: 0.0, // populated by App::reload()
                request_count: row.get(8)?,
            })
        })?;
        Ok(rows
            .filter_map(|r| match r {
                Ok(row) => Some(row),
                Err(e) => {
                    eprintln!("warn: skipped malformed model row: {}", e);
                    None
                }
            })
            .collect())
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
        Ok(rows
            .filter_map(|r| match r {
                Ok(row) => Some(row),
                Err(e) => {
                    eprintln!("warn: skipped malformed provider row: {}", e);
                    None
                }
            })
            .collect())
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
        Ok(rows
            .filter_map(|r| match r {
                Ok(row) => Some(row),
                Err(e) => {
                    eprintln!("warn: skipped malformed project row: {}", e);
                    None
                }
            })
            .collect())
    }

    pub fn daily_usage(&self, days: i64, tz_offset_hours: Option<i32>) -> Result<Vec<DailyUsage>> {
        let since = Self::since(days);

        // Build timezone modifier for SQLite
        // recorded_at is stored as UTC RFC3339, we need to convert to display timezone
        let tz_modifier = match tz_offset_hours {
            None => "'localtime'".to_string(), // Use system local time
            Some(0) => String::new(),          // UTC - no offset needed
            Some(h) if h > 0 => format!("'+{} hours'", h),
            Some(h) => format!("'{} hours'", h), // negative
        };

        let sql = if tz_modifier.is_empty() {
            "SELECT date(recorded_at) as day,
                SUM(input_tokens + output_tokens),
                SUM(cost_usd)
             FROM usage_records
             WHERE recorded_at >= ?1
             GROUP BY day
             ORDER BY day ASC"
                .to_string()
        } else {
            format!(
                "SELECT date(recorded_at, {}) as day,
                SUM(input_tokens + output_tokens),
                SUM(cost_usd)
             FROM usage_records
             WHERE recorded_at >= ?1
             GROUP BY day
             ORDER BY day ASC",
                tz_modifier
            )
        };

        let mut stmt = self.conn.prepare(&sql)?;
        let found: std::collections::HashMap<String, (i64, f64)> = stmt
            .query_map(params![since], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, f64>(2)?,
                ))
            })?
            .filter_map(|r| match r {
                Ok((date, tokens, cost)) => Some((date, (tokens, cost))),
                Err(e) => {
                    eprintln!("warn: skipped malformed daily row: {}", e);
                    None
                }
            })
            .collect();

        // Pre-fill every day in the range so that n_bars == days and
        // the sparkline bars span the full chart width proportionally.
        // Use the configured timezone to determine "today"
        let today_display = if let Some(offset_hours) = tz_offset_hours {
            let now_utc = Utc::now();
            let offset = FixedOffset::east_opt(offset_hours * 3600).unwrap();
            now_utc.with_timezone(&offset).date_naive()
        } else {
            Local::now().date_naive()
        };

        let mut result = Vec::with_capacity(days as usize);
        for offset in (0..days).rev() {
            let date: NaiveDate = today_display - Duration::days(offset);
            let key = date.format("%Y-%m-%d").to_string();
            let (total_tokens, cost_usd) = found.get(&key).copied().unwrap_or((0, 0.0));
            result.push(DailyUsage {
                date: key,
                total_tokens,
                cost_usd,
            });
        }
        Ok(result)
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
        Ok(rows
            .filter_map(|r| match r {
                Ok(row) => Some(row),
                Err(e) => {
                    eprintln!("warn: skipped malformed source row: {}", e);
                    None
                }
            })
            .collect())
    }

    /// Aggregate sessions by `source_session_id`.
    /// `duration_secs` is the span between the earliest and latest message in
    /// the session.  We strip the UTC offset before passing to SQLite's
    /// `strftime` because SQLite cannot parse the `+00:00` suffix produced by
    /// `chrono::Utc::now().to_rfc3339()`.
    pub fn by_session(&self, days: i64) -> Result<Vec<SessionRow>> {
        let since = Self::since(days);
        let mut stmt = self.conn.prepare(
            "SELECT
                r.source_session_id,
                COALESCE(r.project, 'Unknown') AS project,
                (SELECT r2.model FROM usage_records r2
                 WHERE r2.source_session_id = r.source_session_id
                 GROUP BY r2.model
                 ORDER BY SUM(r2.input_tokens + r2.output_tokens) DESC
                 LIMIT 1) AS primary_model,
                COUNT(DISTINCT r.model) AS model_count,
                SUM(r.input_tokens + r.output_tokens) AS total_tokens,
                SUM(r.cost_usd) AS cost_usd,
                CAST(
                    COALESCE(
                        strftime('%s', substr(MAX(r.recorded_at), 1, 19))
                        - strftime('%s', substr(MIN(r.recorded_at), 1, 19)),
                        0
                    ) AS INTEGER
                ) AS duration_secs,
                COUNT(*) AS request_count,
                SUM(r.cache_read_tokens) AS cache_read,
                SUM(r.cache_write_tokens) AS cache_write,
                COALESCE(m.parent_session_id, '') AS parent_session_id,
                COALESCE(m.additions, 0) AS additions,
                COALESCE(m.deletions, 0) AS deletions,
                COALESCE(m.files_changed, 0) AS files_changed,
                MIN(r.recorded_at) AS started_at
             FROM usage_records r
             LEFT JOIN session_metas m ON m.session_id = r.source_session_id
             WHERE r.recorded_at >= ?1
               AND r.source_session_id IS NOT NULL
             GROUP BY r.source_session_id
             ORDER BY started_at DESC",
        )?;
        let rows = stmt.query_map(params![since], |row| {
            Ok(SessionRow {
                source_session_id: row.get(0)?,
                project: row.get(1)?,
                primary_model: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                model_count: row.get(3)?,
                total_tokens: row.get(4)?,
                cost_usd: row.get(5)?,
                duration_secs: row.get(6)?,
                request_count: row.get(7)?,
                cache_read_tokens: row.get(8)?,
                cache_write_tokens: row.get(9)?,
                parent_session_id: row.get::<_, Option<String>>(10)?.unwrap_or_default(),
                additions: row.get(11)?,
                deletions: row.get(12)?,
                files_changed: row.get(13)?,
                started_at: row.get(14)?,
            })
        })?;
        Ok(rows
            .filter_map(|r| match r {
                Ok(row) => Some(row),
                Err(e) => {
                    eprintln!("warn: skipped malformed session row: {}", e);
                    None
                }
            })
            .collect())
    }

    /// Aggregate total tokens by hour-of-day (0–23) for the given period.
    /// Returns a vec of 24 entries (one per hour), even if some hours are zero.
    pub fn hourly_usage(
        &self,
        days: i64,
        tz_offset_hours: Option<i32>,
    ) -> Result<Vec<HourlyBucket>> {
        let since = Self::since(days);

        // Build timezone modifier for SQLite
        let tz_modifier = match tz_offset_hours {
            None => "'localtime'".to_string(),
            Some(0) => String::new(),
            Some(h) if h > 0 => format!("'+{} hours'", h),
            Some(h) => format!("'{} hours'", h),
        };

        let sql = if tz_modifier.is_empty() {
            "SELECT CAST(strftime('%H', recorded_at) AS INTEGER) AS hour,
                SUM(input_tokens + output_tokens)
             FROM usage_records
             WHERE recorded_at >= ?1
             GROUP BY hour
             ORDER BY hour ASC"
                .to_string()
        } else {
            format!(
                "SELECT CAST(strftime('%H', recorded_at, {}) AS INTEGER) AS hour,
                SUM(input_tokens + output_tokens)
             FROM usage_records
             WHERE recorded_at >= ?1
             GROUP BY hour
             ORDER BY hour ASC",
                tz_modifier
            )
        };

        let mut stmt = self.conn.prepare(&sql)?;
        let found: Vec<(u8, i64)> = stmt
            .query_map(params![since], |row| {
                Ok((row.get::<_, i64>(0)? as u8, row.get(1)?))
            })?
            .filter_map(|r| r.ok())
            .collect();

        // Build a full 24-slot array, defaulting missing hours to 0.
        let mut buckets: Vec<HourlyBucket> = (0u8..24)
            .map(|h| HourlyBucket {
                hour: h,
                total_tokens: 0,
            })
            .collect();
        for (h, tokens) in found {
            if (h as usize) < 24 {
                buckets[h as usize].total_tokens = tokens;
            }
        }
        Ok(buckets)
    }

    /// Fetch raw records for CSV export, ordered by `recorded_at`.
    pub fn raw_for_csv(&self, days: i64) -> Result<Vec<RawRecord>> {
        let since = Self::since(days);
        let mut stmt = self.conn.prepare(
            "SELECT recorded_at, source, provider, model, project,
                input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
                cost_usd, source_session_id
             FROM usage_records
             WHERE recorded_at >= ?1
             ORDER BY recorded_at ASC",
        )?;
        let rows = stmt.query_map(params![since], |row| {
            Ok(RawRecord {
                recorded_at: row.get(0)?,
                source: row.get(1)?,
                provider: row.get(2)?,
                model: row.get(3)?,
                project: row.get(4)?,
                input_tokens: row.get(5)?,
                output_tokens: row.get(6)?,
                cache_read_tokens: row.get(7)?,
                cache_write_tokens: row.get(8)?,
                cost_usd: row.get(9)?,
                source_session_id: row.get(10)?,
            })
        })?;
        Ok(rows
            .filter_map(|r| match r {
                Ok(row) => Some(row),
                Err(e) => {
                    eprintln!("warn: skipped malformed raw row: {}", e);
                    None
                }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_db() -> Database {
        let conn = Connection::open_in_memory().expect("in-memory SQLite");
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")
            .unwrap();
        let db = Database { conn };
        db.migrate().unwrap();
        db
    }

    fn sample_record(session_id: &str, model: &str, input: i64, output: i64) -> UsageRecord {
        UsageRecord {
            source: "test".to_string(),
            provider: "anthropic".to_string(),
            model: model.to_string(),
            project: Some("TestProject".to_string()),
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            cost_usd: 0.05,
            session_id: Some(session_id.to_string()),
            source_session_id: None,
            recorded_at: chrono::Utc::now().to_rfc3339(),
        }
    }

    #[test]
    fn test_insert_and_query() {
        let db = test_db();
        let records = vec![
            sample_record("s1", "claude-sonnet-4", 100, 200),
            sample_record("s2", "gpt-4o", 300, 400),
        ];
        let inserted = db.insert_records(&records).unwrap();
        assert_eq!(inserted, 2);

        let summary = db.summary(365).unwrap();
        assert_eq!(summary.request_count, 2);
        assert_eq!(summary.total_tokens, 1000); // 100+200+300+400
    }

    #[test]
    fn test_dedup_by_session_id() {
        let db = test_db();
        let record = sample_record("same-id", "claude-sonnet-4", 100, 200);
        let inserted1 = db.insert_records(std::slice::from_ref(&record)).unwrap();
        let inserted2 = db.insert_records(std::slice::from_ref(&record)).unwrap();
        assert_eq!(inserted1, 1);
        assert_eq!(inserted2, 0); // duplicate skipped
    }

    #[test]
    fn test_insert_empty_slice() {
        let db = test_db();
        let inserted = db.insert_records(&[]).unwrap();
        assert_eq!(inserted, 0);
    }

    #[test]
    fn test_by_model_grouping() {
        let db = test_db();
        let records = vec![
            sample_record("s1", "claude-sonnet-4", 100, 200),
            sample_record("s2", "claude-sonnet-4", 300, 400),
            sample_record("s3", "gpt-4o", 50, 50),
        ];
        db.insert_records(&records).unwrap();

        let models = db.by_model(365).unwrap();
        assert_eq!(models.len(), 2);
        // First should be claude-sonnet-4 (higher total)
        assert_eq!(models[0].model, "claude-sonnet-4");
        assert_eq!(models[0].total_tokens, 1000);
        assert_eq!(models[0].request_count, 2);
    }

    #[test]
    fn test_sync_state() {
        let db = test_db();
        assert!(db.get_last_sync("test").unwrap().is_none());
        db.update_sync_state("test").unwrap();
        let sync = db.get_last_sync("test").unwrap();
        assert!(sync.is_some());
    }

    #[test]
    fn test_daily_usage() {
        let db = test_db();
        let records = vec![sample_record("s1", "claude-sonnet-4", 100, 200)];
        db.insert_records(&records).unwrap();
        let daily = db.daily_usage(365, None).unwrap();
        // Pre-fill ensures exactly `days` entries; today's record is the last one.
        assert_eq!(daily.len(), 365);
        assert_eq!(daily.last().unwrap().total_tokens, 300);
    }

    #[test]
    fn test_recalculate_costs() {
        let db = test_db();
        // Insert with zero cost
        let mut record = sample_record("s1", "gpt-4o", 1_000_000, 500_000);
        record.cost_usd = 0.0;
        db.insert_records(&[record]).unwrap();

        let mut cfg = crate::config::Config::default();
        cfg.add_price_override("gpt-4o".into(), 2.5, 10.0);
        let updated = db.recalculate_costs(&cfg).unwrap();
        assert_eq!(updated, 1);

        // Verify the cost was updated (gpt-4o: 2.5 input + 10.0 output per 1M)
        let summary = db.summary(365).unwrap();
        assert!((summary.cost_usd - 7.5).abs() < 0.01); // 2.5 + 5.0
    }
}
