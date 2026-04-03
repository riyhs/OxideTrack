use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Which sources to sync
    #[serde(default)]
    pub sources: SourcesConfig,

    /// Map of absolute directory path prefix → project name
    /// e.g. "C:\\Users\\user\\dev\\myapp" = "My App"
    #[serde(default)]
    pub projects: HashMap<String, String>,

    /// Token pricing per 1M tokens: model → [input_usd, output_usd]
    #[serde(default = "default_pricing")]
    pub pricing: HashMap<String, [f64; 2]>,

    /// Override the data storage directory
    pub data_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourcesConfig {
    pub opencode: bool,
    pub zed: bool,
    /// VS Code Copilot via GitHub API (requires GITHUB_TOKEN env var + org plan)
    pub copilot: bool,
    /// Custom OpenCode DB path override (auto-discovered if None)
    pub opencode_db: Option<PathBuf>,
    /// Custom Zed DB path override
    pub zed_db: Option<PathBuf>,
}

impl Default for SourcesConfig {
    fn default() -> Self {
        Self {
            opencode: true,
            zed: false,
            copilot: false,
            opencode_db: None,
            zed_db: None,
        }
    }
}

fn default_pricing() -> HashMap<String, [f64; 2]> {
    let mut m = HashMap::new();
    // Anthropic (per 1M tokens: input, output)
    m.insert("claude-opus-4-5".into(), [15.0, 75.0]);
    m.insert("claude-sonnet-4-5".into(), [3.0, 15.0]);
    m.insert("claude-haiku-4-5".into(), [0.8, 4.0]);
    m.insert("claude-3-5-sonnet-20241022".into(), [3.0, 15.0]);
    m.insert("claude-3-5-haiku-20241022".into(), [0.8, 4.0]);
    m.insert("claude-3-opus-20240229".into(), [15.0, 75.0]);
    // OpenAI
    m.insert("gpt-4o".into(), [2.5, 10.0]);
    m.insert("gpt-4o-mini".into(), [0.15, 0.6]);
    m.insert("gpt-4-turbo".into(), [10.0, 30.0]);
    m.insert("o1".into(), [15.0, 60.0]);
    m.insert("o1-mini".into(), [3.0, 12.0]);
    // Google
    m.insert("gemini-1.5-pro".into(), [1.25, 5.0]);
    m.insert("gemini-1.5-flash".into(), [0.075, 0.3]);
    m
}

impl Config {
    pub fn load(path: Option<&Path>) -> Result<Self> {
        let config_path = match path {
            Some(p) => p.to_path_buf(),
            None => Self::default_config_path(),
        };

        if !config_path.exists() {
            let cfg = Config::default();
            // Write default config so user can edit it
            if let Some(parent) = config_path.parent() {
                std::fs::create_dir_all(parent).ok();
            }
            let toml = toml::to_string_pretty(&cfg)?;
            std::fs::write(&config_path, toml).ok();
            return Ok(cfg);
        }

        let raw = std::fs::read_to_string(&config_path)
            .with_context(|| format!("Cannot read config at {}", config_path.display()))?;

        toml::from_str(&raw)
            .with_context(|| format!("Invalid config at {}", config_path.display()))
    }

    pub fn default_config_path() -> PathBuf {
        Self::app_data_dir().join("config.toml")
    }

    fn app_data_dir() -> PathBuf {
        // Windows: %APPDATA%\token-tracker
        // Linux/macOS: ~/.local/share/token-tracker
        if let Some(d) = dirs::data_dir() {
            d.join("token-tracker")
        } else {
            PathBuf::from(".token-tracker")
        }
    }

    pub fn data_dir(&self) -> PathBuf {
        self.data_dir.clone().unwrap_or_else(Self::app_data_dir)
    }

    /// Infer project name from a working-directory path.
    /// Walks the `projects` map and returns the longest matching prefix.
    pub fn resolve_project(&self, working_dir: &str) -> Option<String> {
        let mut best: Option<(&str, &str)> = None;
        for (prefix, name) in &self.projects {
            if working_dir.starts_with(prefix.as_str()) {
                if best.is_none() || prefix.len() > best.unwrap().0.len() {
                    best = Some((prefix.as_str(), name.as_str()));
                }
            }
        }
        best.map(|(_, name)| name.to_string())
    }

    /// Calculate cost in USD for a given model and token counts.
    pub fn calc_cost(&self, model: &str, input: i64, output: i64) -> f64 {
        // Try exact match, then prefix match (e.g. "claude-sonnet" matches "claude-sonnet-4-5")
        let pricing = self
            .pricing
            .get(model)
            .or_else(|| {
                self.pricing
                    .keys()
                    .find(|k| model.starts_with(k.as_str()) || k.starts_with(model))
                    .and_then(|k| self.pricing.get(k))
            })
            .copied()
            .unwrap_or([0.0, 0.0]);

        (input as f64 / 1_000_000.0) * pricing[0] + (output as f64 / 1_000_000.0) * pricing[1]
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            sources: SourcesConfig::default(),
            projects: HashMap::new(),
            pricing: default_pricing(),
            data_dir: None,
        }
    }
}
