# CONTEXT

> Agent: read at session start, update at session end.

## Project

**Name:** oxidetrack
**Binary:** `oxtrack`
**Stack:** Rust 2021 + Ratatui 0.28 + rusqlite (bundled) + Tokio + Clap 4
**Purpose:** TUI that aggregates AI token usage from OpenCode, Zed, and VS Code Copilot
into a local SQLite database. Displays a Ratatui dashboard with HTML export.

## State

**Status:** MVP functional -- OpenCode (Drizzle schema) and Zed sync working, TUI dashboard operational
**Branch:** main | **Worktree:** ./
**Last completed:** Fixed 3 TUI bugs: table highlight readability, double key movement, layout corruption after sync
**In progress:** --
**Next:** Add test suite, Copilot sync adapter, budget alerts

## Blockers

None.

## Active worktrees

| Name | Path | Status |
| ---- | ---- | ------ |
| main | ./   | stable |

## Key decisions

| Date | Decision | Why |
| ---- | -------- | --- |
| -- | SQLite for aggregation DB | Zero-dependency, single file, WAL for concurrent reads |
| -- | session_id as dedup key | Timestamps can collide; source DB PKs are globally unique |
| -- | Ratatui over web dashboard | Single binary, works in SSH, lightweight |
| -- | Separate sync DB from source DBs | Avoids lock contention with running apps |

## Architecture Notes

- 10 source files across `src/`, `src/sync/`, `src/ui/`
- `draw.rs` is pure (no DB/IO) -- all rendering takes `&App`
- `db.rs` owns all SQL -- no inline SQL elsewhere
- Sync adapters use fallback schema pattern for tolerance
- HTML export uses Chart.js via CDN, no local assets

---

_Updated: 2026-04-03 (bug fixes: highlight, double-move, sync corruption)_
