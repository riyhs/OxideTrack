//! VS Code Copilot Chat sync adapter.
//!
//! GitHub Copilot does NOT store token counts locally — billing happens server-side.
//! However, VS Code persists chat session JSON files that contain the full prompt
//! and response text. This adapter estimates token counts from text length using
//! the approximation: `tokens ≈ characters / 4`.
//!
//! Data locations:
//!   Windows: %APPDATA%\Code\User\workspaceStorage\<hash>\chatSessions\<uuid>.json
//!            %APPDATA%\Code\User\globalStorage\emptyWindowChatSessions\<uuid>.json
//!   Linux:   ~/.config/Code/User/workspaceStorage/<hash>/chatSessions/<uuid>.json
//!   macOS:   ~/Library/Application Support/Code/User/workspaceStorage/<hash>/chatSessions/<uuid>.json
//!
//! Each JSON file represents a single chat session with structure:
//!   { version, sessionId, requests: [ { requestId, message, modelId, timestamp, response, ... } ] }
//!
//! Token counts are estimated, NOT exact. Costs derived from estimates are approximate.

use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

use super::{normalise_provider, RecordBuilder};
use crate::config::Config;
use crate::db::Database;

/// Sync Copilot chat sessions from VS Code local storage.
pub fn sync(cfg: &Config, db: &Database) -> Result<usize> {
    let session_dirs = locate_session_dirs(cfg)?;
    if session_dirs.is_empty() {
        return Err(anyhow::anyhow!(
            "No Copilot chat session directories found. \
             Ensure VS Code with GitHub Copilot Chat is installed."
        ));
    }

    let last_sync = db.get_last_sync("copilot")?.unwrap_or_default();
    let last_sync_ms: i64 = if last_sync.is_empty() {
        0
    } else {
        chrono::DateTime::parse_from_rfc3339(&last_sync)
            .map(|dt| dt.timestamp_millis())
            .unwrap_or(0)
    };

    let builder = RecordBuilder { source: "copilot" };
    let mut all_records = Vec::new();

    for dir in &session_dirs {
        let workspace_name = infer_workspace_from_path(dir);
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.filter_map(|e| e.ok()) {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                match parse_session_file(
                    &path,
                    last_sync_ms,
                    cfg,
                    &builder,
                    workspace_name.as_deref(),
                ) {
                    Ok(records) => all_records.extend(records),
                    Err(_) => continue, // skip malformed files
                }
            }
        }
    }

    let inserted = db.insert_records(&all_records)?;
    db.update_sync_state("copilot")?;
    Ok(inserted)
}

// ── Session JSON structures ──────────────────────────────────────────────────

#[derive(Deserialize)]
struct ChatSession {
    #[serde(rename = "sessionId")]
    session_id: Option<String>,
    requests: Option<Vec<ChatRequest>>,
}

#[derive(Deserialize)]
struct ChatRequest {
    #[serde(rename = "requestId")]
    request_id: Option<String>,
    message: Option<ChatMessage>,
    #[serde(rename = "modelId")]
    model_id: Option<String>,
    timestamp: Option<i64>,
    response: Option<Vec<serde_json::Value>>,
    #[serde(rename = "isCanceled")]
    is_canceled: Option<bool>,
}

#[derive(Deserialize)]
struct ChatMessage {
    text: Option<String>,
}

// ── Parsing ──────────────────────────────────────────────────────────────────

fn parse_session_file(
    path: &Path,
    since_ms: i64,
    cfg: &Config,
    builder: &RecordBuilder,
    workspace_name: Option<&str>,
) -> Result<Vec<crate::db::UsageRecord>> {
    let content =
        std::fs::read_to_string(path).with_context(|| format!("Cannot read {}", path.display()))?;
    let session: ChatSession = serde_json::from_str(&content)
        .with_context(|| format!("Cannot parse {}", path.display()))?;

    let session_id = session.session_id.unwrap_or_default();
    let requests = session.requests.unwrap_or_default();
    let mut records = Vec::new();

    for req in &requests {
        // Skip cancelled requests
        if req.is_canceled.unwrap_or(false) {
            continue;
        }

        let timestamp = req.timestamp.unwrap_or(0);
        if timestamp <= since_ms {
            continue;
        }

        let model_raw = req.model_id.as_deref().unwrap_or("copilot-unknown");
        // Model IDs from Copilot are like "copilot/claude-sonnet-4" or "gpt-4o"
        let model = model_raw
            .strip_prefix("copilot/")
            .unwrap_or(model_raw)
            .to_string();

        let provider = infer_provider(&model);

        // Estimate input tokens from prompt text
        let input_text_len = req
            .message
            .as_ref()
            .and_then(|m| m.text.as_ref())
            .map(|t| t.len())
            .unwrap_or(0);
        let input_tokens = estimate_tokens(input_text_len);

        // Estimate output tokens from response text
        let output_text_len = req
            .response
            .as_ref()
            .map(|parts| {
                parts
                    .iter()
                    .map(|p| {
                        // Response parts can be { "value": "..." } objects or strings
                        p.get("value")
                            .and_then(|v| v.as_str())
                            .map(|s| s.len())
                            .unwrap_or_else(|| p.as_str().map(|s| s.len()).unwrap_or(0))
                    })
                    .sum::<usize>()
            })
            .unwrap_or(0);
        let output_tokens = estimate_tokens(output_text_len);

        // Skip entries with no content
        if input_tokens == 0 && output_tokens == 0 {
            continue;
        }

        let cost = cfg.calc_cost(&model, input_tokens, output_tokens);

        let ts = chrono::DateTime::from_timestamp_millis(timestamp)
            .map(|dt| dt.to_rfc3339())
            .unwrap_or_default();

        let request_id = req.request_id.as_deref().unwrap_or(&session_id);
        let project = workspace_name.map(|s| s.to_string());

        records.push(builder.build(
            provider,
            &model,
            project,
            input_tokens,
            output_tokens,
            cost,
            format!("copilot:{}", request_id),
            &ts,
        ));
    }

    Ok(records)
}

/// Estimate token count from character length.
/// Rough heuristic: ~4 characters per token for English text / code.
fn estimate_tokens(char_count: usize) -> i64 {
    (char_count as f64 / 4.0).ceil() as i64
}

fn infer_provider(model: &str) -> String {
    normalise_provider(model)
}

// ── Location discovery ───────────────────────────────────────────────────────

fn locate_session_dirs(cfg: &Config) -> Result<Vec<PathBuf>> {
    // If user specified a custom path, use it
    if let Some(p) = &cfg.sources.copilot_db {
        if p.is_dir() {
            return Ok(vec![p.clone()]);
        }
    }

    let mut dirs = Vec::new();

    let vscode_base = vscode_user_data_dir();

    if let Some(base) = &vscode_base {
        // Workspace-specific chat sessions
        let ws_storage = base.join("workspaceStorage");
        if ws_storage.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&ws_storage) {
                for entry in entries.filter_map(|e| e.ok()) {
                    let sessions_dir = entry.path().join("chatSessions");
                    if sessions_dir.is_dir() {
                        dirs.push(sessions_dir);
                    }
                    // Also check chatEditingSessions
                    let edit_sessions_dir = entry.path().join("chatEditingSessions");
                    if edit_sessions_dir.is_dir() {
                        dirs.push(edit_sessions_dir);
                    }
                }
            }
        }

        // Global (empty window) chat sessions
        let global_sessions = base.join("globalStorage").join("emptyWindowChatSessions");
        if global_sessions.is_dir() {
            dirs.push(global_sessions);
        }
    }

    if dirs.is_empty() {
        return Err(anyhow::anyhow!(
            "VS Code Copilot chat sessions not found. Expected at: {}",
            vscode_base
                .map(|b| b.join("workspaceStorage").display().to_string())
                .unwrap_or_else(|| "<unknown>".to_string())
        ));
    }

    Ok(dirs)
}

/// Get VS Code user data directory.
fn vscode_user_data_dir() -> Option<PathBuf> {
    if cfg!(target_os = "windows") {
        // %APPDATA%\Code\User
        dirs::config_dir().map(|d| d.join("Code").join("User"))
    } else if cfg!(target_os = "macos") {
        // ~/Library/Application Support/Code/User
        dirs::data_dir().map(|d| d.join("Code").join("User"))
    } else {
        // ~/.config/Code/User
        dirs::config_dir().map(|d| d.join("Code").join("User"))
    }
}

/// Try to infer a workspace/project name from the session directory path.
/// workspaceStorage directories have a `workspace.json` with the folder URI.
fn infer_workspace_from_path(session_dir: &Path) -> Option<String> {
    // session_dir is like: .../workspaceStorage/<hash>/chatSessions
    let ws_dir = session_dir.parent()?; // .../workspaceStorage/<hash>
    let ws_json = ws_dir.join("workspace.json");
    if let Ok(content) = std::fs::read_to_string(&ws_json) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
            // workspace.json has "folder": "file:///path/to/project"
            if let Some(folder) = v.get("folder").and_then(|f| f.as_str()) {
                let path_str = folder.strip_prefix("file:///").unwrap_or(folder);
                // URL decode %20 etc.
                let decoded = url_decode(path_str);
                let path = Path::new(&decoded);
                return path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|s| s.to_string());
            }
        }
    }
    None
}

/// Simple URL percent-decoding (handles %20, %2F, etc.)
fn url_decode(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '%' {
            let hex: String = chars.by_ref().take(2).collect();
            if hex.len() == 2 {
                if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                    result.push(byte as char);
                    continue;
                }
            }
            result.push('%');
            result.push_str(&hex);
        } else {
            result.push(c);
        }
    }
    result
}
