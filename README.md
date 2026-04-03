# 🤖 Token Tracker (`tt`)

A lightweight TUI for tracking AI token usage across **OpenCode**, **Zed**, and **VS Code Copilot** on Windows (and Linux/macOS).

```
╔══════════════════════════════════════════════════════════════════╗
║ 🤖 Token Tracker  v0.1.0  |  OpenCode · Zed · Copilot           ║
╠══════════════════════════════════════════════════════════════════╣
║ [1 Dashboard] [2 By Model] [3 By Provider] [4 By Project] [5 →] ║
╠══════════╦══════════╦══════════╦══════════╦══════════════════════╣
║  Today   ║  7 Days  ║ 30 Days  ║ 90 Days  ║     1 Year           ║
║  12.4k   ║  84.2k   ║  340.1k  ║   1.2M   ║      4.8M            ║
║ ↑8k ↓4k  ║          ║          ║          ║                      ║
║  $0.19   ║  $1.26   ║  $5.10   ║  $18.00  ║     $72.00           ║
╚══════════╩══════════╩══════════╩══════════╩══════════════════════╝
```

---

## Features

- **5 time ranges** per view: Today / 7d / 30d / 90d / 1yr
- **5 tabs**: Dashboard · By Model · By Provider · By Project · Timeline
- **Sparkline** trend charts for daily token and cost history
- **Cost estimation** using configurable per-model pricing
- **Project detection** by mapping working-directory prefixes
- **HTML export** with interactive Chart.js bar chart (print to PDF from browser)
- **Schema inspector** (`tt inspect <path>`) to adapt to your DB layout
- Syncs are **incremental** — only new records are imported

---

## Installation

**Prerequisites**: Rust 1.78+ and Cargo.

```powershell
# Clone / copy this directory, then:
cd token-tracker
cargo build --release
# Binary: target\release\tt.exe
```

Add to PATH or copy to a directory already on PATH:

```powershell
Copy-Item target\release\tt.exe "$env:USERPROFILE\.cargo\bin\"
```

---

## Quick Start

```powershell
# 1. Sync OpenCode tokens
tt sync

# 2. Open TUI dashboard
tt

# 3. Export 30-day HTML report
tt export --output report.html --days 30
# Open report.html in browser → File → Print → Save as PDF
```

---

## Configuration

Config file is auto-created at first run:

| OS      | Path |
|---------|------|
| Windows | `%APPDATA%\token-tracker\config.toml` |
| Linux   | `~/.local/share/token-tracker/config.toml` |

```toml
[sources]
opencode = true
zed      = false   # set true once you verify the schema
copilot  = false   # requires GitHub org API token

# Override DB paths if auto-discovery fails:
# opencode_db = 'C:\Users\you\AppData\Roaming\opencode\opencode.db'
# zed_db      = 'C:\Users\you\AppData\Roaming\Zed\db\0-stable\1\db'

[projects]
# Map any path prefix → project name
'C:\Users\you\dev\my-saas'   = "My SaaS"
'C:\Users\you\dev\api'       = "API Service"
'C:\Users\you\dev\token-tracker' = "Token Tracker"

[pricing]
# USD per 1M tokens: [input, output]
# Built-in defaults cover most Anthropic + OpenAI models.
# Add custom / fine-tuned models here:
"my-fine-tuned-model" = [5.0, 15.0]
```

---

## Keyboard Shortcuts

| Key | Action |
|-----|--------|
| `Tab` / `→` | Next tab |
| `Shift+Tab` / `←` | Prev tab |
| `1`–`5` | Jump to tab |
| `↓` / `j` | Scroll table down |
| `↑` / `k` | Scroll table up |
| `]` or `+` | Next time range |
| `[` or `-` | Prev time range |
| `s` | Sync now |
| `e` | Export HTML report |
| `?` | Show key help in status bar |
| `q` / `Esc` | Quit |

---

## VS Code Copilot

Copilot doesn't expose a local token log. Two options:

1. **GitHub API** (org/enterprise plan required):
   ```
   GITHUB_TOKEN=ghp_xxx tt sync
   ```
   Set `sources.copilot = true` in config — implementation stub is in `src/sync/copilot.rs` (todo).

2. **Network proxy** (advanced): Run `mitmproxy` locally and intercept Copilot completions.  
   The response JSON contains `usage.total_tokens`.

For individual accounts, request counts via VS Code extension logs are the most reliable option.

---

## Discovering Your DB Schema

If sync fails with a schema error, run:

```powershell
tt inspect "%APPDATA%\opencode\opencode.db"
tt inspect "%APPDATA%\Zed\db\0-stable\1\db"
```

This prints all tables and sample rows. Then update the SQL in `src/sync/opencode.rs` or `src/sync/zed.rs` accordingly.

---

## Data Storage

Your aggregation database lives at:
- Windows: `%APPDATA%\token-tracker\usage.db`
- Linux: `~/.local/share/token-tracker/usage.db`

It is a plain SQLite file — query it directly with any SQLite tool.
