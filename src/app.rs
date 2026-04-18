use crate::config::Config;
use crate::db::{
    DailyUsage, Database, HourlyBucket, ModelRow, ProjectRow, ProviderRow, SessionRow, SourceRow,
    UsageSummary,
};
use ratatui::widgets::TableState;

pub const TABS: &[&str] = &[
    "Dashboard",
    "By Model",
    "By Provider",
    "By Project",
    "Timeline",
    "Sessions",
    "Settings",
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
    pub sessions: Vec<SessionRow>,
    pub hourly: Vec<HourlyBucket>,

    // Settings tab state
    /// Currently selected settings item index (0-4)
    pub settings_selected: usize,
    /// Whether we're in editing mode for a text field
    pub settings_editing: bool,
    /// Buffer for the text being edited
    pub settings_edit_buffer: String,
    /// Whether settings have unsaved changes
    pub settings_dirty: bool,
    /// Pending "Reset DB" confirmation — first Enter arms, second Enter executes
    pub settings_reset_pending: bool,
    /// Pending "Delete price override" confirmation — stores the model name to delete
    pub settings_delete_price_pending: Option<String>,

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
            sessions: Vec::new(),
            hourly: Vec::new(),
            settings_selected: 0,
            settings_editing: false,
            settings_edit_buffer: String::new(),
            settings_dirty: false,
            settings_reset_pending: false,
            settings_delete_price_pending: None,
            status: "Press ? for help  |  s = sync  |  e = export  |  c = csv  |  q = quit".into(),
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

        self.models = db
            .by_model(days)
            .unwrap_or_default()
            .into_iter()
            .map(|mut m| {
                let [in_price, out_price] = self.config.model_pricing(&m.model);
                m.input_cost_usd = (m.input_tokens as f64 / 1_000_000.0) * in_price;
                m.output_cost_usd = (m.output_tokens as f64 / 1_000_000.0) * out_price;
                m
            })
            .collect();
        self.providers = db.by_provider(days).unwrap_or_default();
        self.projects = db.by_project(days).unwrap_or_default();
        self.sources = db.by_source(days).unwrap_or_default();
        self.daily = db
            .daily_usage(days, self.config.timezone_offset_hours)
            .unwrap_or_default();
        self.sessions = db.by_session(days).unwrap_or_default();
        self.hourly = db
            .hourly_usage(days, self.config.timezone_offset_hours)
            .unwrap_or_default();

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

    /// Clear all pending confirmation prompts.
    pub fn clear_pending(&mut self) {
        self.settings_reset_pending = false;
        self.settings_delete_price_pending = None;
    }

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
            5 => self.sessions.len(),
            _ => 0,
        }
    }

    // ── Settings ──────────────────────────────────────────────────────────────

    /// Total number of navigable settings items:
    /// 0 = OpenCode sync toggle, 1 = Report path, 2 = Timezone, 3 = Reset DB, 4 = Price override.
    pub const SETTINGS_COUNT: usize = 5;

    /// Toggle a boolean setting at the current index.
    pub fn settings_toggle(&mut self) {
        if self.settings_selected == 0 {
            self.config.sources.opencode = !self.config.sources.opencode;
            self.settings_dirty = true;
        }
        // items 1-3 use Enter, not Space
    }

    /// Begin editing a text field at the current index.
    /// Returns false if the current item is not a text field.
    pub fn settings_start_edit(&mut self) -> bool {
        match self.settings_selected {
            1 => {
                self.settings_edit_buffer = self.config.export_path.clone().unwrap_or_default();
                self.settings_editing = true;
                true
            }
            2 => {
                self.settings_edit_buffer = self
                    .config
                    .timezone_offset_hours
                    .map(|h| h.to_string())
                    .unwrap_or_else(|| "local".to_string());
                self.settings_editing = true;
                true
            }
            4 => {
                self.settings_edit_buffer = String::new();
                self.settings_editing = true;
                true
            }
            _ => false, // booleans / actions use Space or Enter directly
        }
    }

    /// Cancel the current edit, discarding changes.
    pub fn settings_cancel_edit(&mut self) {
        self.settings_editing = false;
        self.settings_edit_buffer.clear();
    }

    /// Confirm the current edit, writing the buffer value into config.
    ///
    /// Returns `Some(&'static str)` with an error message on validation failure,
    /// or `None` on success.
    pub fn settings_confirm_edit(&mut self) -> Option<&'static str> {
        let val = self.settings_edit_buffer.trim().to_string();
        match self.settings_selected {
            1 => {
                self.config.export_path = if val.is_empty() { None } else { Some(val) };
                self.settings_dirty = true;
            }
            2 => {
                // Parse timezone offset: "local" or integer hours
                if val.eq_ignore_ascii_case("local") {
                    self.config.timezone_offset_hours = None;
                    self.settings_dirty = true;
                } else if let Ok(offset) = val.parse::<i32>() {
                    if !(-12..=14).contains(&offset) {
                        self.settings_editing = false;
                        self.settings_edit_buffer.clear();
                        return Some("Offset must be between -12 and +14 (or 'local')");
                    }
                    self.config.timezone_offset_hours = Some(offset);
                    self.settings_dirty = true;
                } else {
                    self.settings_editing = false;
                    self.settings_edit_buffer.clear();
                    return Some("Enter hours (-12 to +14) or 'local'");
                }
            }
            4 => {
                // Execute pending delete confirmation (triggered by Enter when not editing)
                if let Some(model_name) = self.settings_delete_price_pending.take() {
                    self.config.remove_price_override(&model_name);
                    self.settings_dirty = true;
                    return None;
                }

                let val = val.trim().to_string();
                // Handle delete command
                if let Some(model_name) = val.strip_prefix("delete:") {
                    let model_name = model_name.trim();
                    if model_name.is_empty() {
                        self.settings_editing = false;
                        self.settings_edit_buffer.clear();
                        return Some("Usage: delete:model-name");
                    }
                    // If not already pending, arm confirmation
                    if self.settings_delete_price_pending.as_deref() != Some(model_name) {
                        self.settings_delete_price_pending = Some(model_name.to_string());
                        self.settings_editing = false;
                        self.settings_edit_buffer.clear();
                        return None;
                    }
                    // Confirmed — execute delete
                    self.config.remove_price_override(model_name);
                    self.settings_delete_price_pending = None;
                    self.settings_dirty = true;
                    return None;
                }

                // Parse "model:input_per_1m:output_per_1m"
                let parts: Vec<&str> = val.splitn(3, ':').collect();
                if parts.len() != 3 {
                    self.settings_editing = false;
                    self.settings_edit_buffer.clear();
                    return Some("Format: model:in$/1M:out$/1M  e.g. gpt-4o:2.5:10.0");
                }
                let model = parts[0].trim().to_string();
                let Ok(input_p) = parts[1].trim().parse::<f64>() else {
                    self.settings_editing = false;
                    self.settings_edit_buffer.clear();
                    return Some("Invalid input price — must be a number");
                };
                let Ok(output_p) = parts[2].trim().parse::<f64>() else {
                    self.settings_editing = false;
                    self.settings_edit_buffer.clear();
                    return Some("Invalid output price — must be a number");
                };
                if model.is_empty() {
                    self.settings_editing = false;
                    self.settings_edit_buffer.clear();
                    return Some("Model name cannot be empty");
                }
                self.config.add_price_override(model, input_p, output_p);
                self.settings_delete_price_pending = None;
                self.settings_dirty = true;
            }
            _ => {}
        }
        self.settings_editing = false;
        self.settings_edit_buffer.clear();
        None
    }

    /// Save the current config to disk.
    pub fn settings_save(&mut self) -> anyhow::Result<()> {
        self.config.save(None)?;
        self.settings_dirty = false;
        Ok(())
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

/// Format a duration in seconds as a human-readable string.
/// Examples: "45s", "5m 30s", "2h 10m".
pub fn fmt_duration(secs: i64) -> String {
    if secs < 60 {
        format!("{}s", secs)
    } else if secs < 3600 {
        let m = secs / 60;
        let s = secs % 60;
        if s == 0 {
            format!("{}m", m)
        } else {
            format!("{}m {}s", m, s)
        }
    } else {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        if m == 0 {
            format!("{}h", h)
        } else {
            format!("{}h {}m", h, m)
        }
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

    #[test]
    fn test_fmt_duration() {
        assert_eq!(fmt_duration(0), "0s");
        assert_eq!(fmt_duration(45), "45s");
        assert_eq!(fmt_duration(60), "1m");
        assert_eq!(fmt_duration(330), "5m 30s");
        assert_eq!(fmt_duration(3600), "1h");
        assert_eq!(fmt_duration(7800), "2h 10m");
    }
}
