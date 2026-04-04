# ARCHITECTURE.md -- OxideTrack

## System Overview

```
┌─────────────────────── Data Sources ────────────────────────────┐
│                                                                  │
│  OpenCode                Zed Editor                             │
│  %APPDATA%\opencode\     %LOCALAPPDATA%\Zed\                   │
│  opencode.db             threads\threads.db                     │
│  (SQLite)                (SQLite — no token data yet)           │
│                                                                  │
└───────────┬─────────────────┬───────────────────────────────────┘
            │                 │
            ▼                 ▼
┌─────────────────────── Sync Layer ──────────────────────────────┐
│                                                                  │
│  src/sync/opencode.rs    src/sync/zed.rs (placeholder)          │
│  ┌────────────────────────────────────────────────────────────┐ │
│  │  1. Locate source DB/files (auto-discover or config)       │ │
│  │  2. Read rows/sessions newer than last_sync timestamp      │ │
│  │  3. Map to UsageRecord (normalise provider, calc cost)     │ │
│  │  4. Return Vec<UsageRecord>                                │ │
│  └────────────────────────────────────────────────────────────┘ │
│                                                                  │
│  sync::sync_all():                                              │
│    1. pricing::refresh()  -- fetch models.dev, update cache     │
│    2. Call each enabled adapter                                 │
│    3. Insert results into usage.db                              │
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
│  ├─ source        TEXT   "opencode" | "zed"                      │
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
  ├─► config::Config::load()                   read config.toml + merge pricing
  ├─► db::Database::open(usage.db)             open aggregation DB
  └─► sync::sync_all(cfg, db)                  (synchronous -- no async)
        │
        ├─► pricing::refresh(data_dir)          fetch https://models.dev/api.json
        │     ├─ ureq GET /api.json             live model cost data
        │     ├─ flatten to HashMap<model, [in, out]>
        │     └─ write models_cache.json        used on next startup / offline
        │
        └─► opencode::sync(cfg, db)
              ├─ locate_db()                   auto-discover or use override
              ├─ db.get_last_sync("opencode")  incremental: only new rows
              ├─ query source SQLite            read_standard_schema -> fallback
              ├─ map rows -> UsageRecord[]      normalise provider, calc cost
              ├─ db.insert_records()            UNIQUE INDEX prevents dupes
              └─ db.update_sync_state()         record new high-watermark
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
              │           ├─ draw_by_model()     Table + TableState (9 cols incl. In$/Out$)
              │           ├─ draw_by_provider()  Table + TableState
              │           ├─ draw_by_project()   Table + TableState
              │           ├─ draw_timeline()     two Sparklines
              │           ├─ draw_sessions()     Table + TableState (session detail)
              │           └─ draw_settings()     interactive config editor
              │
              └─► key event -> handle_key()
                    ├─ q/Esc        -> app.should_quit = true
                    ├─ Tab/1-7      -> app.next_tab()
                    ├─ up/dn/jk     -> app.table_next/prev()
                    ├─ []/+-        -> app.next/prev_range() -> app.reload(db)
                    ├─ s            -> spawn_blocking(sync_all) -> app.reload()
                    ├─ e            -> export::build_report() + write_html()
                    ├─ c            -> export::write_csv()
                    ├─ w            -> config.save() (Settings tab)
                    ├─ Space        -> settings_toggle() (Settings tab)
                    └─ Enter        -> settings_start_edit() / reset_records() (Settings tab)
```

---

## Pricing System

```
Config::load()
  │
  ├─► pricing::bundled_defaults()    hard-coded ~30 well-known models
  ├─► pricing::load(data_dir)        overlay with local cache (models_cache.json)
  └─► config.pricing (user overrides) applied last (highest priority)
        │
        └─► Config.effective_pricing: HashMap<model, [input_usd_per_1m, output_usd_per_1m]>

App::reload()
  └─► for each ModelRow:
        [in_cost, out_cost] = config.model_pricing(&model)
        input_cost_usd  = input_tokens  * in_cost  / 1_000_000
        output_cost_usd = output_tokens * out_cost / 1_000_000
        (cost_usd field = stored sync-time value, unchanged)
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

### Why fetch pricing from models.dev instead of bundling a static table?

Model pricing changes frequently (new models, price cuts). Fetching live data
from models.dev keeps costs accurate without requiring a new release. The
bundled defaults and local cache ensure the app remains functional offline.

### Why are `input_cost_usd` / `output_cost_usd` computed at display time?

Storing them in the DB would require re-running a migration every time pricing
changes. Computing them in `App::reload()` from `effective_pricing` means the
user can update `config.toml [pricing]` and see correct figures immediately,
without touching the DB. The `cost_usd` column (sync-time total) remains as
the authoritative stored value.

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
- **Network isolation**: The only outbound request is to `https://models.dev/api.json`
  during sync. No telemetry, no analytics, no other network calls.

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
| CSV export | `src/export.rs` -- `write_csv()` (implemented) |
| True PDF export | `src/export.rs` -- add `printpdf` or call `wkhtmltopdf` |
| Auto-sync daemon | `src/main.rs` -- new `Commands::Watch` using `notify` crate |
| OpenCode plugin | Read `usage.db` from a separate process via SQLite WAL |
| Multiple DB profiles | Add `--profile` flag to CLI; separate data dirs |
| Cursor/Windsurf sync | New adapter in `src/sync/` following same pattern |
| Zed sync | Once Zed exposes token counts in their DB |
