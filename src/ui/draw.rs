use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style, Stylize},
    symbols,
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Paragraph, Row, Sparkline, Table, Tabs, Wrap},
    Frame,
};

use crate::app::{fmt_cost, fmt_duration, fmt_tokens, App, TABS};
use crate::config::Config;

// ─── Palette ──────────────────────────────────────────────────────────────────

const C_ACCENT: Color = Color::Cyan;
const C_DIM: Color = Color::DarkGray;
const C_GOOD: Color = Color::Green;
const C_WARN: Color = Color::Yellow;
const C_HEAD: Color = Color::White;

// ─── Top-level render ─────────────────────────────────────────────────────────

pub fn render(frame: &mut Frame, app: &App) {
    let area = frame.area();

    // Layout: title bar | tab bar | content | status bar
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // title
            Constraint::Length(3), // tabs
            Constraint::Min(0),    // content
            Constraint::Length(1), // status
        ])
        .split(area);

    draw_title(frame, app, chunks[0]);
    draw_tabs(frame, app, chunks[1]);
    draw_content(frame, app, chunks[2]);
    draw_status(frame, app, chunks[3]);
}

// ─── Title bar ────────────────────────────────────────────────────────────────

fn draw_title(frame: &mut Frame, _app: &App, area: Rect) {
    let title = Paragraph::new(Line::from(vec![
        Span::styled(" OxideTrack", Style::default().fg(C_ACCENT).bold()),
        Span::styled(
            format!("  v{}  |  OpenCode", env!("CARGO_PKG_VERSION")),
            Style::default().fg(C_DIM),
        ),
    ]));
    frame.render_widget(title, area);
}

// ─── Tab bar ──────────────────────────────────────────────────────────────────

fn draw_tabs(frame: &mut Frame, app: &App, area: Rect) {
    let titles: Vec<Line> = TABS
        .iter()
        .enumerate()
        .map(|(i, t)| Line::from(format!(" {} {} ", i + 1, t)))
        .collect();

    let tabs = Tabs::new(titles)
        .block(Block::default().borders(Borders::BOTTOM))
        .select(app.selected_tab)
        .style(Style::default().fg(C_DIM))
        .highlight_style(
            Style::default()
                .fg(C_ACCENT)
                .add_modifier(Modifier::BOLD)
                .add_modifier(Modifier::UNDERLINED),
        );

    frame.render_widget(tabs, area);
}

// ─── Content dispatch ─────────────────────────────────────────────────────────

fn draw_content(frame: &mut Frame, app: &App, area: Rect) {
    match app.selected_tab {
        0 => draw_dashboard(frame, app, area),
        1 => draw_by_model(frame, app, area),
        2 => draw_by_provider(frame, app, area),
        3 => draw_by_project(frame, app, area),
        4 => draw_timeline(frame, app, area),
        5 => draw_sessions(frame, app, area),
        6 => draw_settings(frame, app, area),
        _ => {}
    }
}

// ─── Dashboard ────────────────────────────────────────────────────────────────

fn draw_dashboard(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(7), // stat cards
            Constraint::Min(0),    // sparkline + sources
        ])
        .split(area);

    // ── Stat cards ────────────────────────────────────────────────────────────
    let card_chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Ratio(1, 5),
            Constraint::Ratio(1, 5),
            Constraint::Ratio(1, 5),
            Constraint::Ratio(1, 5),
            Constraint::Ratio(1, 5),
        ])
        .split(rows[0]);

    for (i, card) in app.cards.iter().enumerate() {
        draw_stat_card(frame, card_chunks[i], card.label, &card.summary);
    }

    // ── Bottom row: sparkline (left) + source breakdown (right) ──────────────
    let bottom = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(65), Constraint::Percentage(35)])
        .split(rows[1]);

    draw_mini_sparkline(frame, app, bottom[0]);
    draw_source_breakdown(frame, app, bottom[1]);
}

fn draw_stat_card(frame: &mut Frame, area: Rect, label: &str, s: &crate::db::UsageSummary) {
    let token_color = if s.total_tokens > 0 { C_GOOD } else { C_DIM };
    let text = vec![
        Line::from(Span::styled(
            fmt_tokens(s.total_tokens),
            Style::default().fg(token_color).bold(),
        )),
        Line::from(Span::styled(
            format!(
                "↑{} ↓{}",
                fmt_tokens(s.input_tokens),
                fmt_tokens(s.output_tokens)
            ),
            Style::default().fg(C_DIM),
        )),
        Line::from(Span::styled(
            fmt_cost(s.cost_usd),
            Style::default().fg(C_WARN),
        )),
        Line::from(Span::styled(
            format!("{} reqs", s.request_count),
            Style::default().fg(C_DIM),
        )),
    ];

    let block = Block::default()
        .borders(Borders::ALL)
        .title(Span::styled(
            format!(" {} ", label),
            Style::default().fg(C_ACCENT).bold(),
        ))
        .border_style(Style::default().fg(C_DIM));

    let para = Paragraph::new(text).block(block).wrap(Wrap { trim: true });

    frame.render_widget(para, area);
}

fn draw_mini_sparkline(frame: &mut Frame, app: &App, area: Rect) {
    let data: Vec<u64> = app.daily.iter().map(|d| d.total_tokens as u64).collect();

    let max = data.iter().copied().max().unwrap_or(1);

    let title = format!(" Daily tokens — {} ", app.current_range_label());

    let sparkline = Sparkline::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(title)
                .border_style(Style::default().fg(C_DIM)),
        )
        .data(&data)
        .max(max)
        .style(Style::default().fg(C_ACCENT));

    frame.render_widget(sparkline, area);
}

fn draw_source_breakdown(frame: &mut Frame, app: &App, area: Rect) {
    let rows: Vec<Row> = app
        .sources
        .iter()
        .map(|s| {
            Row::new(vec![
                Cell::from(s.source.clone()).style(Style::default().fg(C_HEAD)),
                Cell::from(fmt_tokens(s.total_tokens)).style(Style::default().fg(C_GOOD)),
                Cell::from(fmt_cost(s.cost_usd)).style(Style::default().fg(C_WARN)),
            ])
        })
        .collect();

    let widths = [
        Constraint::Percentage(40),
        Constraint::Percentage(30),
        Constraint::Percentage(30),
    ];

    let header = Row::new(["Source", "Tokens", "Cost"])
        .style(Style::default().fg(C_ACCENT).bold())
        .bottom_margin(1);

    let table = Table::new(rows, widths).header(header).block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Sources ")
            .border_style(Style::default().fg(C_DIM)),
    );

    frame.render_widget(table, area);
}

// ─── By Model ─────────────────────────────────────────────────────────────────

fn draw_by_model(frame: &mut Frame, app: &App, area: Rect) {
    let header = Row::new([
        "Model", "Provider", "Tokens", "In Tkns", "Out Tkns", "In $", "Out $", "Total $", "Reqs",
        "Avg/Req",
    ])
    .style(Style::default().fg(C_ACCENT).bold())
    .bottom_margin(1);

    let rows: Vec<Row> = app
        .models
        .iter()
        .map(|m| {
            let avg_per_req = if m.request_count > 0 {
                fmt_tokens(m.total_tokens / m.request_count)
            } else {
                "—".to_string()
            };
            Row::new(vec![
                Cell::from(m.model.clone()).style(Style::default().fg(C_HEAD)),
                Cell::from(m.provider.clone()).style(Style::default().fg(C_DIM)),
                Cell::from(fmt_tokens(m.total_tokens)).style(Style::default().fg(C_GOOD)),
                Cell::from(fmt_tokens(m.input_tokens)).style(Style::default().fg(C_DIM)),
                Cell::from(fmt_tokens(m.output_tokens)).style(Style::default().fg(C_DIM)),
                Cell::from(fmt_cost(m.input_cost_usd)).style(Style::default().fg(C_DIM)),
                Cell::from(fmt_cost(m.output_cost_usd)).style(Style::default().fg(C_DIM)),
                Cell::from(fmt_cost(m.cost_usd)).style(Style::default().fg(C_WARN)),
                Cell::from(m.request_count.to_string()).style(Style::default().fg(C_DIM)),
                Cell::from(avg_per_req).style(Style::default().fg(C_DIM)),
            ])
        })
        .collect();

    let widths = [
        Constraint::Percentage(20), // Model
        Constraint::Percentage(9),  // Provider
        Constraint::Percentage(8),  // Tokens
        Constraint::Percentage(7),  // In Tkns
        Constraint::Percentage(7),  // Out Tkns
        Constraint::Percentage(8),  // In $
        Constraint::Percentage(8),  // Out $
        Constraint::Percentage(8),  // Total $
        Constraint::Percentage(6),  // Reqs
        Constraint::Percentage(8),  // Avg/Req
    ];

    let title = format!(" By Model — {} ", app.current_range_label());
    let table = Table::new(rows, widths)
        .header(header)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(title)
                .border_style(Style::default().fg(C_DIM)),
        )
        .highlight_style(Style::default().bg(Color::Rgb(45, 55, 72)).fg(Color::White))
        .highlight_symbol(symbols::scrollbar::VERTICAL.end);

    frame.render_stateful_widget(table, area, &mut app.table_state.clone());
}

// ─── By Provider ──────────────────────────────────────────────────────────────

fn draw_by_provider(frame: &mut Frame, app: &App, area: Rect) {
    let header = Row::new(["Provider", "Total Tokens", "Cost", "Requests"])
        .style(Style::default().fg(C_ACCENT).bold())
        .bottom_margin(1);

    let rows: Vec<Row> = app
        .providers
        .iter()
        .map(|p| {
            Row::new(vec![
                Cell::from(p.provider.clone()).style(Style::default().fg(C_HEAD)),
                Cell::from(fmt_tokens(p.total_tokens)).style(Style::default().fg(C_GOOD)),
                Cell::from(fmt_cost(p.cost_usd)).style(Style::default().fg(C_WARN)),
                Cell::from(p.request_count.to_string()).style(Style::default().fg(C_DIM)),
            ])
        })
        .collect();

    let widths = [
        Constraint::Percentage(30),
        Constraint::Percentage(25),
        Constraint::Percentage(25),
        Constraint::Percentage(20),
    ];

    let title = format!(" By Provider — {} ", app.current_range_label());
    let table = Table::new(rows, widths)
        .header(header)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(title)
                .border_style(Style::default().fg(C_DIM)),
        )
        .highlight_style(Style::default().bg(Color::Rgb(45, 55, 72)).fg(Color::White));

    frame.render_stateful_widget(table, area, &mut app.table_state.clone());
}

// ─── By Project ───────────────────────────────────────────────────────────────

fn draw_by_project(frame: &mut Frame, app: &App, area: Rect) {
    let header = Row::new(["Project", "Total Tokens", "Cost", "Requests"])
        .style(Style::default().fg(C_ACCENT).bold())
        .bottom_margin(1);

    let rows: Vec<Row> = app
        .projects
        .iter()
        .map(|p| {
            Row::new(vec![
                Cell::from(p.project.clone()).style(Style::default().fg(C_HEAD)),
                Cell::from(fmt_tokens(p.total_tokens)).style(Style::default().fg(C_GOOD)),
                Cell::from(fmt_cost(p.cost_usd)).style(Style::default().fg(C_WARN)),
                Cell::from(p.request_count.to_string()).style(Style::default().fg(C_DIM)),
            ])
        })
        .collect();

    let widths = [
        Constraint::Percentage(40),
        Constraint::Percentage(20),
        Constraint::Percentage(20),
        Constraint::Percentage(20),
    ];

    let title = format!(" By Project — {} ", app.current_range_label());
    let table = Table::new(rows, widths)
        .header(header)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(title)
                .border_style(Style::default().fg(C_DIM)),
        )
        .highlight_style(Style::default().bg(Color::Rgb(45, 55, 72)).fg(Color::White));

    frame.render_stateful_widget(table, area, &mut app.table_state.clone());
}

// ─── Timeline ─────────────────────────────────────────────────────────────────

fn draw_timeline(frame: &mut Frame, app: &App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage(40),
            Constraint::Percentage(30),
            Constraint::Percentage(30),
        ])
        .split(area);

    // Token sparkline
    let token_data: Vec<u64> = app.daily.iter().map(|d| d.total_tokens as u64).collect();
    let token_max = token_data.iter().copied().max().unwrap_or(1);

    let token_sparkline = Sparkline::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!(" Tokens per day — {} ", app.current_range_label()))
                .border_style(Style::default().fg(C_DIM)),
        )
        .data(&token_data)
        .max(token_max)
        .style(Style::default().fg(C_ACCENT));

    frame.render_widget(token_sparkline, chunks[0]);

    // Cost sparkline
    // Scale cost to integers (microdollars) for Sparkline
    let cost_data: Vec<u64> = app
        .daily
        .iter()
        .map(|d| (d.cost_usd * 1_000_000.0) as u64)
        .collect();
    let cost_max = cost_data.iter().copied().max().unwrap_or(1);

    let cost_sparkline = Sparkline::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Cost per day (scaled) ")
                .border_style(Style::default().fg(C_DIM)),
        )
        .data(&cost_data)
        .max(cost_max)
        .style(Style::default().fg(C_WARN));

    frame.render_widget(cost_sparkline, chunks[1]);

    // Hourly heatmap sparkline (24 buckets: hours 0-23)
    let hourly_data: Vec<u64> = app.hourly.iter().map(|b| b.total_tokens as u64).collect();
    let hourly_max = hourly_data.iter().copied().max().unwrap_or(1);

    let hourly_sparkline = Sparkline::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Tokens by hour-of-day (0h → 23h) ")
                .border_style(Style::default().fg(C_DIM)),
        )
        .data(&hourly_data)
        .max(hourly_max)
        .style(Style::default().fg(C_GOOD));

    frame.render_widget(hourly_sparkline, chunks[2]);
}

// ─── Sessions ─────────────────────────────────────────────────────────────────

fn draw_sessions(frame: &mut Frame, app: &App, area: Rect) {
    let header = Row::new([
        "Session ID",
        "Project",
        "Model",
        "Tokens",
        "Cost",
        "Duration",
        "Reqs",
        "Started",
    ])
    .style(Style::default().fg(C_ACCENT).bold())
    .bottom_margin(1);

    let rows: Vec<Row> = app
        .sessions
        .iter()
        .map(|s| {
            // Show only the last 8 chars of the session ID for brevity
            let short_id = if s.source_session_id.len() > 8 {
                s.source_session_id[s.source_session_id.len() - 8..].to_string()
            } else {
                s.source_session_id.clone()
            };

            // Format started_at as "MM-DD HH:MM"
            let started = if s.started_at.len() >= 16 {
                // "YYYY-MM-DDTHH:MM" → "MM-DD HH:MM"
                let no_tz = &s.started_at[..16]; // "YYYY-MM-DDTHH:MM"
                format!("{} {}", &no_tz[5..10], &no_tz[11..16])
            } else {
                s.started_at.clone()
            };

            let project = s.project.clone().unwrap_or_else(|| "Unknown".to_string());

            Row::new(vec![
                Cell::from(short_id).style(Style::default().fg(C_DIM)),
                Cell::from(project).style(Style::default().fg(C_HEAD)),
                Cell::from(s.primary_model.clone()).style(Style::default().fg(C_DIM)),
                Cell::from(fmt_tokens(s.total_tokens)).style(Style::default().fg(C_GOOD)),
                Cell::from(fmt_cost(s.cost_usd)).style(Style::default().fg(C_WARN)),
                Cell::from(fmt_duration(s.duration_secs)).style(Style::default().fg(C_DIM)),
                Cell::from(s.request_count.to_string()).style(Style::default().fg(C_DIM)),
                Cell::from(started).style(Style::default().fg(C_DIM)),
            ])
        })
        .collect();

    let widths = [
        Constraint::Percentage(10), // Session ID (short)
        Constraint::Percentage(18), // Project
        Constraint::Percentage(20), // Model
        Constraint::Percentage(8),  // Tokens
        Constraint::Percentage(9),  // Cost
        Constraint::Percentage(9),  // Duration
        Constraint::Percentage(6),  // Reqs
        Constraint::Percentage(13), // Started
    ];

    let title = format!(" Sessions — {} ", app.current_range_label());
    let table = Table::new(rows, widths)
        .header(header)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(title)
                .border_style(Style::default().fg(C_DIM)),
        )
        .highlight_style(Style::default().bg(Color::Rgb(45, 55, 72)).fg(Color::White))
        .highlight_symbol(symbols::scrollbar::VERTICAL.end);

    frame.render_stateful_widget(table, area, &mut app.table_state.clone());
}

// ─── Settings ─────────────────────────────────────────────────────────────────

fn draw_settings(frame: &mut Frame, app: &App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(0),    // settings list
            Constraint::Length(5), // info + commands
        ])
        .split(area);

    draw_settings_list(frame, app, chunks[0]);
    draw_settings_info(frame, app, chunks[1]);
}

fn draw_settings_list(frame: &mut Frame, app: &App, area: Rect) {
    let dirty_marker = if app.settings_dirty { " *" } else { "" };
    let title = format!(" Settings{} ", dirty_marker);

    // Build settings items: 0 = OpenCode toggle, 1 = Report path
    let items: Vec<(String, String, &str)> = vec![
        (
            "OpenCode sync".to_string(),
            if app.config.sources.opencode {
                "[ON]".to_string()
            } else {
                "[OFF]".to_string()
            },
            "Source: OpenCode SQLite database",
        ),
        (
            "Report path".to_string(),
            app.config
                .export_path
                .clone()
                .unwrap_or_else(|| "(default)".to_string()),
            "HTML export file path",
        ),
    ];

    let rows: Vec<Row> = items
        .iter()
        .enumerate()
        .map(|(i, (label, value, desc))| {
            let is_selected = i == app.settings_selected;
            let is_editing = is_selected && app.settings_editing;

            let marker = if is_selected { "> " } else { "  " };

            let display_value = if is_editing {
                format!("{}|", app.settings_edit_buffer)
            } else {
                value.clone()
            };

            let label_style = if is_selected {
                Style::default().fg(C_ACCENT).bold()
            } else {
                Style::default().fg(C_HEAD)
            };

            let value_style = if is_editing {
                Style::default().fg(Color::White).bg(Color::Rgb(45, 55, 72))
            } else if value.contains("ON") {
                Style::default().fg(C_GOOD)
            } else if value.contains("OFF") || value.contains("N/A") {
                Style::default().fg(C_DIM)
            } else {
                Style::default().fg(C_WARN)
            };

            Row::new(vec![
                Cell::from(format!("{}{}", marker, label)).style(label_style),
                Cell::from(display_value).style(value_style),
                Cell::from(*desc).style(Style::default().fg(C_DIM)),
            ])
        })
        .collect();

    let widths = [
        Constraint::Percentage(30),
        Constraint::Percentage(25),
        Constraint::Percentage(45),
    ];

    // Informational rows
    let mut all_rows = rows;
    all_rows.push(Row::new(vec![
        Cell::from("  Zed sync").style(Style::default().fg(C_DIM)),
        Cell::from("[N/A]").style(Style::default().fg(C_DIM)),
        Cell::from("Not available (no token data in Zed's DB)").style(Style::default().fg(C_DIM)),
    ]));
    all_rows.push(Row::new(vec![
        Cell::from("  Pricing source").style(Style::default().fg(C_DIM)),
        Cell::from("models.dev").style(Style::default().fg(C_DIM)),
        Cell::from("Auto-refreshed on sync; overrides in config.toml [pricing]")
            .style(Style::default().fg(C_DIM)),
    ]));

    let header = Row::new(["Setting", "Value", "Description"])
        .style(Style::default().fg(C_ACCENT).bold())
        .bottom_margin(1);

    let table = Table::new(all_rows, widths).header(header).block(
        Block::default()
            .borders(Borders::ALL)
            .title(title)
            .border_style(Style::default().fg(C_DIM)),
    );

    frame.render_widget(table, area);
}

fn draw_settings_info(frame: &mut Frame, app: &App, area: Rect) {
    let config_path = Config::default_config_path();
    let db_path = app.config.data_dir().join("usage.db");
    let export_path = app.config.export_file_path();

    let info_text = vec![
        Line::from(vec![
            Span::styled("  Config: ", Style::default().fg(C_DIM)),
            Span::styled(
                config_path.display().to_string(),
                Style::default().fg(C_HEAD),
            ),
            Span::styled("  |  DB: ", Style::default().fg(C_DIM)),
            Span::styled(db_path.display().to_string(), Style::default().fg(C_HEAD)),
            Span::styled("  |  Export: ", Style::default().fg(C_DIM)),
            Span::styled(
                export_path.display().to_string(),
                Style::default().fg(C_HEAD),
            ),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  Space=toggle  Enter=edit  Esc=cancel  w=save  j/k=navigate  ",
                Style::default().fg(C_DIM),
            ),
            Span::styled(
                format!("v{}", env!("CARGO_PKG_VERSION")),
                Style::default().fg(C_ACCENT),
            ),
        ]),
    ];

    let para = Paragraph::new(info_text).block(
        Block::default()
            .borders(Borders::TOP)
            .border_style(Style::default().fg(C_DIM)),
    );

    frame.render_widget(para, area);
}

// ─── Status bar ───────────────────────────────────────────────────────────────

fn draw_status(frame: &mut Frame, app: &App, area: Rect) {
    let status = Paragraph::new(Line::from(vec![
        Span::styled(" ", Style::default()),
        Span::styled(&app.status, Style::default().fg(C_DIM)),
    ]));
    frame.render_widget(status, area);
}
