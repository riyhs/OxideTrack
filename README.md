# OxideTrack (`oxtrack`)

A lightweight terminal dashboard that aggregates AI token usage from
**OpenCode**, **Zed**, and **VS Code Copilot** into a single local SQLite
database. See how much you spend, which models you use most, and how your
usage trends over time -- without sending any data anywhere.

```
 ┌─ OxideTrack v0.1.0 ─── OpenCode · Zed · Copilot ──────────────────┐
 │ [Dashboard] [By Model] [By Provider] [By Project] [Timeline]       │
 ├────────┬────────┬────────┬────────┬────────────────────────────────┤
 │ Today  │ 7 Days │30 Days │90 Days │ 1 Year                        │
 │ 12.4k  │ 84.2k  │ 340.1k │  1.2M  │   4.8M                       │
 │ $0.19  │ $1.26  │ $5.10  │$18.00  │ $72.00                        │
 └────────┴────────┴────────┴────────┴────────────────────────────────┘
```

---

## Why OxideTrack?

AI coding assistants burn tokens in the background. If you use more than one
(OpenCode + Zed AI + Copilot, for example) there is no single place to see
your total spend. OxideTrack fills that gap:

- **One dashboard** for all three tools.
- **Runs locally** -- your data never leaves your machine.
- **Single binary** (~3 MB), no runtime dependencies.
- **Works over SSH** -- plain terminal, no browser needed.
- **HTML export** for sharing reports (with interactive Chart.js charts).

---

## Privacy & Safety

OxideTrack **only reads token counts, model names, timestamps, and session
identifiers** from each source. It does **not** read, store, or transmit:

- Conversation content (prompts or responses)
- File contents from your projects
- API keys or credentials
- Any personally identifiable information

All data stays in a local SQLite file (`usage.db`) that you own and can
delete at any time. The HTML export is a self-contained static file with no
analytics, tracking, or external requests beyond the Chart.js CDN (pinned to
an exact version for security).

The source code is small enough to audit in an afternoon -- about 1,500 lines
of Rust across 11 files.

---

## Installation

### From source (recommended)

Requires [Rust](https://rustup.rs/) 1.78 or later.

```sh
git clone https://github.com/YOUR_USER/oxidetrack.git
cd oxidetrack
cargo build --release
```

The binary is at `target/release/oxtrack` (or `oxtrack.exe` on Windows).
Copy it somewhere on your PATH:

```sh
# Linux / macOS
cp target/release/oxtrack ~/.local/bin/

# Windows (PowerShell)
Copy-Item target\release\oxtrack.exe "$env:USERPROFILE\.cargo\bin\"
```

### From GitHub Releases

Pre-built binaries for Windows, Linux, and macOS are available on the
[Releases](https://github.com/YOUR_USER/oxidetrack/releases) page.
Download the archive for your platform and extract `oxtrack` to your PATH.

---

## Quick Start

```sh
# 1. Sync token data from all enabled sources
oxtrack sync

# 2. Open the TUI dashboard (this is also the default command)
oxtrack

# 3. Export a 30-day HTML report
oxtrack export --output report.html --days 30
```

On first run, OxideTrack creates a config file and an empty database.
By default only the OpenCode adapter is enabled. Edit the config to turn on
Zed and/or Copilot (see [Configuration](#configuration) below).

---

## Commands

| Command                          | Description                                   |
| -------------------------------- | --------------------------------------------- |
| `oxtrack` or `oxtrack dashboard` | Open the interactive TUI dashboard             |
| `oxtrack sync`                   | Pull latest token data from all enabled sources |
| `oxtrack export -o FILE [-d N]`  | Export an HTML report (default: 30 days)        |
| `oxtrack inspect PATH`           | Print the schema of a source SQLite database    |
| `oxtrack recalc`                 | Recalculate costs using current pricing config  |

---

## TUI Keyboard Shortcuts

| Key               | Action                |
| ----------------- | --------------------- |
| `Tab` / `Right`   | Next tab              |
| `Shift+Tab` / `Left` | Previous tab       |
| `1` -- `5`        | Jump to tab           |
| `Down` / `j`      | Scroll table down     |
| `Up` / `k`        | Scroll table up       |
| `]` or `+`        | Next time range       |
| `[` or `-`        | Previous time range   |
| `s`               | Sync now              |
| `e`               | Export HTML report     |
| `?`               | Toggle help bar       |
| `q` / `Esc`       | Quit                  |

---

## Configuration

The config file is created automatically on first run:

| OS      | Path                                        |
| ------- | ------------------------------------------- |
| Windows | `%APPDATA%\oxidetrack\config.toml`          |
| Linux   | `~/.local/share/oxidetrack/config.toml`     |
| macOS   | `~/Library/Application Support/oxidetrack/config.toml` |

### Example `config.toml`

```toml
[sources]
opencode = true    # reads from OpenCode's SQLite DB
zed      = false   # set true if you use Zed AI
copilot  = false   # set true if you use VS Code Copilot Chat

# Override auto-discovered DB paths if needed:
# opencode_db = "C:\\Users\\you\\AppData\\Roaming\\opencode\\opencode.db"
# zed_db      = "C:\\Users\\you\\AppData\\Local\\Zed\\db\\0-stable\\1\\db"
# copilot_db  = "C:\\Users\\you\\AppData\\Roaming\\Code\\User\\workspaceStorage"

[projects]
# Map directory prefixes to human-readable project names.
# If no mapping matches, the directory name is used automatically.
"C:\\Users\\you\\dev\\my-saas"      = "My SaaS"
"C:\\Users\\you\\dev\\api-service"  = "API Service"

[pricing]
# USD per 1M tokens: [input_price, output_price]
# Built-in defaults cover common Anthropic, OpenAI, Google, DeepSeek,
# and Mistral models. Add overrides or custom models here:
"my-fine-tuned-model" = [5.0, 15.0]
```

### Source Database Locations

OxideTrack auto-discovers these paths. Override them in config if discovery
fails or your installation is non-standard.

| Source   | Default Path (Windows)                                            |
| -------- | ----------------------------------------------------------------- |
| OpenCode | `%APPDATA%\opencode\opencode.db`                                 |
| Zed      | `%LOCALAPPDATA%\Zed\db\0-stable\1\db`                            |
| Copilot  | `%APPDATA%\Code\User\workspaceStorage\<hash>\chatSessions\*.json` |

> **Note on Copilot**: VS Code Copilot Chat stores full prompt/response text
> locally but does **not** record token counts. OxideTrack estimates tokens
> using a `characters / 4` heuristic. Costs for Copilot records should be
> treated as approximations.

---

## How It Works

### Sync Pipeline

1. **Discover** -- locate each source's database or session files.
2. **Read incrementally** -- query only records newer than the last sync
   timestamp. This keeps syncs fast even with large histories.
3. **Normalize** -- map each record to a common `UsageRecord` struct with
   source, provider, model, token counts, cost, and timestamp.
4. **Deduplicate** -- a unique `session_id` (e.g., `opencode:abc123`)
   prevents double-counting if you sync multiple times.
5. **Store** -- insert into the local `usage.db` SQLite database in a
   single transaction.

### TUI Dashboard

The dashboard polls no external services. It reads from `usage.db` and
renders five views:

- **Dashboard** -- summary stat cards with sparkline trends.
- **By Model** -- table of token counts and costs per model.
- **By Provider** -- same, grouped by provider (Anthropic, OpenAI, etc.).
- **By Project** -- same, grouped by project / working directory.
- **Timeline** -- sparkline charts for daily token volume and cost.

Each view supports five time ranges: Today, 7 days, 30 days, 90 days,
and 1 year.

### HTML Export

`oxtrack export` generates a self-contained HTML file with interactive
bar charts (via Chart.js) showing token usage and cost by model. Open it
in any browser or print to PDF.

---

## Schema Discovery

If a sync adapter fails with a schema error (e.g., after an OpenCode or Zed
update), use the inspect command to see the current table layout:

```sh
oxtrack inspect "%APPDATA%\opencode\opencode.db"
oxtrack inspect "%LOCALAPPDATA%\Zed\db\0-stable\1\db"
```

This prints all tables and their columns (no row data is shown). Use the
output to update the adapter SQL if needed.

---

## Data Storage

The aggregation database lives at:

| OS      | Path                                            |
| ------- | ----------------------------------------------- |
| Windows | `%APPDATA%\oxidetrack\usage.db`                 |
| Linux   | `~/.local/share/oxidetrack/usage.db`            |
| macOS   | `~/Library/Application Support/oxidetrack/usage.db` |

It is a plain SQLite file. You can query it directly:

```sh
sqlite3 ~/.local/share/oxidetrack/usage.db \
  "SELECT model, SUM(input_tokens + output_tokens) as tokens, SUM(cost_usd) as cost
   FROM usage_records GROUP BY model ORDER BY cost DESC;"
```

To reset all data, simply delete the file. It will be recreated on next sync.

---

## Building & Development

```sh
cargo build                    # debug build
cargo build --release          # release build (optimized, stripped)
cargo test                     # run all 28 tests
cargo clippy --all-targets     # lint checks
cargo fmt --check              # formatting check
```

### Project Structure

```
src/
  main.rs              CLI entry point (clap)
  config.rs            Config loading, pricing, project mapping
  db.rs                SQLite aggregation database (all SQL lives here)
  export.rs            HTML report builder
  app.rs               TUI application state
  sync/
    mod.rs             sync_all() orchestrator
    opencode.rs        OpenCode adapter
    zed.rs             Zed adapter
    copilot.rs         VS Code Copilot Chat adapter
  ui/
    mod.rs             Terminal setup, event loop, key handling
    draw.rs            All ratatui rendering (pure -- no I/O)
```

See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for detailed data flow
diagrams and design decisions.

---

## Contributing

Contributions are welcome. Please:

1. Run `cargo fmt` and `cargo clippy --all-targets` before submitting.
2. Add tests for new functionality (co-located `#[cfg(test)] mod tests`).
3. Keep `draw.rs` pure -- no database calls, no file I/O.
4. Keep all SQL in `db.rs`.
5. Never store conversation content or file contents in the database.

---

## License

This project is not yet licensed. A license will be added before the first
public release. If you intend to use this in production, please wait for a
license to be published or open an issue.
