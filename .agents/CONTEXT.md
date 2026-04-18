# CONTEXT

> Agent: read at session start, update at session end.

## Project

**Name:** oxidetrack
**Binary:** `oxtrack`
**Stack:** Rust 2021 + Ratatui 0.28 + rusqlite (bundled) + Tokio (TUI event loop) + Clap 4
**Purpose:** TUI that aggregates AI token usage from OpenCode into a local SQLite database.
Displays a Ratatui dashboard with HTML export. Pricing fetched live from models.dev.

## State

**Status:** v0.2.4 - Timezone setting, Session detail enhancements, UI responsiveness fix
**Branch:** main | **Worktree:** ./
**Last completed (2026-04-15):**

- **UI responsiveness fix**: Draw frame immediately after pressing 's' to show "Syncing..." status
- **Timezone setting**: Added configurable timezone offset in Settings tab (-12 to +14 hours or "local")
  - `Config::timezone_offset_hours` stores the offset
  - `Config::timezone_label()` returns display string (e.g. "UTC+7")
  - `daily_usage()` and `hourly_usage()` now accept optional timezone offset
  - Timeline charts use configured timezone for date/hour grouping
- **Session detail enhancements**:
  - Added `model_count` column to detect multi-model sessions
  - Added `cache_read_tokens` and `cache_write_tokens` to SessionRow
  - Sessions tab now shows Models count and Cache usage (R:read W:write)
  - Multi-model sessions are highlighted with yellow color and "(×N)" suffix

**Next:** Budget alerts, Zed sync (once Zed exposes token counts)

## Blockers

None.

## Active worktrees

| Name | Path | Status |
| ---- | ---- | ------ |
| main | ./   | stable |

## Key decisions

| Date       | Decision                                           | Why                                                                                                  |
| ---------- | -------------------------------------------------- | ---------------------------------------------------------------------------------------------------- |
| --         | SQLite for aggregation DB                          | Zero-dependency, single file, WAL for concurrent reads                                               |
| --         | session_id as dedup key                            | Timestamps can collide; source DB PKs are globally unique                                            |
| --         | Ratatui over web dashboard                         | Single binary, works in SSH, lightweight                                                             |
| --         | Separate sync DB from source DBs                   | Avoids lock contention with running apps                                                             |
| 2026-04-04 | sync_all is synchronous                            | All adapters use rusqlite (sync); tokio was unnecessary overhead                                     |
| 2026-04-04 | Manual BEGIN/COMMIT over transaction()             | rusqlite transaction() needs &mut self; our API uses &self                                           |
| 2026-04-04 | Chart.js pinned to 4.4.8                           | jsdelivr warns against SRI with wildcard version URLs                                                |
| 2026-04-04 | Removed Copilot/GitHub API adapter                 | No reliable token count data; char/4 heuristic unreliable                                            |
| 2026-04-04 | Pricing from models.dev/api.json                   | Live data > cache; $0.00 until first successful sync                                       |
| 2026-04-04 | input/output_cost_usd at display time              | Avoids DB migration on price changes; user overrides apply instantly                                 |
| 2026-04-04 | source_session_id separate from session_id         | session_id is dedup key ("opencode:<msg_id>"); source_session_id is OpenCode session FK for grouping |
| 2026-04-04 | cache tokens stored but not shown in By Model      | Reserved for future UI; suppressed via #[allow(dead_code)]                                           |
| 2026-04-04 | add_price_override updates both pricing maps       | immediate effect without TUI restart                                                                 |
| 2026-04-04 | settings_confirm_edit returns Option<&'static str> | allows caller to display error in status bar                                                         |
| 2026-04-04 | startup sync via spawn_blocking + JoinHandle poll  | non-blocking; polled each event loop tick via is_finished()                                          |

## Architecture Notes

- 12 source files across `src/`, `src/sync/`, `src/ui/` (including new `src/pricing.rs`)
- `draw.rs` is pure (no DB/IO) -- all rendering takes `&App`
- `db.rs` owns all SQL -- no inline SQL elsewhere
- Sync adapters use fallback schema pattern for tolerance
- HTML export uses Chart.js 4.4.8 via CDN, no local assets
- Security: HTML/JS escaping, SQL param validation, mutex recovery, transaction rollback
- 34 unit tests across config, db, sync, app, pricing modules
- Only outbound network call: `https://models.dev/api.json` during sync

## Tabs (index → label → shortcut)

| Index | Label       | Key |
| ----- | ----------- | --- |
| 0     | Dashboard   | 1   |
| 1     | By Model    | 2   |
| 2     | By Provider | 3   |
| 3     | By Project  | 4   |
| 4     | Timeline    | 5   |
| 5     | Sessions    | 6   |
| 6     | Settings    | 7   |

## Settings Items (index → label → interaction)

| Index | Label          | Interaction                                     |
| ----- | -------------- | ----------------------------------------------- |
| 0     | OpenCode sync  | Space to toggle                                 |
| 1     | Report path    | Enter to edit text field                        |
| 2     | Price override | Enter to enter model:in:out, updates config     |
| 3     | Reset DB       | Enter (arm) → Enter again (execute), Esc=cancel |

## Sync Adapters

| Source   | Status        | DB/File Location                      | Token Source        |
| -------- | ------------- | ------------------------------------- | ------------------- |
| OpenCode | Working       | `%APPDATA%\opencode\opencode.db`      | Direct from DB      |
| Zed      | N/A (no data) | `%LOCALAPPDATA%\Zed\db\0-stable\1\db` | No token data in DB |

## Pricing Module (`src/pricing.rs`)

Fallback chain (lowest → highest priority):

1. `pricing::load(data_dir)` -- `models_cache.json` from previous sync
2. `config.toml [pricing]` -- user overrides (always win)
3. $0.00 for all models until a successful sync populates the cache

`pricing::refresh(data_dir)` is called at the top of `sync_all()` to fetch
fresh data and update the cache.

## Test Coverage

33 tests passing:

- `config::tests` -- pricing, project resolution, normalise_provider
- `db::tests` -- open, insert, dedup, summary, models, projects, daily_costs, recalculate
- `sync::tests` -- normalise_provider (7 tests for all provider patterns)
- `app::tests` -- fmt_tokens, fmt_cost, fmt_duration formatting
- `pricing::tests` -- load returns empty when no cache, cache round-trip

---

| 2026-04-04 | Timeline axis labels use bar-column positioning | Labels distributed across widget width were wrong; now placed at `1 + bar_index` matching Sparkline's left-aligned 1-char-per-point rendering |
| 2026-04-04 | daily_usage() pre-fills all days in range | Sparse SQL results left most bars at col ~1-10 while labels spanned full width |
| 2026-04-04 | SQLite 'localtime' modifier for date/hour grouping | UTC dates/hours were misleading for users outside UTC |

_Updated: 2026-04-04 (Timeline axis fix: bar-position labels, localtime, UTC offset in titles)_
