//! Zed sync adapter.
//!
//! **STATUS: NOT AVAILABLE**
//!
//! Zed AI does not reliably expose token counts through its local SQLite
//! database. The `language_model_usages` table may exist in some versions but
//! does not consistently provide accurate input/output token data.
//!
//! OxideTrack only tracks exact data backed by solid sources. Because Zed
//! does not provide this, sync is disabled and returns an error explaining
//! the limitation.
//!
//! This adapter is kept as a placeholder for when Zed adds proper token
//! tracking to their database schema.

use anyhow::Result;

use crate::config::Config;
use crate::db::Database;

/// Zed sync is not available -- returns an error explaining the limitation.
///
/// Zed does not reliably expose per-request token counts in its local
/// database. This function always returns an error when called.
pub fn sync(_cfg: &Config, _db: &Database) -> Result<usize> {
    Err(anyhow::anyhow!(
        "Zed sync is not available. Zed does not reliably expose per-request \
         token counts in its local database. This source is disabled by default. \
         See https://github.com/zed-industries/zed/issues for tracking."
    ))
}
