# PREFERENCES

> Agent: always apply these. They override defaults.

## Code Style

- Rust 2021 edition, enforced by `cargo fmt`
- 4-space indentation, 100-column max line width
- `anyhow::Result` everywhere, no custom error enums yet
- Import order: `mod` decls -> `std`/external crates -> blank line -> `crate::`/`super::`
- Specific imports, never globs (`use anyhow::{Context, Result};`)
- Trailing commas in multi-line expressions
- Section dividers: `// --- Title ---` with optional Unicode box-drawing

## Tests

- Co-located `#[cfg(test)] mod tests` inside each source file
- Integration tests in `tests/` directory
- Use in-memory SQLite (`:memory:`) for DB tests
- Test names: `test_<function>_<scenario>` (e.g., `test_calc_cost_unknown_model`)

## Communication

- Lead with the result, not the process
- Short responses unless asked for detail
- Show diffs not full files when making changes
- Reference code locations as `file_path:line_number`

## Workflow

- Run `cargo build` at session start to verify clean state
- Run `cargo clippy --all-targets --all-features` and fix all warnings
- Run `cargo fmt --check` before declaring done
- Always run tests before declaring done
- Batch clarifying questions -- ask all at once upfront

## Shell (Windows PowerShell)

- Never use `&&` -- use `;` or separate commands
- Use `powershell -ExecutionPolicy Bypass` for ps1 scripts
- Path separator: `\` on Windows but `/` in Rust code

## Personal

- Prefer `&str` over `String` when borrowing suffices
- Prefer iterators over manual loops
- Minimize `.clone()` -- borrow where possible
