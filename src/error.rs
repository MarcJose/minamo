// SPDX-FileCopyrightText: 2025 Marc Jose <marc@hahn-jose.de>
// SPDX-License-Identifier: MIT

//! The errors of minamo.

use crate::DEFAULT_URL;
use crate::i18n::tr_with;
use thiserror::Error;

/// What can go wrong.
#[derive(Error, Debug)]
pub enum MinamoError {
    /// A request failed.
    #[error("{}", tr_with("Network error: {error}", &[("error", &.0)]))]
    Network(#[source] reqwest::Error),

    /// The network is at fault, but not a single request.
    #[error("{}", tr_with("Network error: {error}", &[("error", &.0)]))]
    NetworkCustom(String),

    /// A file could not be read or written.
    #[error("{}", tr_with("File error: {error}", &[("error", &.0)]))]
    Io(#[from] std::io::Error),

    /// `--include` or `--exclude` is no valid regular expression.
    #[error("{}", tr_with("Invalid regular expression '{pattern}': {error}", &[("pattern", pattern), ("error", source)]))]
    Regex {
        /// The expression as the user wrote it
        pattern: String,
        /// What is wrong with it
        #[source]
        source: regex::Error,
    },

    /// An option has a value that it cannot have.
    #[error("{0}")]
    Validation(String),

    /// The cache could not be read or written.
    #[error("{0}")]
    Cache(String),

    /// The clock of the computer is before 1970.
    #[error("{}", tr_with("The clock of the computer is wrong: {error}", &[("error", &.0)]))]
    Time(#[from] std::time::SystemTimeError),

    /// Something is no valid JSON.
    #[error("{}", tr_with("Invalid JSON: {error}", &[("error", &.0)]))]
    Json(#[from] serde_json::Error),
}

/// Messages end up in logs and bug reports, so the address loses what can be secret.
impl From<reqwest::Error> for MinamoError {
    fn from(mut error: reqwest::Error) -> Self {
        if let Some(url) = error.url_mut() {
            hide_secrets(url);
        }
        Self::Network(error)
    }
}

/// Leaves only the server of an address that is not the one of Arch Linux. Everything else, the
/// path too, can be a password or a token.
fn hide_secrets(url: &mut reqwest::Url) {
    if url.as_str() == DEFAULT_URL {
        return;
    }
    // These fail only for an address without a server, which has no user either
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.set_path("...");
    url.set_query(None);
    url.set_fragment(None);
}

/// An address as messages may show it, such as `https://example.org/...`.
#[must_use]
pub fn without_secrets(url: &str) -> String {
    reqwest::Url::parse(url).map_or_else(
        |_| String::from("..."),
        |mut url| {
            hide_secrets(&mut url);
            url.into()
        },
    )
}

impl MinamoError {
    /// A [`MinamoError::NetworkCustom`] with this message.
    pub fn network(msg: impl Into<String>) -> Self {
        Self::NetworkCustom(msg.into())
    }

    /// A [`MinamoError::Validation`] with this message.
    pub fn validation(msg: impl Into<String>) -> Self {
        Self::Validation(msg.into())
    }

    /// A [`MinamoError::Cache`] with this message.
    pub fn cache(msg: impl Into<String>) -> Self {
        Self::Cache(msg.into())
    }

    /// A [`MinamoError::Regex`] for this expression.
    pub fn regex(pattern: impl Into<String>, source: regex::Error) -> Self {
        Self::Regex {
            pattern: pattern.into(),
            source,
        }
    }
}

/// A result with a [`MinamoError`].
pub type Result<T> = std::result::Result<T, MinamoError>;

/// Turns a condition or a missing value into an error.
pub trait ValidationExt<T> {
    /// Passes, or fails with this message.
    ///
    /// # Errors
    ///
    /// If the condition is false or the value is missing.
    fn validate(self, msg: &str) -> Result<T>;
}

impl<T> ValidationExt<T> for Option<T> {
    fn validate(self, msg: &str) -> Result<T> {
        self.ok_or_else(|| MinamoError::validation(msg))
    }
}

impl ValidationExt<()> for bool {
    /// Validates that a boolean condition is true, converting false to a validation error.
    fn validate(self, msg: &str) -> Result<()> {
        if self {
            Ok(())
        } else {
            Err(MinamoError::validation(msg))
        }
    }
}
