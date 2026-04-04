//! Model pricing from [models.dev](https://models.dev/).
//!
//! This module fetches the `https://models.dev/api.json` catalogue, which
//! lists per-model input/output costs (USD per 1 M tokens) for ~100 providers.
//! The data is cached locally so subsequent startups do not need a network call.
//!
//! ## Cache location
//! `<data_dir>/models_cache.json` — a flat `HashMap<model_id, [input, output]>`.
//!
//! ## Fallback chain
//! 1. Live fetch from `https://models.dev/api.json`
//! 2. Local cache file (used when network unavailable)
//! 3. Bundled defaults (hard-coded well-known models)
//!
//! ## Usage
//! * Call [`refresh`] once during `sync_all()` to keep the cache fresh.
//! * Call [`load`] at `Config::load()` time to merge cached prices into the
//!   pricing table (user overrides in `config.toml` take precedence).

use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

// ─── models.dev JSON shapes ───────────────────────────────────────────────────

/// Top-level entry for a provider in models.dev/api.json.
#[derive(Deserialize)]
struct ProviderEntry {
    models: Option<HashMap<String, ModelEntry>>,
}

/// A single model entry in models.dev/api.json.
#[derive(Deserialize)]
struct ModelEntry {
    cost: Option<CostEntry>,
}

/// Cost sub-object: all prices are **USD per 1 M tokens**.
#[derive(Deserialize)]
struct CostEntry {
    input: Option<f64>,
    output: Option<f64>,
}

// ─── Public API ───────────────────────────────────────────────────────────────

/// Path to the local pricing cache file inside `data_dir`.
pub fn cache_path(data_dir: &Path) -> PathBuf {
    data_dir.join("models_cache.json")
}

/// Fetch live pricing from `https://models.dev/api.json`.
///
/// Returns a map of `model_id → [input_usd_per_1m, output_usd_per_1m]`.
/// Models without explicit cost data are omitted.
pub fn fetch() -> Result<HashMap<String, [f64; 2]>> {
    let resp = ureq::get("https://models.dev/api.json")
        .set(
            "User-Agent",
            &format!("oxtrack/{}", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .context("HTTP request to models.dev failed")?;

    let providers: HashMap<String, ProviderEntry> = resp
        .into_json()
        .context("Failed to parse models.dev JSON")?;

    let mut pricing: HashMap<String, [f64; 2]> = HashMap::new();
    for (_provider_id, provider) in providers {
        if let Some(models) = provider.models {
            for (model_id, model) in models {
                if let Some(cost) = model.cost {
                    let input = cost.input.unwrap_or(0.0);
                    let output = cost.output.unwrap_or(0.0);
                    if input > 0.0 || output > 0.0 {
                        pricing.insert(model_id, [input, output]);
                    }
                }
            }
        }
    }
    Ok(pricing)
}

/// Fetch live pricing from models.dev and write it to the local cache file.
///
/// Errors are non-fatal for callers — callers should log and continue.
pub fn refresh(data_dir: &Path) -> Result<HashMap<String, [f64; 2]>> {
    let pricing = fetch()?;
    let path = cache_path(data_dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    let json =
        serde_json::to_string(&pricing).context("Failed to serialise pricing cache to JSON")?;
    std::fs::write(&path, json)
        .with_context(|| format!("Failed to write pricing cache to {}", path.display()))?;
    Ok(pricing)
}

/// Load the pricing cache from disk.
///
/// Returns an empty map if the cache does not exist or cannot be parsed.
/// In both cases the caller should fall back to [`bundled_defaults`].
pub fn load(data_dir: &Path) -> HashMap<String, [f64; 2]> {
    let path = cache_path(data_dir);
    let Ok(content) = std::fs::read_to_string(&path) else {
        return HashMap::new();
    };
    serde_json::from_str(&content).unwrap_or_default()
}

/// Hard-coded pricing for well-known models, used when neither the live API
/// nor a local cache is available.  Values are USD per 1 M tokens.
pub fn bundled_defaults() -> HashMap<String, [f64; 2]> {
    let mut m: HashMap<String, [f64; 2]> = HashMap::new();
    // Anthropic
    m.insert("claude-opus-4".into(), [15.0, 75.0]);
    m.insert("claude-sonnet-4".into(), [3.0, 15.0]);
    m.insert("claude-opus-4-5".into(), [15.0, 75.0]);
    m.insert("claude-sonnet-4-5".into(), [3.0, 15.0]);
    m.insert("claude-haiku-4-5".into(), [0.8, 4.0]);
    m.insert("claude-3-7-sonnet".into(), [3.0, 15.0]);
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
    // Mistral
    m.insert("mistral-large".into(), [2.0, 6.0]);
    m.insert("mistral-small".into(), [0.1, 0.3]);
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bundled_defaults_not_empty() {
        let d = bundled_defaults();
        assert!(!d.is_empty());
        assert!(d.contains_key("claude-sonnet-4"));
        assert!(d.contains_key("gpt-4o"));
    }

    #[test]
    fn test_load_returns_empty_when_no_cache() {
        let tmp = std::env::temp_dir().join("oxtrack_test_no_cache_xyz");
        let result = load(&tmp);
        assert!(result.is_empty());
    }

    #[test]
    fn test_cache_round_trip() {
        let tmp = std::env::temp_dir().join("oxtrack_pricing_test");
        std::fs::create_dir_all(&tmp).unwrap();

        let mut pricing = HashMap::new();
        pricing.insert("test-model".to_string(), [1.0, 2.0]);

        let json = serde_json::to_string(&pricing).unwrap();
        std::fs::write(cache_path(&tmp), json).unwrap();

        let loaded = load(&tmp);
        assert_eq!(loaded.get("test-model"), Some(&[1.0_f64, 2.0_f64]));

        // Cleanup
        std::fs::remove_dir_all(&tmp).ok();
    }
}
