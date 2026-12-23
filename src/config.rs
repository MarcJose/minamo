// SPDX-FileCopyrightText: 2025 Marc Jose <marc@hahn-jose.de>
// SPDX-License-Identifier: MIT

//! Finds and reads the configuration file: options as on the command line, one or more per line.

use crate::MinamoError;
use crate::files::user_directory;
use crate::i18n::{tr, tr_with};
use std::fs;
use std::path::{Path, PathBuf};

/// Where the configuration file can be, in the order of the search.
#[must_use]
pub fn get_config_file_paths() -> Vec<PathBuf> {
    user_directory("XDG_CONFIG_HOME", ".config")
        .map(|directory| directory.join("minamo/config"))
        .into_iter()
        .collect()
}

/// The first configuration file that exists.
#[must_use]
pub fn find_config_file() -> Option<PathBuf> {
    get_config_file_paths()
        .into_iter()
        .find(|path| path.is_file())
}

/// Splits a line at spaces and tabs, except between quotes. A `#` at the start of a word begins a
/// comment.
///
/// # Errors
///
/// If a quote does not end.
pub fn parse_config_line(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;

    for character in line.chars() {
        match (character, quote) {
            (_, Some(open)) if character == open => quote = None,
            ('"' | '\'', None) => {
                quote = Some(character);
                // Between quotes, a word can be empty
                word.get_or_insert_default();
            }
            (' ' | '\t', None) => words.extend(word.take()),
            ('#', None) if word.is_none() => break,
            _ => word.get_or_insert_default().push(character),
        }
    }

    if quote.is_some() {
        return Err(tr("A quote does not end").to_string());
    }
    words.extend(word);
    Ok(words)
}

/// The options in a configuration file.
///
/// # Errors
///
/// If the file cannot be read, or a quote in it does not end.
pub fn parse_config_file(path: &Path) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let content = fs::read_to_string(path).map_err(|e| {
        tr_with(
            "Cannot read {path}: {error}",
            &[("path", &path.display()), ("error", &e)],
        )
    })?;
    Ok(parse_config(&content)?)
}

/// The options in the text of a configuration file.
///
/// # Errors
///
/// If a quote does not end.
pub fn parse_config(content: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();

    for (line_num, line) in content.lines().enumerate() {
        let line_args = parse_config_line(line).map_err(|e| {
            tr_with(
                "Line {line}: {error}",
                &[("line", &(line_num + 1)), ("error", &e)],
            )
        })?;

        args.extend(line_args);
    }

    Ok(args)
}

/// An error in a configuration file, which names the file.
pub(crate) fn unusable(path: &Path, error: &dyn std::fmt::Display) -> MinamoError {
    MinamoError::validation(tr_with(
        "The configuration file {path} cannot be used: {error}",
        &[("path", &path.display()), ("error", error)],
    ))
}

/// This configuration file with its options, or the first of the usual ones that exists.
///
/// # Errors
///
/// If the file cannot be read or has a mistake. To go on without its filters would give a
/// mirrorlist that nobody asked for.
pub fn load_config_from_file(
    path: Option<PathBuf>,
    verbose: bool,
) -> crate::Result<Option<(PathBuf, Vec<String>)>> {
    let Some(path) = path.or_else(find_config_file) else {
        return Ok(None);
    };
    let options = parse_config_file(&path).map_err(|error| unusable(&path, &error))?;
    if verbose {
        eprintln!("Loaded config from: {}", path.display());
    }
    Ok(Some((path, options)))
}
