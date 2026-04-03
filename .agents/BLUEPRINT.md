# BLUEPRINT

> Planning model writes once. All agents execute from this. Never modify without user instruction.

## PROJECT

**Name:** oxidetrack | **Type:** CLI/TUI tool | **Stack:** Rust 2021 + Ratatui + SQLite
**Goal:** Aggregate AI token usage from multiple editors into one dashboard with cost tracking.

## ARCHITECTURE

```
src/
  main.rs          CLI entry (clap). Routes to sync / export / dashboard / inspect.
  config.rs        Config struct. Loads TOML. Pricing + project mapping.
  db.rs            Aggregation DB. All SQL. UsageRecord is the core type.
  export.rs        HTML report builder (Chart.js via CDN).
  sync/
    mod.rs         sync_all() orchestrator. inspect_schema() helper.
    opencode.rs    Reads OpenCode SQLite -> UsageRecord[].
    zed.rs         Reads Zed SQLite -> UsageRecord[].
  app.rs           TUI App state. Formatting helpers.
  ui/
    mod.rs         Terminal setup/teardown. Event loop. Key handler.
    draw.rs        Pure ratatui render functions. No DB access.
```

**Patterns (locked -- never deviate):**
- `anyhow::Result` for all fallible functions
- `db.rs` owns all SQL -- no inline SQL elsewhere
- `draw.rs` is pure -- takes `&App` only, no IO
- `Config::calc_cost` is the only place for price calculations
- `session_id` = `"source:original_id"` for dedup
- Sync adapters try primary schema, fall back to alternate, then error

## ROADMAP

### PHASE 0 -- Foundation (COMPLETE)

**Worktree:** main | **Gate:** `cargo build --release` succeeds
| # | Task | File(s) | Status |
|---|------|---------|--------|
| 0.1 | CLI scaffolding with clap | main.rs | [x] |
| 0.2 | Config loading with TOML | config.rs | [x] |
| 0.3 | Aggregation DB with migrations | db.rs | [x] |
| 0.4 | OpenCode sync adapter | sync/opencode.rs | [x] |
| 0.5 | Zed sync adapter | sync/zed.rs | [x] |
| 0.6 | TUI dashboard with Ratatui | app.rs, ui/ | [x] |
| 0.7 | HTML export with Chart.js | export.rs | [x] |

### PHASE 1 -- Testing & Polish

**Worktree:** -- | **Gate:** `cargo test` passes, `cargo clippy` clean
| # | Task | File(s) | Status |
|---|------|---------|--------|
| 1.1 | Unit tests for Config::calc_cost | config.rs | [ ] |
| 1.2 | Unit tests for Config::resolve_project | config.rs | [ ] |
| 1.3 | Integration tests for Database (in-memory) | db.rs | [ ] |
| 1.4 | Tests for normalise_provider | sync/mod.rs | [ ] |
| 1.5 | Tests for fmt_tokens / fmt_cost | app.rs | [ ] |

### PHASE 2 -- New Sources

**Depends on:** Phase 1
**Worktree:** -- | **Gate:** `cargo test` passes with new adapter
| # | Task | File(s) | Status |
|---|------|---------|--------|
| 2.1 | Copilot sync adapter (GitHub org API) | sync/copilot.rs | [ ] |
| 2.2 | Add SourcesConfig field for copilot | config.rs | [ ] |

### PHASE 3 -- Features

**Depends on:** Phase 1
| # | Task | File(s) | Status |
|---|------|---------|--------|
| 3.1 | Budget alert thresholds in config | config.rs, app.rs | [ ] |
| 3.2 | CSV export option | export.rs | [ ] |
| 3.3 | Auto-sync daemon (watch mode) | main.rs | [ ] |

## CONSTRAINTS

- No network calls outside `src/sync/`
- No UI framework other than Ratatui
- Binary name stays `oxtrack`
- Never store conversation content or file contents in DB
- Never `unwrap()` in production paths
- Shell: never use `&&` in PowerShell

## DECISIONS

| Date | Decision | Why |
| ---- | -------- | --- |
| -- | SQLite for aggregation | Zero deps, single file, WAL mode |
| -- | session_id dedup | Timestamps collide; source PKs are unique |
| -- | Ratatui TUI | Single binary, SSH-friendly, lightweight |
| -- | Separate sync DB | Avoid lock contention with source apps |

## HANDOFF CONDITIONS

Flag `[NEEDS-HANDOFF]` and write to `.agents/handoffs/` when:

- New feature not in this roadmap
- Contract signature must change
- Phase gate fails and unfixable in 2 attempts
