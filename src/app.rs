use crate::config::Config;
use crate::db::{DailyUsage, Database, ModelRow, ProjectRow, ProviderRow, SourceRow, UsageSummary};
use ratatui::widgets::TableState;

pub const TABS: &[&str] = &[
    "Dashboard",
    "By Model",
    "By Provider",
    "By Project",
    "Timeline",
];

/// Time-range presets shown on the Dashboard stat cards
pub struct StatCard {
    pub label: &'static str,
    pub summary: UsageSummary,
}

pub struct App {
    pub config: Config,

    // Navigation
    pub selected_tab: usize,
    pub selected_range: usize, // index into RANGES
    pub table_state: TableState,

    // Stat cards (always 5: 1d / 7d / 30d / 90d / 365d)
    pub cards: Vec<StatCard>,

    // Tab-specific data (loaded for current range)
    pub models: Vec<ModelRow>,
    pub providers: Vec<ProviderRow>,
    pub projects: Vec<ProjectRow>,
    pub sources: Vec<SourceRow>,
    pub daily: Vec<DailyUsage>,

    // Status bar message
    pub status: String,
    pub should_quit: bool,
    /// Set to true after a sync to force a full terminal clear on the next frame.
    pub needs_clear: bool,
}

pub const RANGES: &[(&str, i64)] = &[
    ("1 day", 1),
    ("7 days", 7),
    ("30 days", 30),
    ("90 days", 90),
    ("1 year", 365),
];

impl App {
    pub fn new(config: Config, db: &Database) -> Self {
        let mut app = App {
            config,
            selected_tab: 0,
            selected_range: 2, // default: 30 days
            table_state: TableState::default(),
            cards: Vec::new(),
            models: Vec::new(),
            providers: Vec::new(),
            projects: Vec::new(),
            sources: Vec::new(),
            daily: Vec::new(),
            status: "Press ? for help  |  s = sync  |  e = export  |  q = quit".into(),
            should_quit: false,
            needs_clear: false,
        };
        app.reload(db);
        app
    }

    /// Re-query the database and populate all view data.
    pub fn reload(&mut self, db: &Database) {
        // Stat cards — always all 5 periods
        self.cards = vec![
            StatCard {
                label: "Today",
                summary: db.summary(1).unwrap_or_default(),
            },
            StatCard {
                label: "7 Days",
                summary: db.summary(7).unwrap_or_default(),
            },
            StatCard {
                label: "30 Days",
                summary: db.summary(30).unwrap_or_default(),
            },
            StatCard {
                label: "90 Days",
                summary: db.summary(90).unwrap_or_default(),
            },
            StatCard {
                label: "1 Year",
                summary: db.summary(365).unwrap_or_default(),
            },
        ];

        let days = RANGES[self.selected_range].1;

        self.models = db.by_model(days).unwrap_or_default();
        self.providers = db.by_provider(days).unwrap_or_default();
        self.projects = db.by_project(days).unwrap_or_default();
        self.sources = db.by_source(days).unwrap_or_default();
        self.daily = db.daily_usage(days).unwrap_or_default();

        // Reset table scroll on reload
        self.table_state.select(Some(0));
    }

    pub fn current_days(&self) -> i64 {
        RANGES[self.selected_range].1
    }

    pub fn current_range_label(&self) -> &str {
        RANGES[self.selected_range].0
    }

    // ── Navigation ────────────────────────────────────────────────────────────

    pub fn next_tab(&mut self) {
        self.selected_tab = (self.selected_tab + 1) % TABS.len();
        self.table_state.select(Some(0));
    }

    pub fn prev_tab(&mut self) {
        if self.selected_tab == 0 {
            self.selected_tab = TABS.len() - 1;
        } else {
            self.selected_tab -= 1;
        }
        self.table_state.select(Some(0));
    }

    pub fn next_range(&mut self, db: &Database) {
        self.selected_range = (self.selected_range + 1) % RANGES.len();
        self.reload(db);
    }

    pub fn prev_range(&mut self, db: &Database) {
        if self.selected_range == 0 {
            self.selected_range = RANGES.len() - 1;
        } else {
            self.selected_range -= 1;
        }
        self.reload(db);
    }

    /// Scroll the active table down
    pub fn table_next(&mut self) {
        let len = self.active_table_len();
        if len == 0 {
            return;
        }
        let i = self.table_state.selected().unwrap_or(0);
        self.table_state.select(Some((i + 1).min(len - 1)));
    }

    /// Scroll the active table up
    pub fn table_prev(&mut self) {
        let i = self.table_state.selected().unwrap_or(0);
        self.table_state.select(Some(i.saturating_sub(1)));
    }

    fn active_table_len(&self) -> usize {
        match self.selected_tab {
            1 => self.models.len(),
            2 => self.providers.len(),
            3 => self.projects.len(),
            _ => 0,
        }
    }
}

// ─── Formatting helpers (used by draw.rs) ────────────────────────────────────

pub fn fmt_tokens(n: i64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

pub fn fmt_cost(c: f64) -> String {
    if c < 0.001 {
        "$0.00".into()
    } else if c < 1.0 {
        format!("${:.4}", c)
    } else {
        format!("${:.2}", c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fmt_tokens_small() {
        assert_eq!(fmt_tokens(0), "0");
        assert_eq!(fmt_tokens(999), "999");
    }

    #[test]
    fn test_fmt_tokens_thousands() {
        assert_eq!(fmt_tokens(1_000), "1.0k");
        assert_eq!(fmt_tokens(12_345), "12.3k");
    }

    #[test]
    fn test_fmt_tokens_millions() {
        assert_eq!(fmt_tokens(1_000_000), "1.0M");
        assert_eq!(fmt_tokens(2_500_000), "2.5M");
    }

    #[test]
    fn test_fmt_cost_zero() {
        assert_eq!(fmt_cost(0.0), "$0.00");
        assert_eq!(fmt_cost(0.0005), "$0.00");
    }

    #[test]
    fn test_fmt_cost_small() {
        assert_eq!(fmt_cost(0.001), "$0.0010");
        assert_eq!(fmt_cost(0.1234), "$0.1234");
    }

    #[test]
    fn test_fmt_cost_large() {
        assert_eq!(fmt_cost(1.5), "$1.50");
        assert_eq!(fmt_cost(42.99), "$42.99");
    }
}
