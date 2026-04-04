use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Which sources to sync
    #[serde(default)]
    pub sources: SourcesConfig,

    /// Map of absolute directory path prefix -> project name
    /// e.g. "C:\\Users\\user\\dev\\myapp" = "My App"
    #[serde(default)]
    pub projects: HashMap<String, String>,

    /// Manual pricing overrides: model -> [input_usd_per_1m, output_usd_per_1m].
    /// These override the values fetched from models.dev.
    /// The full live pricing table is automatically cached in
    /// `<data_dir>/models_cache.json` after each `oxtrack sync`.
    #[serde(default)]
    pub pricing: HashMap<String, [f64; 2]>,

    /// Override the data storage directory
    pub data_dir: Option<PathBuf>,

    /// Default export file path (used by TUI 'e' key)
    #[serde(default = "default_export_path")]
    pub export_path: Option<String>,

    /// Effective (merged) pricing table: models.dev cache + bundled defaults,
    /// with `pricing` overrides applied on top.
    /// Not persisted to config.toml -- populated at load time.
    #[serde(skip)]
    effective_pricing: HashMap<String, [f64; 2]>,
}

fn default_export_path() -> Option<String> {
    None
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourcesConfig {
    pub opencode: bool,
    /// Zed AI does not expose token counts; sync is not available.
    #[serde(default)]
    pub zed: bool,
    /// Custom OpenCode DB path override (auto-discovered if None)
    pub opencode_db: Option<PathBuf>,
    /// Custom Zed DB path override (reserved for future use)
    pub zed_db: Option<PathBuf>,
}

impl Default for SourcesConfig {
    fn default() -> Self {
        Self {
            opencode: true,
            zed: false,
            opencode_db: None,
            zed_db: None,
        }
    }
}

impl Config {
    pub fn load(path: Option<&Path>) -> Result<Self> {
        let config_path = match path {
            Some(p) => p.to_path_buf(),
            None => Self::default_config_path(),
        };

        let mut cfg = if !config_path.exists() {
            let cfg = Config::default();
            // Write default config so user can edit it
            if let Some(parent) = config_path.parent() {
                std::fs::create_dir_all(parent).ok();
            }
            let toml = toml::to_string_pretty(&cfg)?;
            std::fs::write(&config_path, toml).ok();
            cfg
        } else {
            let raw = std::fs::read_to_string(&config_path)
                .with_context(|| format!("Cannot read config at {}", config_path.display()))?;
            toml::from_str(&raw)
                .with_context(|| format!("Invalid config at {}", config_path.display()))?
        };

        // Build effective pricing: bundled defaults < models.dev cache < user overrides.
        // This way live data is used automatically, and the user can still override.
        let mut effective = crate::pricing::bundled_defaults();
        for (k, v) in crate::pricing::load(&cfg.data_dir()) {
            effective.insert(k, v);
        }
        // User overrides (from config.toml [pricing] table) take highest priority
        for (k, v) in &cfg.pricing {
            effective.insert(k.clone(), *v);
        }
        cfg.effective_pricing = effective;

        Ok(cfg)
    }

    pub fn default_config_path() -> PathBuf {
        Self::app_data_dir().join("config.toml")
    }

    fn app_data_dir() -> PathBuf {
        // Windows: %APPDATA%\oxidetrack
        // Linux/macOS: ~/.local/share/oxidetrack
        if let Some(d) = dirs::data_dir() {
            d.join("oxidetrack")
        } else {
            PathBuf::from(".oxidetrack")
        }
    }

    pub fn data_dir(&self) -> PathBuf {
        self.data_dir.clone().unwrap_or_else(Self::app_data_dir)
    }

    /// Returns the effective export file path.
    /// Defaults to `report.html` in the data directory.
    pub fn export_file_path(&self) -> PathBuf {
        if let Some(ref p) = self.export_path {
            PathBuf::from(p)
        } else {
            self.data_dir().join("report.html")
        }
    }

    /// Save the current config to the config file.
    pub fn save(&self, path: Option<&Path>) -> Result<()> {
        let config_path = match path {
            Some(p) => p.to_path_buf(),
            None => Self::default_config_path(),
        };
        if let Some(parent) = config_path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        let toml = toml::to_string_pretty(self)?;
        std::fs::write(&config_path, toml)
            .with_context(|| format!("Cannot write config to {}", config_path.display()))?;
        Ok(())
    }

    /// Infer project name from a working-directory path.
    /// First checks the `projects` map for the longest matching prefix.
    /// Falls back to the last directory component of the path (auto-detection).
    pub fn resolve_project(&self, working_dir: &str) -> Option<String> {
        // 1. Try explicit config mapping (longest prefix match)
        let mut best: Option<(&str, &str)> = None;
        for (prefix, name) in &self.projects {
            // Case-insensitive prefix matching on Windows
            let wd = if cfg!(windows) {
                working_dir.to_lowercase()
            } else {
                working_dir.to_string()
            };
            let pfx = if cfg!(windows) {
                prefix.to_lowercase()
            } else {
                prefix.clone()
            };
            if wd.starts_with(&pfx) && (best.is_none() || prefix.len() > best.unwrap().0.len()) {
                best = Some((prefix.as_str(), name.as_str()));
            }
        }

        if let Some((_, name)) = best {
            return Some(name.to_string());
        }

        // 2. Auto-detect from last directory component
        let path = Path::new(working_dir);
        path.file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.to_string())
    }

    /// Return `[input_price, output_price]` per 1 M tokens for the given model.
    ///
    /// Uses prefix matching so `"claude-sonnet-4-5-20251001"` matches
    /// `"claude-sonnet-4-5"` from the pricing table.
    pub fn model_pricing(&self, model: &str) -> [f64; 2] {
        self.effective_pricing
            .get(model)
            .or_else(|| {
                self.effective_pricing
                    .keys()
                    .find(|k| model.starts_with(k.as_str()) || k.starts_with(model))
                    .and_then(|k| self.effective_pricing.get(k))
            })
            .copied()
            .unwrap_or([0.0, 0.0])
    }

    /// Add or overwrite a price override for `model`, taking effect immediately.
    ///
    /// Updates both `self.pricing` (persisted to config.toml on next save) and
    /// `self.effective_pricing` (used by `model_pricing` / `calc_cost` right away).
    pub fn add_price_override(&mut self, model: String, input: f64, output: f64) {
        self.pricing.insert(model.clone(), [input, output]);
        self.effective_pricing.insert(model, [input, output]);
    }

    /// Calculate total cost in USD for a given model and token counts.
    pub fn calc_cost(&self, model: &str, input: i64, output: i64) -> f64 {
        let [in_price, out_price] = self.model_pricing(model);
        (input as f64 / 1_000_000.0) * in_price + (output as f64 / 1_000_000.0) * out_price
    }
}

impl Default for Config {
    fn default() -> Self {
        let defaults = crate::pricing::bundled_defaults();
        Self {
            sources: SourcesConfig::default(),
            projects: HashMap::new(),
            pricing: HashMap::new(), // user overrides only; bundled defaults fill effective_pricing
            data_dir: None,
            export_path: None,
            effective_pricing: defaults,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> Config {
        let mut cfg = Config::default();
        cfg.projects
            .insert("/home/user/dev/my-saas".into(), "My SaaS".into());
        cfg.projects
            .insert("/home/user/dev/api".into(), "API".into());
        cfg.projects
            .insert("/home/user/dev/api/services".into(), "API Services".into());
        cfg
    }

    #[test]
    fn test_resolve_project_exact_prefix() {
        let cfg = test_config();
        let result = cfg.resolve_project("/home/user/dev/my-saas/src/main.rs");
        assert_eq!(result, Some("My SaaS".to_string()));
    }

    #[test]
    fn test_resolve_project_longest_prefix() {
        let cfg = test_config();
        // Should match "API Services" (longer prefix), not "API"
        let result = cfg.resolve_project("/home/user/dev/api/services/auth");
        assert_eq!(result, Some("API Services".to_string()));
    }

    #[test]
    fn test_resolve_project_auto_detect_from_folder() {
        let cfg = Config::default(); // no project mappings
        let result = cfg.resolve_project("/home/user/dev/my-cool-project");
        assert_eq!(result, Some("my-cool-project".to_string()));
    }

    #[test]
    fn test_calc_cost_exact_match() {
        let cfg = Config::default();
        // claude-sonnet-4 is in bundled defaults at [3.0, 15.0]
        let cost = cfg.calc_cost("claude-sonnet-4", 1_000_000, 1_000_000);
        assert!((cost - 18.0).abs() < 0.01); // 3.0 + 15.0
    }

    #[test]
    fn test_calc_cost_prefix_match() {
        let cfg = Config::default();
        // "claude-sonnet-4-5-20251001" should match "claude-sonnet-4-5" prefix
        let cost = cfg.calc_cost("claude-sonnet-4-5-20251001", 1_000_000, 0);
        assert!(cost > 0.0, "Prefix match should find pricing");
    }

    #[test]
    fn test_calc_cost_unknown_model() {
        let cfg = Config::default();
        let cost = cfg.calc_cost("unknown-model-xyz", 1_000_000, 1_000_000);
        assert_eq!(cost, 0.0);
    }

    #[test]
    fn test_calc_cost_zero_tokens() {
        let cfg = Config::default();
        let cost = cfg.calc_cost("gpt-4o", 0, 0);
        assert_eq!(cost, 0.0);
    }

    #[test]
    fn test_default_sources() {
        let sources = SourcesConfig::default();
        assert!(sources.opencode);
        assert!(!sources.zed);
    }

    #[test]
    fn test_model_pricing_returns_both_prices() {
        let cfg = Config::default();
        let [input, output] = cfg.model_pricing("claude-sonnet-4");
        assert!((input - 3.0).abs() < 0.01);
        assert!((output - 15.0).abs() < 0.01);
    }

    #[test]
    fn test_user_override_takes_precedence() {
        let mut cfg = Config::default();
        cfg.pricing.insert("claude-sonnet-4".into(), [99.0, 199.0]);
        // rebuild effective_pricing manually (simulate load())
        let mut effective = crate::pricing::bundled_defaults();
        for (k, v) in &cfg.pricing {
            effective.insert(k.clone(), *v);
        }
        cfg.effective_pricing = effective;

        let [input, output] = cfg.model_pricing("claude-sonnet-4");
        assert!((input - 99.0).abs() < 0.01);
        assert!((output - 199.0).abs() < 0.01);
    }
}
