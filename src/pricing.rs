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
//! 3. $0.00 for all models until a successful sync populates the cache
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
pub fn load(data_dir: &Path) -> HashMap<String, [f64; 2]> {
    let path = cache_path(data_dir);
    let Ok(content) = std::fs::read_to_string(&path) else {
        return HashMap::new();
    };
    serde_json::from_str(&content).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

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
