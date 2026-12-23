// SPDX-FileCopyrightText: 2025 Marc Jose <marc@hahn-jose.de>
// SPDX-License-Identifier: MIT

//! The mirror status on disk, in `$XDG_CACHE_HOME/minamo/mirrors.json` or `~/.cache/minamo`.
//!
//! With the data come its address, its age and its `ETag`, so that the server need not send again
//! what has not changed. The address can have a password or a token, so only the owner can read it.

use crate::i18n::{tr, tr_with};
use crate::{
    MinamoError, Mirror, Result,
    files::{replace_private_file, user_directory},
    one_line, one_line_if_any,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use tracing::{debug, info};

/// The mirror status as it is on disk.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistentCache {
    /// The address the data came from; empty in a cache of version 1
    #[serde(default, deserialize_with = "one_line")]
    pub url: String,

    /// Array of mirror information from the Arch Linux Mirror Status API
    pub mirrors: Vec<Mirror>,

    /// Unix timestamp when this cache entry was created (seconds since epoch)
    pub timestamp: u64,

    /// HTTP `ETag` header value from the API response for efficient caching
    #[serde(default, deserialize_with = "one_line_if_any")]
    pub etag: Option<String>,

    /// Cache format version number for backward/forward compatibility
    pub cache_version: u32,
}

impl PersistentCache {
    /// Current cache format version
    const CACHE_VERSION: u32 = 2;

    /// Creates a new cache entry with the current version number.
    #[must_use]
    pub fn new(url: String, mirrors: Vec<Mirror>, timestamp: u64, etag: Option<String>) -> Self {
        Self {
            url,
            mirrors,
            timestamp,
            etag,
            cache_version: Self::CACHE_VERSION,
        }
    }

    /// Whether the data came from this address and has the current format, whatever its age.
    #[must_use]
    pub fn is_for(&self, url: &str) -> bool {
        self.cache_version == Self::CACHE_VERSION && self.url == url
    }

    /// Whether the cache has the current format and is younger than the timeout in seconds.
    #[must_use]
    pub fn is_valid(&self, cache_timeout: u32) -> bool {
        let current_time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()); // Fail-safe: treat unknown time as epoch

        if self.cache_version != Self::CACHE_VERSION {
            debug!(
                "Cache version mismatch: cached={}, current={}",
                self.cache_version,
                Self::CACHE_VERSION
            );
            return false;
        }

        // The clock was wrong once, and nobody knows how old the data is
        let Some(age_seconds) = current_time.checked_sub(self.timestamp) else {
            debug!("The cache is from the future");
            return false;
        };
        let is_fresh = age_seconds < u64::from(cache_timeout);

        debug!(
            "Cache age check: {}s old, timeout={}s, valid={}",
            age_seconds, cache_timeout, is_fresh
        );

        is_fresh
    }
}

/// The directory of the cache, which this creates if it is missing.
///
/// # Errors
///
/// If neither `XDG_CACHE_HOME` nor `HOME` is set, or the directory cannot be created.
pub fn get_cache_dir() -> Result<PathBuf> {
    debug!("Determining cache directory path using XDG specification");

    let Some(cache_dir) = user_directory("XDG_CACHE_HOME", ".cache") else {
        return Err(MinamoError::cache(tr(
            "Neither XDG_CACHE_HOME nor HOME is set, so there is no place for the cache",
        )));
    };

    let minamo_cache = cache_dir.join("minamo");

    if minamo_cache.exists() {
        debug!("Using existing cache directory: {}", minamo_cache.display());
    } else {
        debug!("Creating cache directory: {}", minamo_cache.display());
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&minamo_cache)
            .map_err(|e| {
                MinamoError::cache(tr_with(
                    "Cannot create the directory {path}: {error}",
                    &[("path", &minamo_cache.display()), ("error", &e)],
                ))
            })?;
        info!("Created cache directory: {}", minamo_cache.display());
    }

    Ok(minamo_cache)
}

/// Reads the cache, or gives `None` if there is none.
///
/// # Errors
///
/// If the file cannot be read or is damaged.
pub fn load_cache() -> Result<Option<PersistentCache>> {
    let cache_dir = get_cache_dir()?;
    let cache_file = cache_dir.join("mirrors.json");

    if !cache_file.exists() {
        debug!("No cache file found at: {}", cache_file.display());
        return Ok(None);
    }

    debug!("Loading cache from: {}", cache_file.display());

    let content = fs::read_to_string(&cache_file).map_err(|e| {
        MinamoError::cache(tr_with(
            "Cannot read {path}: {error}",
            &[("path", &cache_file.display()), ("error", &e)],
        ))
    })?;

    let cache: PersistentCache = serde_json::from_str(&content).map_err(|e| {
        MinamoError::cache(tr_with(
            "The cache {path} is damaged; minamo --clear-cache deletes it: {error}",
            &[("path", &cache_file.display()), ("error", &e)],
        ))
    })?;

    info!(
        "Successfully loaded cache: {} mirrors, version {}, age {:.1}h",
        cache.mirrors.len(),
        cache.cache_version,
        cache_age_hours(cache.timestamp)
    );

    Ok(Some(cache))
}

/// The age of a cache in hours, by the time of its data.
#[allow(clippy::cast_precision_loss)]
fn cache_age_hours(timestamp: u64) -> f64 {
    let current_time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());

    (current_time.saturating_sub(timestamp)) as f64 / 3600.0
}

/// Writes the cache to a file next to the old one, which it then replaces.
///
/// # Errors
///
/// If the file cannot be written.
pub fn save_cache(cache: &PersistentCache) -> Result<()> {
    debug!("Saving cache with {} mirrors to disk", cache.mirrors.len());

    let cache_dir = get_cache_dir()?;
    let cache_file = cache_dir.join("mirrors.json");

    let content = serde_json::to_string_pretty(cache)?;

    replace_private_file(&cache_file, &content).map_err(|e| {
        MinamoError::cache(tr_with(
            "Cannot write {path}: {error}",
            &[("path", &cache_file.display()), ("error", &e)],
        ))
    })?;

    #[allow(clippy::cast_precision_loss)]
    let file_size_kb = cache_file.metadata().map_or(0, |m| m.len()) as f64 / 1024.0;

    info!(
        "Cache successfully saved: {} mirrors, {:.1} KB, version {}",
        cache.mirrors.len(),
        file_size_kb,
        cache.cache_version
    );

    Ok(())
}

/// Deletes the cache, if there is one.
///
/// # Errors
///
/// If the file cannot be deleted.
pub fn clear_cache() -> Result<()> {
    let cache_dir = get_cache_dir()?;
    let cache_file = cache_dir.join("mirrors.json");

    if cache_file.exists() {
        debug!("Removing cache file: {}", cache_file.display());
        fs::remove_file(&cache_file).map_err(|e| {
            MinamoError::cache(tr_with(
                "Cannot delete {path}: {error}",
                &[("path", &cache_file.display()), ("error", &e)],
            ))
        })?;
        info!("Cache file removed successfully: {}", cache_file.display());
    } else {
        debug!("No cache file to clear at: {}", cache_file.display());
        info!("Cache was already empty or never created");
    }

    Ok(())
}

/// What `--cache-info` shows, or `None` without a cache.
///
/// # Errors
///
/// If the file cannot be read or is damaged.
pub fn get_cache_stats() -> Result<Option<CacheStats>> {
    let cache_dir = get_cache_dir()?;
    let cache_file = cache_dir.join("mirrors.json");

    if !cache_file.exists() {
        debug!(
            "No cache file found for statistics at: {}",
            cache_file.display()
        );
        return Ok(None);
    }

    debug!("Collecting cache statistics from: {}", cache_file.display());

    let metadata = fs::metadata(&cache_file).map_err(|e| {
        MinamoError::cache(tr_with(
            "Cannot read {path}: {error}",
            &[("path", &cache_file.display()), ("error", &e)],
        ))
    })?;

    let Some(cache) = load_cache()? else {
        return Ok(None); // Removed since the check above
    };

    let stats = CacheStats {
        size_bytes: metadata.len(),
        mirror_count: cache.mirrors.len(),
        timestamp: cache.timestamp,
        cache_version: cache.cache_version,
        etag: cache.etag,
    };

    debug!(
        "Cache statistics: {} mirrors, {} bytes, {:.1}h old, version {}",
        stats.mirror_count,
        stats.size_bytes,
        stats.age_hours(),
        stats.cache_version
    );

    Ok(Some(stats))
}

/// What `--cache-info` shows about the cache.
#[derive(Debug)]
pub struct CacheStats {
    /// Physical size of the cache file in bytes
    pub size_bytes: u64,

    /// Number of mirrors stored in the cache
    pub mirror_count: usize,

    /// Unix timestamp when the cache was created
    pub timestamp: u64,

    /// Cache format version number
    pub cache_version: u32,

    /// HTTP `ETag` from the API response, if available
    pub etag: Option<String>,
}

impl CacheStats {
    /// Calculates the age of the cache in hours.
    #[must_use]
    pub fn age_hours(&self) -> f64 {
        cache_age_hours(self.timestamp)
    }

    /// Formats the cache file size in human-readable units.
    #[allow(clippy::cast_precision_loss)]
    #[must_use]
    pub fn size_human(&self) -> String {
        let mut size = self.size_bytes as f64;
        for unit in ["B", "KB", "MB"] {
            if size < 1024.0 {
                return format!("{size:.1} {unit}");
            }
            size /= 1024.0;
        }
        format!("{size:.1} GB")
    }
}
