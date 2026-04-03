# ARCHITECTURE.md -- OxideTrack

## System Overview

```
┌─────────────────────── Data Sources ────────────────────────────┐
│                                                                  │
│  OpenCode                Zed Editor           VS Code Copilot   │
│  %APPDATA%\opencode\     %LOCALAPPDATA%\Zed\  %APPDATA%\Code\   │
│  opencode.db             threads\threads.db   User\workspace-   │
│  (SQLite)                (SQLite)             Storage\*\chat*.json│
│                                                                  │
└───────────┬─────────────────┬──────────────────┬───────────────┘
            │                 │                  │
            ▼                 ▼                  ▼
┌─────────────────────── Sync Layer ──────────────────────────────┐
│                                                                  │
│  src/sync/opencode.rs    src/sync/zed.rs    src/sync/copilot.rs │
│  ┌────────────────────────────────────────────────────────────┐ │
│  │  1. Locate source DB/files (auto-discover or config)       │ │
│  │  2. Read rows/sessions newer than last_sync timestamp      │ │
│  │  3. Map to UsageRecord (normalise provider, calc cost)     │ │
│  │  4. Return Vec<UsageRecord>                                │ │
│  └────────────────────────────────────────────────────────────┘ │
│                                                                  │
│  sync::sync_all() calls each enabled adapter, inserts results   │
│  (fully synchronous -- no async runtime needed)                 │
└───────────────────────────────┬─────────────────────────────────┘
                                │ Vec<UsageRecord>
                                ▼
┌─────────────────── Aggregation DB ──────────────────────────────┐
│                                                                  │
│  %APPDATA%\oxidetrack\usage.db   (SQLite + WAL mode)            │
│                                                                  │
│  usage_records                                                   │
│  ├─ id            INTEGER PK AUTOINCREMENT                       │
│  ├─ source        TEXT   "opencode" | "zed" | "copilot"          │
│  ├─ provider      TEXT   "anthropic" | "openai" | ...            │
│  ├─ model         TEXT                                           │
│  ├─ project       TEXT   nullable (auto-detected or config map)  │
│  ├─ input_tokens  INTEGER                                        │
│  ├─ output_tokens INTEGER                                        │
│  ├─ cost_usd      REAL                                           │
│  ├─ session_id    TEXT   (unique dedup key per source)            │
│  └─ recorded_at   TEXT   RFC 3339                                │
│                                                                  │
│  sync_state                                                      │
│  ├─ source        TEXT PK                                        │
│  └─ last_sync     TEXT   RFC 3339 of last successful sync        │
│                                                                  │
└───────────────────────────────┬─────────────────────────────────┘
                                │
               ┌────────────────┴────────────────┐
               │                                 │
               ▼                                 ▼
┌────────── TUI Layer ─────────┐  ┌────────── Export ────────────┐
│                              │  │                              │
│  src/app.rs   -- App state   │  │  src/export.rs               │
│  src/ui/mod.rs -- event loop │  │  build_report() -> Report    │
│  src/ui/draw.rs -- rendering │  │  write_html() -> report.html │
│                              │  │  (Chart.js 4.4.8 bar charts) │
│  Ratatui 0.28 / Crossterm    │  │  Token chart + Cost chart    │
│                              │  │                              │
└──────────────────────────────┘  └──────────────────────────────┘
```

---

## Data Flow: Sync

```
oxtrack sync
  │
  ├─► config::Config::load()                   read config.toml
  ├─► db::Database::open(usage.db)             open aggregation DB
  └─► sync::sync_all(cfg, db)                  (synchronous -- no async)
        │
        ├─► opencode::sync(cfg, db)
        │     ├─ locate_db()                   auto-discover or use override
        │     ├─ db.get_last_sync("opencode")  incremental: only new rows
        │     ├─ query source SQLite            read_standard_schema -> fallback
        │     ├─ map rows -> UsageRecord[]      normalise provider, calc cost
        │     ├─ db.insert_records()            UNIQUE INDEX prevents dupes
        │     └─ db.update_sync_state()         record new high-watermark
        │
        ├─► zed::sync(cfg, db)                 same pattern + project from threads.db
        │
        └─► copilot::sync(cfg, db)            parse VS Code chat session JSONs
              ├─ walk workspaceStorage dirs
              ├─ read chatSessions/*.json
              ├─ estimate tokens via chars/4 heuristic (no native token count)
              └─ extract model/provider from response metadata
```

---

## Data Flow: TUI

```
oxtrack  (or oxtrack dashboard)
  │
  ├─► App::new(config, db)        initial DB queries, populate all view data
  └─► ui::run(config, db)
        │
        ├─► terminal setup        enable_raw_mode, EnterAlternateScreen
        └─► event loop (200ms poll)
              │
              ├─► terminal.draw(|f| draw::render(f, &app))
              │     ├─ draw_title()
              │     ├─ draw_tabs()
              │     └─ draw_content()  dispatches to tab-specific draw fn
              │           ├─ draw_dashboard()    stat cards + sparkline
              │           ├─ draw_by_model()     Table + TableState
              │           ├─ draw_by_provider()  Table + TableState
              │           ├─ draw_by_project()   Table + TableState
              │           └─ draw_timeline()     two Sparklines
              │
              └─► key event -> handle_key()
                    ├─ q/Esc        -> app.should_quit = true
                    ├─ Tab/1-5      -> app.next_tab()
                    ├─ up/dn/jk     -> app.table_next/prev()
                    ├─ []/+-        -> app.next/prev_range() -> app.reload(db)
                    ├─ s            -> spawn_blocking(sync_all) -> app.reload()
                    └─ e            -> export::build_report() + write_html()
```

---

## Key Design Decisions

### Why SQLite for aggregation?

- Zero-dependency server; single file; portable.
- WAL mode lets the sync thread and TUI read concurrently.
- Direct `sqlite3` CLI access for power users.
- Simple backup: just copy the `.db` file.

### Why not poll the source DBs directly in the TUI?

The source DBs (especially OpenCode) may be locked by the running application.
We read them once during sync and store in our own DB, avoiding lock contention.

### Why Ratatui over a web dashboard?

- Stays lightweight -- single ~3MB binary, no Electron/browser.
- Works in SSH sessions and Windows Terminal natively.
- The HTML export covers the "share with stakeholders" use case.

### Why `session_id` as dedup key rather than timestamp?

Timestamps can collide and clocks can drift. The source DB's own primary key
(`message.id`) is globally unique within that source. We prefix it with the
source name (`"opencode:abc123"`) to make it globally unique across sources.

### Why does Copilot sync estimate tokens?

VS Code Copilot Chat stores full prompt/response text in local JSON files
(`%APPDATA%\Code\User\workspaceStorage\<hash>\chatSessions\<uuid>.json`)
but does **not** include `input_tokens` or `output_tokens` fields. The adapter
estimates tokens using a `chars / 4` heuristic -- a reasonable approximation
for English text. Costs for Copilot records should be treated as estimates.

---

## Security Considerations

- **No sensitive content stored**: Only token counts, costs, timestamps, and
  identifiers are written to `usage.db`. No conversation text or file contents.
- **SQL injection protection**: `inspect_schema` validates table names against
  `[a-zA-Z0-9_-]` before use in SQL. All queries use parameterized statements.
- **HTML export escaping**: `esc()` for HTML context, `esc_js()` for JavaScript
  string literals (prevents XSS via model names or labels).
- **Mutex poisoning recovery**: TUI recovers from a poisoned mutex (sync thread
  panic) instead of crashing, using `unwrap_or_else` on lock.
- **Transaction rollback**: All batch writes use `BEGIN`/`COMMIT` with automatic
  `ROLLBACK` on error to prevent partial writes.
- **CDN pinning**: Chart.js is pinned to exact version 4.4.8 (not `@4` wildcard).

---

## File Size Budget (release binary)

| Component | Approximate contribution |
|-----------|--------------------------|
| Ratatui + Crossterm | ~600 KB |
| rusqlite (bundled SQLite) | ~1.2 MB |
| Tokio (minimal, for TUI event loop) | ~400 KB |
| Clap | ~200 KB |
| Everything else | ~200 KB |
| **Total** | **~2.6 MB** |

---

## Future Extension Points

| Feature | Where to add |
|---------|-------------|
| Budget alerts | `App::reload()` -- compare summary to config threshold |
| CSV export | `src/export.rs` -- add `write_csv()` |
| True PDF export | `src/export.rs` -- add `printpdf` or call `wkhtmltopdf` |
| Auto-sync daemon | `src/main.rs` -- new `Commands::Watch` using `notify` crate |
| OpenCode plugin | Read `usage.db` from a separate process via SQLite WAL |
| Multiple DB profiles | Add `--profile` flag to CLI; separate data dirs |
| Cursor/Windsurf sync | New adapter in `src/sync/` following same pattern |
