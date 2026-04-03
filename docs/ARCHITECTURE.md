# ARCHITECTURE.md — OxideTrack

## System Overview

```
┌─────────────────────── Data Sources ────────────────────────────┐
│                                                                  │
│  OpenCode                Zed Editor           VS Code Copilot   │
│  %APPDATA%\opencode\     %APPDATA%\Zed\db\    GitHub API /      │
│  opencode.db             0-stable\N\db        network proxy     │
│  (SQLite)                (SQLite)             (future)          │
│                                                                  │
└───────────┬─────────────────┬──────────────────┬───────────────┘
            │                 │                  │
            ▼                 ▼                  ▼
┌─────────────────────── Sync Layer ──────────────────────────────┐
│                                                                  │
│  src/sync/opencode.rs    src/sync/zed.rs    src/sync/copilot.rs │
│  ┌────────────────────────────────────────────────────────────┐ │
│  │  1. Locate source DB (auto-discover or config override)    │ │
│  │  2. Read rows newer than last_sync timestamp               │ │
│  │  3. Map to UsageRecord (normalise provider, calc cost)     │ │
│  │  4. Return Vec<UsageRecord>                                │ │
│  └────────────────────────────────────────────────────────────┘ │
│                                                                  │
│  sync::sync_all() calls each enabled adapter, inserts results   │
└───────────────────────────────┬─────────────────────────────────┘
                                │ Vec<UsageRecord>
                                ▼
┌─────────────────── Aggregation DB ──────────────────────────────┐
│                                                                  │
│  %APPDATA%\oxidetrack\usage.db   (SQLite + WAL mode)         │
│                                                                  │
│  usage_records                                                   │
│  ├─ id            INTEGER PK AUTOINCREMENT                       │
│  ├─ source        TEXT   "opencode" | "zed" | "copilot"          │
│  ├─ provider      TEXT   "anthropic" | "openai" | …             │
│  ├─ model         TEXT                                           │
│  ├─ project       TEXT   nullable                                │
│  ├─ input_tokens  INTEGER                                        │
│  ├─ output_tokens INTEGER                                        │
│  ├─ cost_usd      REAL                                           │
│  ├─ session_id    TEXT   (unique dedup key per source)           │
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
│  src/app.rs   — App state    │  │  src/export.rs               │
│  src/ui/mod.rs — event loop  │  │  build_report() → Report     │
│  src/ui/draw.rs — rendering  │  │  write_html() → report.html  │
│                              │  │  (Chart.js bar chart)        │
│  Ratatui 0.28 / Crossterm    │  │  Print to PDF from browser   │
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
  └─► sync::sync_all(cfg, db)
        │
        ├─► opencode::sync(cfg, db)
        │     ├─ locate_db()                   auto-discover or use override
        │     ├─ db.get_last_sync("opencode")  incremental: only new rows
        │     ├─ query source SQLite            read_standard_schema → fallback
        │     ├─ map rows → UsageRecord[]       normalise provider, calc cost
        │     ├─ db.insert_records()            UNIQUE INDEX prevents dupes
        │     └─ db.update_sync_state()         record new high-watermark
        │
        └─► zed::sync(cfg, db)                 same pattern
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
              └─► key event → handle_key()
                    ├─ q/Esc        → app.should_quit = true
                    ├─ Tab/1-5      → app.next_tab()
                    ├─ ↑↓/jk       → app.table_next/prev()
                    ├─ []/+-        → app.next/prev_range() → app.reload(db)
                    ├─ s            → spawn_blocking(sync_all) → app.reload()
                    └─ e            → export::build_report() + write_html()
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

- Stays lightweight — single ~3MB binary, no Electron/browser.
- Works in SSH sessions and Windows Terminal natively.
- The HTML export covers the "share with stakeholders" use case.

### Why `session_id` as dedup key rather than timestamp?

Timestamps can collide and clocks can drift.  The source DB's own primary key
(`message.id`) is globally unique within that source.  We prefix it with the
source name (`"opencode:abc123"`) to make it globally unique across sources.

### Why does Copilot sync not exist yet?

There is no local token log for individual Copilot users.  The GitHub API
endpoint (`/orgs/{org}/copilot/usage`) requires an organisation or enterprise
plan.  The implementation stub is deferred until the access model is clearer.

---

## File Size Budget (release binary, `opt-level="z"`)

| Component | Approximate contribution |
|-----------|--------------------------|
| Ratatui + Crossterm | ~600 KB |
| rusqlite (bundled SQLite) | ~1.2 MB |
| Tokio (full) | ~400 KB |
| Clap | ~200 KB |
| Everything else | ~200 KB |
| **Total** | **~2.6 MB** |

Remove `features = ["bundled"]` from rusqlite and link to a system SQLite
to drop ~1.2 MB if that matters.

---

## Future Extension Points

| Feature | Where to add |
|---------|-------------|
| Copilot sync (org API) | `src/sync/copilot.rs` + `SourcesConfig` |
| Copilot sync (mitmproxy) | same file, different `locate_db()` / HTTP server |
| Budget alerts | `App::reload()` — compare summary to config threshold |
| CSV export | `src/export.rs` — add `write_csv()` |
| True PDF export | `src/export.rs` — add `printpdf` or call `wkhtmltopdf` |
| Auto-sync daemon | `src/main.rs` — new `Commands::Watch` using `notify` crate |
| OpenCode plugin | Read `usage.db` from a separate process via SQLite WAL |
| Multiple DB profiles | Add `--profile` flag to CLI; separate data dirs |
