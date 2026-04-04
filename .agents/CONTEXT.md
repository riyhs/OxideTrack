# CONTEXT

> Agent: read at session start, update at session end.

## Project

**Name:** oxidetrack
**Binary:** `oxtrack`
**Stack:** Rust 2021 + Ratatui 0.28 + rusqlite (bundled) + Tokio (TUI event loop) + Clap 4
**Purpose:** TUI that aggregates AI token usage from OpenCode into a local SQLite database.
Displays a Ratatui dashboard with HTML export. Pricing fetched live from models.dev.

## State

**Status:** Feature-complete MVP -- OpenCode sync working, models.dev pricing, 33 tests passing
**Branch:** main | **Worktree:** ./
**Last completed:** Removed Copilot/GitHub adapters; added models.dev pricing (fetch/cache/bundle);
added `input_cost_usd`/`output_cost_usd` to ModelRow (computed at display time); updated Settings
tab to 2 items; added In $/Out $ columns to By Model TUI and HTML export; updated all docs.
**Next:** Budget alerts, CSV export, auto-sync daemon, Zed sync (once Zed exposes token counts)

## Blockers

None.

## Active worktrees

| Name | Path | Status |
| ---- | ---- | ------ |
| main | ./   | stable |

## Key decisions

| Date       | Decision                           | Why                                                        |
| ---------- | ---------------------------------- | ---------------------------------------------------------- |
| --         | SQLite for aggregation DB          | Zero-dependency, single file, WAL for concurrent reads     |
| --         | session_id as dedup key            | Timestamps can collide; source DB PKs are globally unique  |
| --         | Ratatui over web dashboard         | Single binary, works in SSH, lightweight                   |
| --         | Separate sync DB from source DBs   | Avoids lock contention with running apps                   |
| 2026-04-04 | sync_all is synchronous            | All adapters use rusqlite (sync); tokio was unnecessary overhead |
| 2026-04-04 | Manual BEGIN/COMMIT over transaction() | rusqlite transaction() needs &mut self; our API uses &self |
| 2026-04-04 | Chart.js pinned to 4.4.8          | jsdelivr warns against SRI with wildcard version URLs      |
| 2026-04-04 | Removed Copilot/GitHub API adapter | No reliable token count data; char/4 heuristic unreliable  |
| 2026-04-04 | Pricing from models.dev/api.json  | Live data > bundled table; cache + defaults ensure offline use |
| 2026-04-04 | input/output_cost_usd at display time | Avoids DB migration on price changes; user overrides apply instantly |

## Architecture Notes

- 12 source files across `src/`, `src/sync/`, `src/ui/` (including new `src/pricing.rs`)
- `draw.rs` is pure (no DB/IO) -- all rendering takes `&App`
- `db.rs` owns all SQL -- no inline SQL elsewhere
- Sync adapters use fallback schema pattern for tolerance
- HTML export uses Chart.js 4.4.8 via CDN, no local assets
- Security: HTML/JS escaping, SQL param validation, mutex recovery, transaction rollback
- 33 unit tests across config, db, sync, app, pricing modules
- Only outbound network call: `https://models.dev/api.json` during sync

## Sync Adapters

| Source   | Status      | DB/File Location                         | Token Source       |
| -------- | ----------- | ---------------------------------------- | ------------------ |
| OpenCode | Working     | `%APPDATA%\opencode\opencode.db`         | Direct from DB     |
| Zed      | N/A (no data) | `%LOCALAPPDATA%\Zed\db\0-stable\1\db` | No token data in DB |

## Pricing Module (`src/pricing.rs`)

Fallback chain (lowest → highest priority):
1. `pricing::bundled_defaults()` -- ~30 well-known models hard-coded
2. `pricing::load(data_dir)` -- `models_cache.json` from previous sync
3. `config.toml [pricing]` -- user overrides (always win)

`pricing::refresh(data_dir)` is called at the top of `sync_all()` to fetch
fresh data and update the cache.

## Test Coverage

33 tests passing:
- `config::tests` -- pricing, project resolution, normalise_provider
- `db::tests` -- open, insert, dedup, summary, models, projects, daily_costs, recalculate
- `sync::tests` -- normalise_provider (7 tests for all provider patterns)
- `app::tests` -- fmt_tokens, fmt_cost formatting
- `pricing::tests` -- bundled_defaults not empty, load returns empty when no cache, cache round-trip

---

_Updated: 2026-04-04 (removed Copilot adapter, added models.dev pricing, In$/Out$ columns, updated all docs)_
