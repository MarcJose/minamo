// SPDX-FileCopyrightText: 2025 Marc Jose <marc@hahn-jose.de>
// SPDX-License-Identifier: MIT

//! The parts of minamo that need no network: options, filters, order, cache and errors.
//!
//! `docs/architecture.md` describes how they work together.

#![forbid(unsafe_code)]

pub mod cache;
pub mod cli;
pub mod config;
pub mod error;
pub mod files;
pub mod i18n;
pub mod performance;

pub use cache::{CacheStats, PersistentCache};
pub use error::{MinamoError, Result};

use i18n::{tr, tr_with};
use jiff::Timestamp;
use serde::{Deserialize, Deserializer, Serialize};
use std::cmp::Ordering;
use std::fmt::{Display, Write as _};
use std::fs;
use std::ops::RangeInclusive;
use tracing::{debug, info, warn};

/// The protocols that a mirror can have.
const PROTOCOLS: [&str; 4] = ["http", "https", "ftp", "rsync"];

/// The answer of the server.
#[derive(Debug, Deserialize)]
pub struct MirrorStatus {
    /// Cutoff time for considering mirrors active (seconds)
    pub cutoff: Option<i64>,
    /// ISO timestamp of the last mirror status check
    #[serde(default, deserialize_with = "one_line")]
    pub last_check: String,
    /// Number of mirrors checked in the last run
    pub num_checks: Option<i32>,
    /// Frequency of mirror status checks (seconds)
    pub check_frequency: Option<i32>,
    /// List of all available mirrors
    #[serde(deserialize_with = "usable_mirrors")]
    pub urls: Vec<Mirror>,
}

/// A mirror, as the server describes it.
#[derive(Debug, Deserialize, Serialize, Clone)]
#[allow(clippy::struct_excessive_bools)]
pub struct Mirror {
    /// Full URL to the mirror (for example `<https://mirror.example.com/archlinux/>`)
    #[serde(deserialize_with = "one_line")]
    pub url: String,
    /// Protocol used by the mirror (http, https, ftp, rsync)
    #[serde(deserialize_with = "one_line")]
    pub protocol: String,
    /// ISO timestamp of last successful synchronization
    #[serde(default, deserialize_with = "one_line_if_any")]
    pub last_sync: Option<String>,
    /// Completion percentage as decimal (0.0 = 0%, 1.0 = 100%)
    pub completion_pct: Option<f64>,
    /// Sync delay behind upstream in seconds
    pub delay: Option<i64>,
    /// Average response time for health checks (seconds)
    pub duration_avg: Option<f64>,
    /// Standard deviation of response times (consistency measure)
    pub duration_stddev: Option<f64>,
    /// Overall mirror quality score (lower is better)
    pub score: Option<f64>,
    /// Whether the mirror is currently active and responding
    pub active: bool,
    /// Human-readable country name
    #[serde(deserialize_with = "one_line")]
    pub country: String,
    /// ISO 3166-1 alpha-2 country code
    #[serde(deserialize_with = "one_line")]
    pub country_code: String,
    /// Whether the mirror hosts ISO installation images
    pub isos: bool,
    /// Whether the mirror supports IPv4 connections
    pub ipv4: bool,
    /// Whether the mirror supports IPv6 connections
    pub ipv6: bool,
    /// Additional details or notes about the mirror
    #[serde(deserialize_with = "one_line")]
    pub details: String,
}

/// What `--country` takes for all countries that it does not name.
const ANY_COUNTRY: &str = "*";

/// Whether a character commands the terminal or changes the direction of the text, so that a name
/// looks like another one.
fn is_invisible_command(character: char) -> bool {
    character.is_control()
        || matches!(character, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Reads a text with spaces for its control characters: a line break would add lines to the
/// mirrorlist that pacman obeys, and an escape sequence would command the terminal.
pub(crate) fn one_line<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<String, D::Error> {
    Ok(String::deserialize(deserializer)?.replace(is_invisible_command, " "))
}

/// The same as [`one_line`] for a text that can be missing.
pub(crate) fn one_line_if_any<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error> {
    let text = Option::<String>::deserialize(deserializer)?;
    Ok(text.map(|text| text.replace(is_invisible_command, " ")))
}

/// Reads the mirrors one by one, so that an odd one does not cost all the others. Only if none
/// can be read, the answer is an error.
fn usable_mirrors<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Vec<Mirror>, D::Error> {
    let entries = Vec::<serde_json::Value>::deserialize(deserializer)?;
    let mut mirrors = Vec::with_capacity(entries.len());
    let mut first_error = None;
    for entry in entries {
        match Mirror::deserialize(entry) {
            Ok(mirror) => mirrors.push(mirror),
            Err(error) => {
                warn!("Skipped a mirror that cannot be read: {error}");
                first_error.get_or_insert(error);
            }
        }
    }
    match first_error {
        Some(error) if mirrors.is_empty() => Err(serde::de::Error::custom(error)),
        _ => Ok(mirrors),
    }
}

impl Mirror {
    /// Whether the URL can stand in a mirrorlist: on one line, without spaces, and with the
    /// protocol that the server names, by which the options choose.
    fn has_usable_url(&self) -> bool {
        let plain = |c: char| !c.is_whitespace() && !c.is_control();
        // Url also takes one slash for two, which pacman does not
        self.url.chars().all(plain)
            && self.url.split_once("://").is_some_and(|(protocol, _)| {
                PROTOCOLS.contains(&protocol) && self.protocol.eq_ignore_ascii_case(protocol)
            })
            && reqwest::Url::parse(&self.url).is_ok_and(|url| url.has_host())
    }

    /// Whether the mirror is in a country, by its name or code in lower case.
    fn is_in(&self, country: &str) -> bool {
        country == ANY_COUNTRY
            || self.country_name().to_lowercase() == country
            || self.country_code.to_lowercase() == country
    }

    /// The country, or `Worldwide` for a mirror that names none, such as a content network.
    #[must_use]
    pub fn country_name(&self) -> &str {
        if self.country.is_empty() {
            "Worldwide"
        } else {
            &self.country
        }
    }

    /// The hours since the last sync.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn last_sync_hours(&self) -> Option<f64> {
        let last_sync: Timestamp = self.last_sync.as_ref()?.parse().ok()?;
        Some(Timestamp::now().duration_since(last_sync).as_secs() as f64 / 3600.0)
    }

    /// The delay in hours.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn delay_hours(&self) -> Option<f64> {
        self.delay.map(|delay| delay as f64 / 3600.0)
    }
}

/// The address of the mirror status without `--url`.
pub const DEFAULT_URL: &str = "https://archlinux.org/api/v1/mirrors/status/";

/// The options, from the command line, the configuration file or by default.
#[derive(Debug, Clone)]
#[allow(clippy::struct_excessive_bools)]
pub struct Config {
    /// Connection timeout in seconds (1-300)
    pub connection_timeout: u32,
    /// Download timeout in seconds (1-600)
    pub download_timeout: u32,
    /// Mirror Status API URL (must be HTTPS)
    pub url: String,

    /// Cache validity timeout in seconds (60-86400, or 0 to always ask the server)
    pub cache_timeout: u32,

    /// Number of concurrent threads for mirror testing (1-100)
    pub threads: Option<u32>,

    /// Show country distribution table instead of mirrors
    pub list_countries: bool,
    /// File path to save mirrorlist (None = stdout)
    pub save_path: Option<String>,
    /// Show detailed mirror info instead of mirrorlist format
    pub info: bool,
    /// Enable verbose debugging output
    pub verbose: bool,
    /// Suppress all informational output (quiet mode)
    pub quiet: bool,

    /// Sorting method: age, rate, country, score, delay, duration, duration-std
    pub sort: Option<String>,

    /// Maximum sync age in hours (0-8760)
    pub age: Option<f64>,
    /// Maximum sync delay in hours (0-720)
    pub delay: Option<f64>,

    /// Country names or ISO codes (can specify multiple)
    pub countries: Vec<String>,

    /// Required protocols: http, https, ftp, rsync (can specify multiple)
    pub protocols: Vec<String>,
    /// Minimum completion percentage (0.0-100.0)
    pub completion_percent: f64,
    /// Require IPv4 support
    pub ipv4: bool,
    /// Require IPv6 support
    pub ipv6: bool,
    /// Require ISO hosting
    pub isos: bool,

    /// Include only URLs matching one of these regexes
    pub include_regex: Vec<String>,
    /// Exclude URLs matching one of these regexes
    pub exclude_regex: Vec<String>,

    /// Return N fastest mirrors (requires performance testing)
    pub fastest: Option<u32>,
    /// Return N most recently synchronized mirrors
    pub latest: Option<u32>,
    /// Return the N mirrors with the best (lowest) score
    pub score: Option<u32>,
    /// Maximum number of mirrors to return
    pub number: Option<u32>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            connection_timeout: 5,
            download_timeout: 5,
            list_countries: false,
            cache_timeout: 300,
            url: DEFAULT_URL.to_string(),
            save_path: None,
            sort: None,
            threads: None,
            verbose: false,
            info: false,
            quiet: false,
            age: None,
            delay: None,
            countries: Vec::new(),
            fastest: None,
            include_regex: Vec::new(),
            exclude_regex: Vec::new(),
            latest: None,
            score: None,
            number: None,
            protocols: Vec::new(),
            completion_percent: 100.0,
            isos: false,
            ipv4: false,
            ipv6: false,
        }
    }
}

impl Config {
    /// Checks the options that clap cannot check.
    ///
    /// # Errors
    ///
    /// If a value is out of range or invalid.
    pub fn validate(&self) -> Result<()> {
        use error::ValidationExt;

        in_range(
            "--connection-timeout",
            Some(self.connection_timeout),
            &(1..=300),
        )?;
        in_range(
            "--download-timeout",
            Some(self.download_timeout),
            &(1..=600),
        )?;
        // 0 always asks the server
        let cache_timeout = Some(self.cache_timeout).filter(|&seconds| seconds != 0);
        in_range("--cache-timeout", cache_timeout, &(60..=86400))?;
        in_range(
            "--completion-percent",
            Some(self.completion_percent),
            &(0.0..=100.0),
        )?;
        in_range("--age", self.age, &(0.0..=8760.0))?;
        in_range("--delay", self.delay, &(0.0..=720.0))?;
        in_range("--threads", self.threads, &(1..=100))?;
        in_range("--fastest", self.fastest, &(1..=1000))?;
        in_range("--latest", self.latest, &(1..=1000))?;
        in_range("--score", self.score, &(1..=1000))?;
        in_range("--number", self.number, &(1..=1000))?;

        self.url.starts_with("https://").validate(tr(
            "The address of the mirror status must start with https://",
        ))?;

        for pattern in self.include_regex.iter().chain(&self.exclude_regex) {
            regex::Regex::new(pattern).map_err(|e| MinamoError::regex(pattern, e))?;
        }

        for protocol in self.protocols.iter().flat_map(|list| list.split(',')) {
            let protocol = protocol.trim().to_lowercase();
            one_of("--protocol", &protocol, &PROTOCOLS)?;
        }

        if let Some(ref sort_method) = self.sort {
            one_of("--sort", sort_method, &cli::SORT_METHODS)?;
        }

        debug!("Configuration validation successful");
        Ok(())
    }
}

/// Checks the value of an option, if it has one.
fn in_range<T: PartialOrd + Display>(
    option: &str,
    value: Option<T>,
    range: &RangeInclusive<T>,
) -> Result<()> {
    if value.is_none_or(|value| range.contains(&value)) {
        return Ok(());
    }
    Err(MinamoError::validation(tr_with(
        "{option} must be between {min} and {max}",
        &[
            ("option", &option),
            ("min", range.start()),
            ("max", range.end()),
        ],
    )))
}

/// Checks that the value of an option is one of those that it can have.
fn one_of(option: &str, value: &str, values: &[&str]) -> Result<()> {
    if values.contains(&value) {
        return Ok(());
    }
    Err(MinamoError::validation(tr_with(
        "'{value}' is not possible for {option}, only: {values}",
        &[
            ("value", &value),
            ("option", &option),
            ("values", &values.join(", ")),
        ],
    )))
}

/// Checks that a file can be written, without changing it.
///
/// # Errors
///
/// If its directory is missing, or the file or its directory is read-only.
pub fn validate_save_path(path: &str) -> Result<()> {
    use error::ValidationExt;
    use std::path::Path;

    (!path.trim().is_empty()).validate(tr("--save needs the name of a file"))?;
    let cannot_write = |error: std::io::Error| {
        MinamoError::validation(tr_with(
            "Cannot write {path}: {error}",
            &[("path", &path), ("error", &error)],
        ))
    };

    let target = files::target_of(Path::new(path)).map_err(cannot_write)?;
    let directory = files::directory_of(&target);
    if !directory.try_exists().map_err(cannot_write)? {
        return Err(MinamoError::validation(tr_with(
            "The directory {path} does not exist",
            &[("path", &directory.display())],
        )));
    }

    match fs::metadata(&target) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            files::check_writable_beside(&target).map_err(cannot_write)
        }
        Err(error) => Err(cannot_write(error)),
        Ok(metadata) => {
            // Root could write it all the same, but somebody wants to keep it as it is
            if metadata.permissions().readonly() {
                return Err(MinamoError::validation(tr_with(
                    "The file {path} is read-only",
                    &[("path", &path)],
                )));
            }
            fs::OpenOptions::new()
                .write(true)
                .open(&target)
                .map_err(cannot_write)?;
            if metadata.is_file() {
                files::check_writable_beside(&target).map_err(cannot_write)?;
            }
            Ok(())
        }
    }
}

/// The names and codes given with `--country`.
fn wanted_countries(config: &Config) -> impl Iterator<Item = &str> {
    let names = config.countries.iter().flat_map(|names| names.split(','));
    names.map(str::trim).filter(|name| !name.is_empty())
}

/// Checks that there are mirrors in every country asked for, whatever else the options say.
///
/// # Errors
///
/// If one has none, which most likely is a typing mistake.
pub fn check_countries(mirrors: &[Mirror], config: &Config) -> Result<()> {
    let unknown = wanted_countries(config).find(|country| {
        let country = country.to_lowercase();
        !mirrors.iter().any(|mirror| mirror.is_in(&country))
    });
    unknown.map_or(Ok(()), |country| {
        Err(MinamoError::validation(tr_with(
            "There is no mirror in '{country}', --list-countries shows all countries",
            &[("country", &country)],
        )))
    })
}

/// Keeps the active mirrors that the options allow. One that lacks a value asked for is left out,
/// except for the delay, and so is one whose URL pacman could not use.
#[allow(clippy::too_many_lines)]
pub fn filter_mirrors(mirrors: Vec<Mirror>, config: &Config) -> Vec<Mirror> {
    let initial_count = mirrors.len();
    debug!("Filtering {} mirrors with configuration", initial_count);
    let mut filtered = mirrors;
    let include = compile(&config.include_regex);
    let exclude = compile(&config.exclude_regex);
    let countries: Vec<_> = wanted_countries(config).map(str::to_lowercase).collect();

    filtered.retain(|mirror| {
        if !mirror.active || !mirror.has_usable_url() {
            return false;
        }

        if config.completion_percent > 0.0 {
            if let Some(completion) = mirror.completion_pct {
                if completion < config.completion_percent / 100.0 {
                    return false;
                }
            } else {
                return false;
            }
        }

        if let Some(age_limit) = config.age {
            if let Some(last_sync_hours) = mirror.last_sync_hours() {
                if last_sync_hours > age_limit {
                    return false;
                }
            } else {
                return false;
            }
        }

        if let (Some(delay_limit), Some(delay_hours)) = (config.delay, mirror.delay_hours())
            && delay_hours > delay_limit
        {
            return false;
        }

        if !config.countries.is_empty() && !countries.iter().any(|country| mirror.is_in(country)) {
            return false;
        }

        if config.protocols.is_empty() {
            // pacman cannot use rsync
            if mirror.protocol.eq_ignore_ascii_case("rsync") {
                return false;
            }
        } else {
            let matches_protocol = config.protocols.iter().any(|protocol| {
                protocol.split(',').any(|p| {
                    let p = p.trim().to_lowercase();
                    p == mirror.protocol.to_lowercase()
                })
            });
            if !matches_protocol {
                return false;
            }
        }

        if config.isos && !mirror.isos {
            return false;
        }

        if config.ipv4 && !mirror.ipv4 {
            return false;
        }

        if config.ipv6 && !mirror.ipv6 {
            return false;
        }

        let matches = |regexes: &[regex::Regex]| regexes.iter().any(|r| r.is_match(&mirror.url));
        (config.include_regex.is_empty() || matches(&include)) && !matches(&exclude)
    });

    info!("Filtered {} -> {} mirrors", initial_count, filtered.len());
    if config.verbose && !config.quiet {
        eprintln!("After filtering: {} mirrors", filtered.len());
    }

    filtered
}

/// Compiles the patterns once for all mirrors. `Config::validate` has reported an invalid one
/// already.
fn compile(patterns: &[String]) -> Vec<regex::Regex> {
    let compiled = patterns.iter().map(|pattern| {
        regex::Regex::new(pattern)
            .inspect_err(|e| warn!("Invalid regular expression '{pattern}': {e}"))
    });
    compiled.flatten().collect()
}

/// Orders two values by the lower one, with a missing value after any other.
fn lower_first<T: PartialOrd>(a: Option<T>, b: Option<T>) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => a.partial_cmp(&b).unwrap_or(Ordering::Equal),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Puts the mirrors with the most recent sync first, and those without one last.
fn sort_by_sync(mirrors: &mut [Mirror]) {
    // The time of each mirror stays the same during the sorting, unlike its age
    mirrors.sort_by_cached_key(|mirror| {
        let sync: Option<Timestamp> = mirror.last_sync.as_ref().and_then(|sync| sync.parse().ok());
        std::cmp::Reverse(sync)
    });
}

/// Puts the mirrors in the order of the countries given with `--country`, where `*` stands for all
/// the others, and otherwise in that of the alphabet. In each country, the best score comes first.
fn sort_by_country(mirrors: &mut [Mirror], config: &Config) {
    let wanted: Vec<_> = wanted_countries(config).map(str::to_lowercase).collect();
    let rank = |mirror: &Mirror| {
        let named = wanted
            .iter()
            .position(|country| country != ANY_COUNTRY && mirror.is_in(country));
        named.or_else(|| wanted.iter().position(|country| country == ANY_COUNTRY))
    };
    mirrors.sort_by(|a, b| lower_first(a.score, b.score));
    mirrors.sort_by_cached_key(|mirror| (rank(mirror), mirror.country_name().to_owned()));
}

/// Keeps the mirrors that `--latest` and `--score` ask for, the best first.
#[must_use]
pub fn select_mirrors(mut mirrors: Vec<Mirror>, config: &Config) -> Vec<Mirror> {
    if let Some(latest) = config.latest {
        debug!("Selecting {} latest mirrors", latest);
        sort_by_sync(&mut mirrors);
        mirrors.truncate(latest as usize);
    }

    if let Some(count) = config.score {
        debug!("Selecting {} mirrors with the best score", count);
        mirrors.sort_by(|a, b| lower_first(a.score, b.score));
        mirrors.truncate(count as usize);
    }

    mirrors
}

/// Puts the mirrors in the order of `--sort` and cuts the list to `--number`.
#[must_use]
pub fn sort_mirrors(mut mirrors: Vec<Mirror>, config: &Config) -> Vec<Mirror> {
    if let Some(sort_method) = &config.sort {
        debug!(
            "Sorting {} mirrors by method: {}",
            mirrors.len(),
            sort_method
        );
        match sort_method.as_str() {
            "age" => sort_by_sync(&mut mirrors),
            "score" => mirrors.sort_by(|a, b| lower_first(a.score, b.score)),
            "country" => sort_by_country(&mut mirrors, config),
            "delay" => mirrors.sort_by(|a, b| lower_first(a.delay, b.delay)),
            "duration" => mirrors.sort_by(|a, b| lower_first(a.duration_avg, b.duration_avg)),
            "duration-std" => {
                mirrors.sort_by(|a, b| lower_first(a.duration_stddev, b.duration_stddev));
            }
            _ => {}
        }
    }

    if let Some(number) = config.number {
        debug!("Limiting to {} mirrors", number);
        mirrors.truncate(number as usize);
    }

    info!(
        "Final mirror count after sorting/limiting: {}",
        mirrors.len()
    );
    mirrors
}

/// The first line of a mirrorlist, by which minamo knows its own.
pub const LIST_HEADER: &str = "# Arch Linux mirrorlist generated by minamo";

/// The mirrorlist for pacman. For a file, it names the command that wrote it.
#[must_use]
pub fn mirrorlist(mirrors: &[Mirror], command: Option<&str>) -> String {
    let mut text = format!("{LIST_HEADER}\n");
    let now = Timestamp::now().strftime("%Y-%m-%d %H:%M:%S UTC");
    let _ = writeln!(text, "# Generated on {now}");
    if let Some(command) = command {
        let command = command.replace(is_invisible_command, " ");
        let _ = writeln!(text, "# With: {command}");
        let _ = writeln!(text, "# Total mirrors: {}", mirrors.len());
    }
    let mut country = None;
    for mirror in mirrors {
        if country != Some(mirror.country_name()) {
            country = Some(mirror.country_name());
            let _ = writeln!(text, "\n# {}", mirror.country_name());
        }
        let _ = writeln!(text, "Server = {}$repo/os/$arch", mirror.url);
    }
    text
}
