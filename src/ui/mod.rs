pub mod draw;

use anyhow::Result;
use crossterm::{
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};
use std::io::{self, Stdout};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::task::JoinHandle;

use crate::app::App;
use crate::config::Config;
use crate::db::Database;
use crate::export;

/// Lock the database mutex, recovering from poison if a sync thread panicked.
/// A poisoned mutex still contains valid data -- the sync simply didn't finish.
fn lock_db(db: &Mutex<Database>) -> MutexGuard<'_, Database> {
    db.lock().unwrap_or_else(|poisoned| {
        eprintln!("warn: database mutex was poisoned (sync thread panicked); recovering");
        poisoned.into_inner()
    })
}

pub async fn run(config: Config, db: Database) -> Result<()> {
    let db = Arc::new(Mutex::new(db));
    let mut app = {
        let db = lock_db(&db);
        App::new(config, &db)
    };

    let mut terminal = setup_terminal()?;

    // Kick off an auto-sync in the background immediately on startup.
    let startup_sync: Option<JoinHandle<anyhow::Result<usize>>> = {
        let cfg = app.config.clone();
        let db_arc = Arc::clone(&db);
        app.status = "Auto-syncing on startup...".into();
        Some(tokio::task::spawn_blocking(move || {
            let db = lock_db(&db_arc);
            crate::sync::sync_all(&cfg, &db)
        }))
    };

    let result = event_loop(&mut terminal, &mut app, Arc::clone(&db), startup_sync).await;

    restore_terminal(&mut terminal)?;
    result
}

fn setup_terminal() -> Result<Terminal<CrosstermBackend<Stdout>>> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let terminal = Terminal::new(backend)?;
    Ok(terminal)
}

fn restore_terminal(terminal: &mut Terminal<CrosstermBackend<Stdout>>) -> Result<()> {
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    Ok(())
}

async fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    app: &mut App,
    db: Arc<Mutex<Database>>,
    mut startup_sync: Option<JoinHandle<anyhow::Result<usize>>>,
) -> Result<()> {
    loop {
        // Poll startup auto-sync handle (non-blocking).
        if let Some(handle) = startup_sync.as_ref() {
            if handle.is_finished() {
                let handle = startup_sync.take().unwrap();
                match handle.await {
                    Ok(Ok(n)) => {
                        let db = lock_db(&db);
                        app.reload(&db);
                        app.status = format!("Auto-sync complete: {} new records", n);
                        app.needs_clear = true;
                    }
                    Ok(Err(e)) => app.status = format!("Auto-sync error: {:#}", e),
                    Err(e) => app.status = format!("Auto-sync task error: {:#}", e),
                }
            }
        }

        // After a sync the terminal buffer may be stale; clear once and repaint.
        if app.needs_clear {
            terminal.clear()?;
            app.needs_clear = false;
        }

        terminal.draw(|frame| draw::render(frame, app))?;

        if !event::poll(Duration::from_millis(200))? {
            continue;
        }

        if let Event::Key(key) = event::read()? {
            // Only handle key-press events; crossterm also fires Release/Repeat
            // on some platforms which would double every navigation action.
            if key.kind != KeyEventKind::Press {
                continue;
            }
            handle_key(app, key, Arc::clone(&db), terminal).await?;
        }

        if app.should_quit {
            break;
        }
    }
    Ok(())
}

async fn handle_key(
    app: &mut App,
    key: KeyEvent,
    db: Arc<Mutex<Database>>,
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
) -> Result<()> {
    // Ctrl-C always quits
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        app.should_quit = true;
        return Ok(());
    }

    // ── Settings editing mode ─────────────────────────────────────────────────
    // When editing a text field in Settings, keys go to the edit buffer
    if app.selected_tab == 6 && app.settings_editing {
        match key.code {
            KeyCode::Esc => {
                app.settings_cancel_edit();
                app.status = "Edit cancelled".into();
            }
            KeyCode::Enter => {
                if let Some(err) = app.settings_confirm_edit() {
                    app.status = format!("Error: {}", err);
                } else {
                    app.status = "Value updated (press w to save)".into();
                }
            }
            KeyCode::Backspace => {
                app.settings_edit_buffer.pop();
            }
            KeyCode::Char(c) => {
                app.settings_edit_buffer.push(c);
            }
            _ => {}
        }
        return Ok(());
    }

    // ── Settings tab navigation ───────────────────────────────────────────────
    if app.selected_tab == 6 {
        match key.code {
            KeyCode::Char('q') => app.should_quit = true,
            KeyCode::Esc => {
                // Cancel pending confirmations if armed, otherwise quit
                if app.settings_reset_pending {
                    app.settings_reset_pending = false;
                    app.status = "Reset cancelled".into();
                } else if app.settings_delete_price_pending.is_some() {
                    app.settings_delete_price_pending = None;
                    app.status = "Delete cancelled".into();
                } else {
                    app.should_quit = true;
                }
            }
            KeyCode::Tab | KeyCode::Right => {
                app.clear_pending();
                app.next_tab();
            }
            KeyCode::BackTab | KeyCode::Left => {
                app.clear_pending();
                app.prev_tab();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                app.clear_pending();
                if app.settings_selected < App::SETTINGS_COUNT - 1 {
                    app.settings_selected += 1;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                app.clear_pending();
                app.settings_selected = app.settings_selected.saturating_sub(1);
            }
            KeyCode::Char(' ') => {
                app.settings_toggle();
                if app.settings_dirty {
                    app.status = "Setting toggled (press w to save)".into();
                }
            }
            KeyCode::Enter => {
                match app.settings_selected {
                    3 => {
                        // Reset DB — two-step confirmation
                        if app.settings_reset_pending {
                            // Second Enter: execute
                            app.settings_reset_pending = false;
                            let reset_result = {
                                let db = lock_db(&db);
                                db.reset_records()
                            };
                            match reset_result {
                                Ok(n) => {
                                    let db = lock_db(&db);
                                    app.reload(&db);
                                    app.needs_clear = true;
                                    app.status = format!("DB reset: {} records deleted", n);
                                }
                                Err(e) => app.status = format!("Reset error: {:#}", e),
                            }
                        } else {
                            // First Enter: arm
                            app.settings_reset_pending = true;
                            app.status =
                                "CONFIRM: press Enter again to delete ALL records, Esc to cancel"
                                    .into();
                        }
                    }
                    _ => {
                        if app.settings_delete_price_pending.is_some() && app.settings_selected == 4
                        {
                            if let Some(err) = app.settings_confirm_edit() {
                                app.status = format!("Error: {}", err);
                            } else {
                                app.status = "Override deleted (press w to save)".into();
                            }
                        } else if app.settings_start_edit() {
                            let hint = if app.settings_selected == 4 {
                                "Format: model:in$/1M:out$/1M  |  delete:model  Enter=confirm  Esc=cancel"
                            } else if app.settings_selected == 2 {
                                "Enter hours (-12 to +14) or 'local', Enter=confirm  Esc=cancel"
                            } else {
                                "Editing... Enter=confirm  Esc=cancel"
                            };
                            app.status = hint.into();
                        }
                    }
                }
            }
            KeyCode::Char('w') => match app.settings_save() {
                Ok(()) => app.status = "Settings saved to config.toml".into(),
                Err(e) => app.status = format!("Save error: {:#}", e),
            },
            // Allow tab number shortcuts from settings
            KeyCode::Char('1') => {
                app.clear_pending();
                app.selected_tab = 0;
                app.table_state.select(Some(0));
            }
            KeyCode::Char('2') => {
                app.clear_pending();
                app.selected_tab = 1;
                app.table_state.select(Some(0));
            }
            KeyCode::Char('3') => {
                app.clear_pending();
                app.selected_tab = 2;
                app.table_state.select(Some(0));
            }
            KeyCode::Char('4') => {
                app.clear_pending();
                app.selected_tab = 3;
                app.table_state.select(Some(0));
            }
            KeyCode::Char('5') => {
                app.clear_pending();
                app.selected_tab = 4;
                app.table_state.select(Some(0));
            }
            KeyCode::Char('6') => {
                app.clear_pending();
                app.selected_tab = 5;
                app.table_state.select(Some(0));
            }
            KeyCode::Char('7') => {} // already on settings
            KeyCode::Char('s') => {
                app.status = "Syncing...".into();
                terminal.draw(|frame| draw::render(frame, app)).ok();
                let cfg = app.config.clone();
                let db_arc = Arc::clone(&db);
                let result = tokio::task::spawn_blocking(move || {
                    let db = lock_db(&db_arc);
                    crate::sync::sync_all(&cfg, &db)
                })
                .await;
                match result {
                    Ok(Ok(n)) => {
                        let db = lock_db(&db);
                        app.reload(&db);
                        app.status = format!("Sync complete: {} new records", n);
                        app.needs_clear = true;
                    }
                    Ok(Err(e)) => app.status = format!("Sync error: {:#}", e),
                    Err(e) => app.status = format!("Task error: {:#}", e),
                }
            }
            KeyCode::Char('?') => {
                app.status =
                    "Settings: j/k nav  Space toggle  Enter=edit/action  w save  q quit".into();
            }
            _ => {}
        }
        return Ok(());
    }

    // ── Normal mode (tabs 0-5) ────────────────────────────────────────────────
    match key.code {
        // Quit
        KeyCode::Char('q') | KeyCode::Esc => app.should_quit = true,

        // Tab navigation
        KeyCode::Tab | KeyCode::Right => app.next_tab(),
        KeyCode::BackTab | KeyCode::Left => app.prev_tab(),
        KeyCode::Char('1') => {
            app.selected_tab = 0;
            app.table_state.select(Some(0));
        }
        KeyCode::Char('2') => {
            app.selected_tab = 1;
            app.table_state.select(Some(0));
        }
        KeyCode::Char('3') => {
            app.selected_tab = 2;
            app.table_state.select(Some(0));
        }
        KeyCode::Char('4') => {
            app.selected_tab = 3;
            app.table_state.select(Some(0));
        }
        KeyCode::Char('5') => {
            app.selected_tab = 4;
            app.table_state.select(Some(0));
        }
        KeyCode::Char('6') => {
            app.selected_tab = 5;
            app.table_state.select(Some(0));
        }
        KeyCode::Char('7') => {
            app.selected_tab = 6;
        }

        // Table row navigation
        KeyCode::Down | KeyCode::Char('j') => app.table_next(),
        KeyCode::Up | KeyCode::Char('k') => app.table_prev(),

        // Time-range cycling (for tabs 1-4)
        KeyCode::Char(']') | KeyCode::Char('+') => {
            let db = lock_db(&db);
            app.next_range(&db);
            app.status = format!("Range: {}", app.current_range_label());
        }
        KeyCode::Char('[') | KeyCode::Char('-') => {
            let db = lock_db(&db);
            app.prev_range(&db);
            app.status = format!("Range: {}", app.current_range_label());
        }

        // Sync
        KeyCode::Char('s') => {
            app.status = "Syncing...".into();
            // Draw the "Syncing..." status immediately before blocking
            terminal.draw(|frame| draw::render(frame, app)).ok();
            let cfg = app.config.clone();
            let db_arc = Arc::clone(&db);
            // Run sync in a blocking thread so the UI stays responsive
            let result = tokio::task::spawn_blocking(move || {
                let db = lock_db(&db_arc);
                crate::sync::sync_all(&cfg, &db)
            })
            .await;

            match result {
                Ok(Ok(n)) => {
                    let db = lock_db(&db);
                    app.reload(&db);
                    app.status = format!("Sync complete: {} new records", n);
                    app.needs_clear = true;
                }
                Ok(Err(e)) => app.status = format!("Sync error: {:#}", e),
                Err(e) => app.status = format!("Task error: {:#}", e),
            }
        }

        // Export HTML
        KeyCode::Char('e') => {
            let days = app.current_days();
            let output = app.config.export_file_path();
            // Ensure parent directory exists
            if let Some(parent) = output.parent() {
                std::fs::create_dir_all(parent).ok();
            }
            let cfg = app.config.clone();
            let db = lock_db(&db);
            match export::build_report(&db, &cfg, days)
                .and_then(|r| export::write_html(&r, &output))
            {
                Ok(_) => app.status = format!("Exported -> {}", output.display()),
                Err(e) => app.status = format!("Export error: {:#}", e),
            }
        }

        // Export CSV
        KeyCode::Char('c') => {
            let days = app.current_days();
            let output = {
                let base = app.config.export_file_path();
                base.with_extension("csv")
            };
            if let Some(parent) = output.parent() {
                std::fs::create_dir_all(parent).ok();
            }
            let cfg = app.config.clone();
            let db = lock_db(&db);
            match export::write_csv(&db, &cfg, days, &output) {
                Ok(_) => app.status = format!("CSV exported -> {}", output.display()),
                Err(e) => app.status = format!("CSV export error: {:#}", e),
            }
        }

        // Help toggle
        KeyCode::Char('?') => {
            app.status =
                "Keys: Tab/1-7 tabs  j/k rows  []/+- range  s sync  e export  c csv  q quit".into();
        }

        _ => {}
    }
    Ok(())
}
