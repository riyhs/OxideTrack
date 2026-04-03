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
    /// VS Code Copilot Chat sessions (parses chat JSON files, estimates tokens)
    pub copilot: bool,
    /// Custom OpenCode DB path override (auto-discovered if None)
    pub opencode_db: Option<PathBuf>,
    /// Custom Zed DB path override
    pub zed_db: Option<PathBuf>,
    /// Custom Copilot chat sessions directory override
    pub copilot_db: Option<PathBuf>,
}

impl Default for SourcesConfig {
    fn default() -> Self {
        Self {
            opencode: true,
            zed: false,
            copilot: false,
            opencode_db: None,
            zed_db: None,
            copilot_db: None,
        }
    }
}

fn default_pricing() -> HashMap<String, [f64; 2]> {
    let mut m = HashMap::new();
    // Anthropic (per 1M tokens: input, output)
    m.insert("claude-opus-4".into(), [15.0, 75.0]);
    m.insert("claude-sonnet-4".into(), [3.0, 15.0]);
    m.insert("claude-opus-4-5".into(), [15.0, 75.0]);
    m.insert("claude-sonnet-4-5".into(), [3.0, 15.0]);
    m.insert("claude-haiku-4-5".into(), [0.8, 4.0]);
    m.insert("claude-3-5-sonnet".into(), [3.0, 15.0]);
    m.insert("claude-3-5-haiku".into(), [0.8, 4.0]);
    m.insert("claude-3-opus".into(), [15.0, 75.0]);
    m.insert("claude-3-haiku".into(), [0.25, 1.25]);
    // OpenAI
    m.insert("gpt-4.1".into(), [2.0, 8.0]);
    m.insert("gpt-4.1-mini".into(), [0.4, 1.6]);
    m.insert("gpt-4.1-nano".into(), [0.1, 0.4]);
    m.insert("gpt-4o".into(), [2.5, 10.0]);
    m.insert("gpt-4o-mini".into(), [0.15, 0.6]);
    m.insert("gpt-4-turbo".into(), [10.0, 30.0]);
    m.insert("o1".into(), [15.0, 60.0]);
    m.insert("o1-mini".into(), [3.0, 12.0]);
    m.insert("o3".into(), [10.0, 40.0]);
    m.insert("o3-mini".into(), [1.1, 4.4]);
    m.insert("o4-mini".into(), [1.1, 4.4]);
    // Google
    m.insert("gemini-2.5-pro".into(), [1.25, 10.0]);
    m.insert("gemini-2.5-flash".into(), [0.15, 0.6]);
    m.insert("gemini-2.0-flash".into(), [0.1, 0.4]);
    m.insert("gemini-1.5-pro".into(), [1.25, 5.0]);
    m.insert("gemini-1.5-flash".into(), [0.075, 0.3]);
    // DeepSeek
    m.insert("deepseek-chat".into(), [0.27, 1.1]);
    m.insert("deepseek-reasoner".into(), [0.55, 2.19]);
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

        toml::from_str(&raw).with_context(|| format!("Invalid config at {}", config_path.display()))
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
                // claude-sonnet-4 is in the pricing map at [3.0, 15.0]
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
                assert!(!sources.copilot);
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
