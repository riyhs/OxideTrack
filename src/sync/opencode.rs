//! OpenCode sync adapter.
//!
//! OpenCode stores sessions in a SQLite database (Drizzle ORM).  Run
//! `oxtrack inspect <path>` to discover the exact schema on your installation.
//!
//! Expected DB location (Windows): ~\.local\share\opencode\opencode.db
//! Expected DB location (Linux):   ~/.local/share/opencode/opencode.db
//!
//! Current schema (OpenCode ≥ 2026, Drizzle ORM):
//!
//!   message
//!     id            TEXT  PK
//!     session_id    TEXT  FK → session.id
//!     time_created  INTEGER   Unix milliseconds
//!     time_updated  INTEGER   Unix milliseconds
//!     data          TEXT      JSON blob containing:
//!       $.role        "user" | "assistant"
//!       $.modelID     model id, e.g. "claude-sonnet-4-5-20251001"
//!       $.providerID  e.g. "anthropic", "openai"
//!       $.tokens.input   input token count
//!       $.tokens.output  output token count
//!       $.path.cwd       working directory (assistant messages)
//!
//!   session
//!     id         TEXT  PK
//!     directory  TEXT        working directory
//!
//! A fallback query for older flat-column schemas is attempted if the Drizzle
//! query fails.  If your schema still differs, edit the SQL below or re-run
//! `oxtrack inspect <path>` to see the actual layout.

use anyhow::{Context, Result};
use chrono::DateTime;
use rusqlite::{params, Connection};
use std::collections::HashMap;

use super::{normalise_provider, RecordBuilder};
use crate::config::Config;
use crate::db::{Database, ModeTime, SessionMeta, ToolUsage};

pub fn sync(cfg: &Config, db: &Database) -> Result<usize> {
    let src_path = locate_db(cfg)?;
    let src = Connection::open(&src_path)
        .with_context(|| format!("Cannot open {}", src_path.display()))?;

    let last_sync = db.get_last_sync("opencode")?.unwrap_or_default();

    // ── Try the "standard" schema first ───────────────────────────────────────
    let (records, metas, tool_usage, mode_times) = match read_standard_schema(&src, &last_sync, cfg) {
        Ok(r) => r,
        Err(e) => {
            // Fallback: try alternate column names seen in some builds
            match read_alternate_schema(&src, &last_sync, cfg) {
                Ok(r) => r,
                Err(e2) => {
                    return Err(anyhow::anyhow!(
                        "Could not read OpenCode schema.\n  \
                         Primary error: {:#}\n  \
                         Alternate error: {:#}\n  \
                         Run `oxtrack inspect {}` to see the actual schema.",
                        e,
                        e2,
                        src_path.display()
                    ));
                }
            }
        }
    };

    let inserted = db.insert_records(&records)?;
    db.insert_session_metas(&metas)?;
    if !tool_usage.is_empty() {
        db.insert_tool_usage(&tool_usage)?;
    }
    if !mode_times.is_empty() {
        db.insert_mode_times(&mode_times)?;
    }
    db.update_sync_state("opencode")?;
    Ok(inserted)
}

fn locate_db(cfg: &Config) -> Result<std::path::PathBuf> {
    if let Some(p) = &cfg.sources.opencode_db {
        return Ok(p.clone());
    }

    let candidates = [
        // Windows
        dirs::data_dir().map(|d| d.join("opencode").join("opencode.db")),
        // Linux / macOS
        dirs::home_dir().map(|h| {
            h.join(".local")
                .join("share")
                .join("opencode")
                .join("opencode.db")
        }),
        // fallback: current dir
        Some(std::path::PathBuf::from("opencode.db")),
    ];

    for c in candidates.into_iter().flatten() {
        if c.exists() {
            return Ok(c);
        }
    }

    Err(anyhow::anyhow!(
        "OpenCode database not found. Set sources.opencode_db in config.toml \
         or run `oxtrack inspect <path>` to inspect manually."
    ))
}

// ── Drizzle schema (OpenCode ≥ 2026) ──────────────────────────────────────────

fn read_standard_schema(
    conn: &Connection,
    since: &str,
    cfg: &Config,
) -> Result<(Vec<crate::db::UsageRecord>, Vec<SessionMeta>, Vec<ToolUsage>, Vec<ModeTime>)> {
    let builder = RecordBuilder { source: "opencode" };

    // Convert RFC 3339 last_sync to Unix ms for integer comparison.
    // If empty or unparseable, default to 0 (import everything).
    let since_ms: i64 = if since.is_empty() {
        0
    } else {
        DateTime::parse_from_rfc3339(since)
            .map(|dt| dt.timestamp_millis())
            .unwrap_or(0)
    };

let mut stmt = conn.prepare(
        "SELECT
             m.id,
             m.session_id,
             json_extract(m.data, '$.modelID')                       AS model,
             json_extract(m.data, '$.providerID')                    AS provider_id,
             COALESCE(json_extract(m.data, '$.tokens.input'), 0)     AS input_tokens,
             COALESCE(json_extract(m.data, '$.tokens.output'), 0)    AS output_tokens,
             COALESCE(json_extract(m.data, '$.tokens.cacheRead'), 0) AS cache_read,
             COALESCE(json_extract(m.data, '$.tokens.cacheWrite'), 0) AS cache_write,
             COALESCE(json_extract(m.data, '$.tokens.total'), 0)    AS total_tokens,
             COALESCE(json_extract(m.data, '$.mode'), 'unknown')    AS mode,
             COALESCE(json_extract(m.data, '$.time.completed'), 0) - COALESCE(json_extract(m.data, '$.time.created'), 0) AS duration_ms,
             m.time_created,
             COALESCE(json_extract(m.data, '$.path.cwd'), s.directory) AS cwd,
             s.parent_id,
             COALESCE(s.summary_additions, 0) AS additions,
             COALESCE(s.summary_deletions, 0) AS deletions,
             COALESCE(s.summary_files, 0) AS files_changed
           FROM message m
           LEFT JOIN session s ON s.id = m.session_id
           WHERE json_extract(m.data, '$.role') = 'assistant'
             AND (COALESCE(json_extract(m.data, '$.tokens.input'), 0) > 0
               OR COALESCE(json_extract(m.data, '$.tokens.output'), 0) > 0)
             AND m.time_created > ?1
           ORDER BY m.time_created ASC",
    )?;

    let rows = stmt.query_map(params![since_ms], |row| {
        Ok((
            row.get::<_, String>(0)?,         // message id
            row.get::<_, String>(1)?,         // session_id (FK)
            row.get::<_, Option<String>>(2)?, // model
            row.get::<_, Option<String>>(3)?, // provider_id
            row.get::<_, i64>(4)?,            // input_tokens
            row.get::<_, i64>(5)?,            // output_tokens
            row.get::<_, i64>(6)?,            // cache_read_tokens
            row.get::<_, i64>(7)?,            // cache_write_tokens
            row.get::<_, i64>(8)?,            // total_tokens
            row.get::<_, Option<String>>(9)?,  // mode
            row.get::<_, i64>(10)?,           // duration_ms
            row.get::<_, i64>(11)?,          // time_created (Unix ms)
            row.get::<_, Option<String>>(12)?, // cwd
            row.get::<_, Option<String>>(13)?, // parent_id
            row.get::<_, i64>(14)?,          // additions
            row.get::<_, i64>(15)?,          // deletions
            row.get::<_, i64>(16)?,          // files_changed
        ))
    })?;

    let mut records = Vec::new();
    let mut session_metas: HashMap<String, SessionMeta> = HashMap::new();
    let mut tool_counts: HashMap<String, HashMap<String, i64>> = HashMap::new();
    let mut mode_durations: HashMap<String, HashMap<String, i64>> = HashMap::new();

    // Also fetch tool calls from the part table
    let mut tool_stmt = conn.prepare(
        "SELECT session_id, json_extract(data, '$.tool') AS tool_name, COUNT(*) AS calls
         FROM part
         WHERE json_extract(data, '$.type') = 'tool'
           AND session_id IS NOT NULL
           AND time_created > ?1
         GROUP BY session_id, tool_name"
    )?;
    let tool_rows = tool_stmt.query_map(params![since_ms], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<String>>(1)?.unwrap_or_default(),
            row.get::<_, i64>(2)?,
        ))
    })?;
    for tr in tool_rows.filter_map(|r| r.ok()) {
        let (sid, tool, count) = tr;
        if !tool.is_empty() {
            tool_counts.entry(sid).or_default().insert(tool, count);
        }
    }

    for row in rows.filter_map(|r| r.ok()) {
        let (
            msg_id,
            session_id,
            model_opt,
            provider_opt,
            input,
            output,
            cache_read,
            cache_write,
            total_tokens,
            mode,
            duration_ms,
            time_ms,
            cwd,
            parent_id,
            additions,
            deletions,
            files_changed,
        ) = row;

        // Track mode time per session
        let mode_str = mode.unwrap_or_else(|| "unknown".to_string());
        if duration_ms > 0 {
            let duration_sec = duration_ms / 1000;
            mode_durations
                .entry(session_id.clone())
                .or_default()
                .insert(mode_str.clone(), duration_sec);
        }

        // Track session metadata (code diff summary) - accumulate per session
        let entry = session_metas.entry(session_id.clone()).or_insert(SessionMeta {
            session_id: session_id.clone(),
            parent_session_id: parent_id.clone(),
            total_tokens: 0,
            additions: 0,
            deletions: 0,
            files_changed: 0,
        });
        entry.total_tokens += total_tokens;
        entry.additions += additions;
        entry.deletions += deletions;
        entry.files_changed = entry.files_changed.max(files_changed);

        let model = model_opt.unwrap_or_default();
        let raw_provider = provider_opt.unwrap_or_default();

        let provider = if raw_provider.is_empty() {
            infer_provider_from_model(&model)
        } else {
            normalise_provider(&raw_provider)
        };

        let project = cwd.as_deref().and_then(|p| cfg.resolve_project(p));

        let cost = cfg.calc_cost(&model, input, output);

        // Convert Unix ms → RFC 3339 for storage in the aggregation DB
        let ts = DateTime::from_timestamp_millis(time_ms)
            .map(|dt| dt.to_rfc3339())
            .unwrap_or_default();

        let mut record = builder.build(
            provider,
            &model,
            project,
            input,
            output,
            cost,
            format!("opencode:{}", msg_id),
            &ts,
        );
        // Set fields not covered by RecordBuilder::build()
        record.source_session_id = Some(session_id);
        record.cache_read_tokens = cache_read;
        record.cache_write_tokens = cache_write;
        records.push(record);
    }

    let metas: Vec<SessionMeta> = session_metas.into_values().collect();

    // Convert tool_counts to ToolUsage vec
    let mut tool_usage: Vec<ToolUsage> = Vec::new();
    for (session_id, tools) in tool_counts {
        for (tool_name, call_count) in tools {
            tool_usage.push(ToolUsage {
                session_id: session_id.clone(),
                tool_name,
                call_count,
            });
        }
    }

    // Convert mode_durations to ModeTime vec
    let mut mode_times: Vec<ModeTime> = Vec::new();
    for (session_id, modes) in mode_durations {
        for (mode, duration) in modes {
            mode_times.push(ModeTime {
                session_id: session_id.clone(),
                mode,
                duration_secs: duration,
            });
        }
    }

    Ok((records, metas, tool_usage, mode_times))
}

// ── Flat-column fallback (older OpenCode builds) ──────────────────────────────

fn read_alternate_schema(
    conn: &Connection,
    since: &str,
    cfg: &Config,
) -> Result<(Vec<crate::db::UsageRecord>, Vec<SessionMeta>, Vec<ToolUsage>, Vec<ModeTime>)> {
    let builder = RecordBuilder { source: "opencode" };

    // Older builds stored columns directly on the message table
    let mut stmt = conn.prepare(
        "SELECT
             m.id,
             m.session_id,
             m.model,
             COALESCE(m.provider_id, ''),
             COALESCE(m.input_tokens, 0),
             COALESCE(m.output_tokens, 0),
             m.created_at,
             s.path
          FROM message m
         LEFT JOIN session s ON s.id = m.session_id
         WHERE m.role = 'assistant'
           AND (m.input_tokens > 0 OR m.output_tokens > 0)
           AND (m.created_at > ?1 OR ?1 = '')
         ORDER BY m.created_at ASC",
    )?;

    let rows = stmt.query_map(params![since], |row| {
        Ok((
            row.get::<_, String>(0)?,         // message id
            row.get::<_, String>(1)?,         // session_id (FK)
            row.get::<_, String>(2)?,         // model
            row.get::<_, String>(3)?,         // provider_id
            row.get::<_, i64>(4)?,            // input_tokens
            row.get::<_, i64>(5)?,            // output_tokens
            row.get::<_, String>(6)?,         // created_at
            row.get::<_, Option<String>>(7)?, // cwd / path
        ))
    })?;

    let mut records = Vec::new();
    for row in rows.filter_map(|r| r.ok()) {
        let (msg_id, session_id, model, raw_provider, input, output, ts, cwd) = row;

        let provider = if raw_provider.is_empty() {
            infer_provider_from_model(&model)
        } else {
            normalise_provider(&raw_provider)
        };

        let project = cwd.as_deref().and_then(|p| cfg.resolve_project(p));

        let cost = cfg.calc_cost(&model, input, output);

        let mut record = builder.build(
            provider,
            &model,
            project,
            input,
            output,
            cost,
            format!("opencode:{}", msg_id),
            &ts,
        );
        record.source_session_id = Some(session_id);
        records.push(record);
    }
    // No session metadata or tool usage available in alternate schema
    Ok((records, Vec::new(), Vec::new(), Vec::new()))
}

fn infer_provider_from_model(model: &str) -> String {
    normalise_provider(model)
}
