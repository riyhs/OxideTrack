use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style, Stylize},
    symbols,
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Paragraph, Row, Sparkline, Table, Tabs, Wrap},
    Frame,
};

use crate::app::{fmt_cost, fmt_tokens, App, TABS};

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
        Span::styled(" 🦀 OxideTrack", Style::default().fg(C_ACCENT).bold()),
        Span::styled(
            format!(
                "  v{}  |  OpenCode · Zed · Copilot",
                env!("CARGO_PKG_VERSION")
            ),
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
        "Model", "Provider", "Total", "Input", "Output", "Cost", "Reqs",
    ])
    .style(Style::default().fg(C_ACCENT).bold())
    .bottom_margin(1);

    let rows: Vec<Row> = app
        .models
        .iter()
        .map(|m| {
            Row::new(vec![
                Cell::from(m.model.clone()).style(Style::default().fg(C_HEAD)),
                Cell::from(m.provider.clone()).style(Style::default().fg(C_DIM)),
                Cell::from(fmt_tokens(m.total_tokens)).style(Style::default().fg(C_GOOD)),
                Cell::from(fmt_tokens(m.input_tokens)).style(Style::default().fg(C_DIM)),
                Cell::from(fmt_tokens(m.output_tokens)).style(Style::default().fg(C_DIM)),
                Cell::from(fmt_cost(m.cost_usd)).style(Style::default().fg(C_WARN)),
                Cell::from(m.request_count.to_string()).style(Style::default().fg(C_DIM)),
            ])
        })
        .collect();

    let widths = [
        Constraint::Percentage(28),
        Constraint::Percentage(12),
        Constraint::Percentage(10),
        Constraint::Percentage(10),
        Constraint::Percentage(10),
        Constraint::Percentage(10),
        Constraint::Percentage(8),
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
        .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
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
}

// ─── Status bar ───────────────────────────────────────────────────────────────

fn draw_status(frame: &mut Frame, app: &App, area: Rect) {
    let status = Paragraph::new(Line::from(vec![
        Span::styled(" ", Style::default()),
        Span::styled(&app.status, Style::default().fg(C_DIM)),
    ]));
    frame.render_widget(status, area);
}
