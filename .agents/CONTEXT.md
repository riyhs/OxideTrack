# CONTEXT

> Agent: read at session start, update at session end.

## Project

**Name:** oxidetrack
**Binary:** `oxtrack`
**Stack:** Rust 2021 + Ratatui 0.28 + rusqlite (bundled) + Tokio (TUI event loop) + Clap 4
**Purpose:** TUI that aggregates AI token usage from OpenCode, Zed, and VS Code Copilot
into a local SQLite database. Displays a Ratatui dashboard with HTML export.

## State

**Status:** Feature-complete MVP -- all 3 sync adapters working, security hardened, 28 tests passing
**Branch:** main | **Worktree:** ./
**Last completed:** Security hardening (XSS, SQL injection, mutex poisoning, transaction rollback), Copilot sync adapter, auto project detection, cost recalculation command, 28 unit tests
**In progress:** Documentation updates, README rewrite, CI/CD pipeline
**Next:** Budget alerts, CSV export, auto-sync daemon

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
| 2026-04-04 | Copilot tokens estimated via chars/4 | VS Code stores prompt/response text but no token counts    |
| 2026-04-04 | Manual BEGIN/COMMIT over transaction() | rusqlite transaction() needs &mut self; our API uses &self |
| 2026-04-04 | Chart.js pinned to 4.4.8          | jsdelivr warns against SRI with wildcard version URLs      |

## Architecture Notes

- 11 source files across `src/`, `src/sync/`, `src/ui/`
- `draw.rs` is pure (no DB/IO) -- all rendering takes `&App`
- `db.rs` owns all SQL -- no inline SQL elsewhere
- Sync adapters use fallback schema pattern for tolerance
- HTML export uses Chart.js 4.4.8 via CDN, no local assets
- Security: HTML/JS escaping, SQL param validation, mutex recovery, transaction rollback
- 28 unit tests across config, db, sync, app modules

## Sync Adapters

| Source   | Status  | DB/File Location                                    | Token Source         |
| -------- | ------- | --------------------------------------------------- | -------------------- |
| OpenCode | Working | `%APPDATA%\opencode\opencode.db`                    | Direct from DB       |
| Zed      | Working | `%LOCALAPPDATA%\Zed\db\0-stable\1\db`              | Direct from DB       |
| Copilot  | Working | `%APPDATA%\Code\User\workspaceStorage\*\chat*.json` | Estimated (chars/4)  |

## Test Coverage

28 tests passing:
- `config::tests` -- pricing, project resolution, normalise_provider
- `db::tests` -- open, insert, dedup, summary, models, projects, daily_costs, recalculate
- `sync::tests` -- normalise_provider (7 tests for all provider patterns)
- `app::tests` -- fmt_tokens, fmt_cost formatting

---

_Updated: 2026-04-04 (security hardening, copilot sync, docs update session)_
