// SPDX-FileCopyrightText: 2025 Marc Jose <marc@hahn-jose.de>
// SPDX-License-Identifier: MIT

//! The options of the command line, and how they merge with the configuration file.

use crate::config::{load_config_from_file, unusable};
use crate::i18n::{tr, tr_with};
use crate::{Config, Result};
use clap::builder::Styles;
use clap::error::ErrorKind;
use clap::{Arg, ArgAction, Command, value_parser};
use std::path::PathBuf;

/// The address of the mirror status without `--url`.
const DEFAULT_URL: &str = "https://archlinux.org/api/v1/mirrors/status/";

/// What `--sort` accepts.
pub const SORT_METHODS: [&str; 7] = [
    "age",
    "rate",
    "country",
    "score",
    "delay",
    "duration",
    "duration-std",
];

/// The frame of the help. clap has no translations, so it comes from here.
fn help_template() -> String {
    let styles = Styles::default();
    let header = styles.get_header();
    format!(
        "{{about-with-newline}}\n{header}{}:{header:#} {{usage}}\n\n{{all-args}}{{after-help}}",
        tr("Usage")
    )
}

/// The examples at the end of the help.
fn examples() -> String {
    let styles = Styles::default();
    let header = styles.get_header();
    format!(
        "{header}{}:{header:#}
  # {}
  minamo --country Germany --protocol https --age 12 --fastest 10

  # {}
  minamo --protocol https --sort score --number 20 --save /etc/pacman.d/mirrorlist

  # {}
  minamo --list-countries",
        tr("Examples"),
        tr("The ten fastest HTTPS mirrors in Germany that synchronized in the last 12 hours"),
        tr("Save a mirrorlist for pacman"),
        tr("Show the countries and how many mirrors each has")
    )
}

/// The options with their help texts.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn build_cli() -> Command {
    Command::new("minamo")
        .version(env!("CARGO_PKG_VERSION"))
        .about(tr("Retrieve and filter a list of the latest Arch Linux mirrors"))
        .help_template(help_template())
        .after_help(examples())
        // The last one counts, also for an alias in the shell that has options already
        .args_override_self(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .next_help_heading(tr("Filter"))
        .arg(
            Arg::new("country")
                .short('c')
                .long("country")
                .help(tr("Only mirrors in this country, by name or code; can be repeated"))
                .value_name("NAME_OR_CODE")
                .action(ArgAction::Append)
        )
        .arg(
            Arg::new("protocol")
                .short('p')
                .long("protocol")
                .help(tr("Only these protocols: http, https, ftp or rsync; can be repeated (default: all but rsync, which pacman cannot use)"))
                .value_name("PROTOCOL")
                .action(ArgAction::Append)
        )
        .arg(
            Arg::new("age")
                .short('a')
                .long("age")
                .help(tr("Only mirrors whose last sync is at most this many hours ago (0-8760, default: 24)"))
                .value_name("HOURS")
                .value_parser(value_parser!(f64))
        )
        .arg(
            Arg::new("delay")
                .long("delay")
                .help(tr("Only mirrors that are at most this many hours behind (0-720)"))
                .value_name("HOURS")
                .value_parser(value_parser!(f64))
        )
        .arg(
            Arg::new("completion-percent")
                .long("completion-percent")
                .help(tr("How complete a mirror must be at least, in percent (0-100, default: 100)"))
                .value_name("PERCENT")
                .value_parser(value_parser!(f64))
        )
        .arg(
            Arg::new("include")
                .short('i')
                .long("include")
                .help(tr("Only mirrors whose address matches this regular expression"))
                .value_name("REGEX")
                .action(ArgAction::Append)
        )
        .arg(
            Arg::new("exclude")
                .short('x')
                .long("exclude")
                .help(tr("No mirrors whose address matches this regular expression"))
                .value_name("REGEX")
                .action(ArgAction::Append)
        )
        .arg(
            Arg::new("ipv4")
                .long("ipv4")
                .help(tr_with("Only mirrors with {version}", &[("version", &"IPv4")]))
                .action(ArgAction::SetTrue)
        )
        .arg(
            Arg::new("ipv6")
                .long("ipv6")
                .help(tr_with("Only mirrors with {version}", &[("version", &"IPv6")]))
                .action(ArgAction::SetTrue)
        )
        .arg(
            Arg::new("isos")
                .long("isos")
                .help(tr("Only mirrors with ISO images"))
                .action(ArgAction::SetTrue)
        )
        .next_help_heading(tr("Order and number"))
        .arg(
            Arg::new("sort")
                .long("sort")
                .help(tr("Sort by age, rate (tested download speed), score, country, delay, duration (response time) or duration-std (its variation) (default: score)"))
                .value_name("METHOD")
                .value_parser(SORT_METHODS)
                .hide_possible_values(true)
        )
        .arg(
            Arg::new("number")
                .short('n')
                .long("number")
                .help(tr("Return at most this many mirrors (1-1000)"))
                .value_name("COUNT")
                .value_parser(value_parser!(u32))
        )
        .arg(
            Arg::new("fastest")
                .short('f')
                .long("fastest")
                .help(tr("Test the mirrors and keep only this many of the fastest (1-1000)"))
                .value_name("COUNT")
                .value_parser(value_parser!(u32))
        )
        .arg(
            Arg::new("latest")
                .short('l')
                .long("latest")
                .help(tr("Keep only this many mirrors with the most recent sync (1-1000)"))
                .value_name("COUNT")
                .value_parser(value_parser!(u32))
        )
        .arg(
            Arg::new("score")
                .long("score")
                .help(tr("Keep only this many mirrors with the best score (1-1000)"))
                .value_name("COUNT")
                .value_parser(value_parser!(u32))
        )
        .arg(
            Arg::new("threads")
                .long("threads")
                .help(tr("How many mirrors to test at the same time (1-100, default: 5)"))
                .value_name("COUNT")
                .value_parser(value_parser!(u32))
        )
        .next_help_heading(tr("Output"))
        .arg(
            Arg::new("save")
                .long("save")
                .help(tr("Save the mirrorlist to a file instead of printing it"))
                .value_name("FILE")
                .conflicts_with_all(["info", "list-countries"])
        )
        .arg(
            Arg::new("info")
                .long("info")
                .help(tr("Show the details of each mirror instead of a mirrorlist"))
                .action(ArgAction::SetTrue)
        )
        .arg(
            Arg::new("list-countries")
                .long("list-countries")
                .help(tr("Show the countries and how many mirrors each has"))
                .action(ArgAction::SetTrue)
        )
        .arg(
            Arg::new("quiet")
                .short('q')
                .long("quiet")
                .help(tr("Print only the mirrorlist and errors"))
                .action(ArgAction::SetTrue)
        )
        .arg(
            Arg::new("verbose")
                .long("verbose")
                .help(tr("Report each step on standard error"))
                .action(ArgAction::SetTrue)
        )
        .next_help_heading(tr("Network and cache"))
        .arg(
            Arg::new("connection-timeout")
                .long("connection-timeout")
                .help(tr("How long to wait for a connection, in seconds (1-300, default: 5)"))
                .value_name("SECONDS")
                .value_parser(value_parser!(u32))
        )
        .arg(
            Arg::new("download-timeout")
                .long("download-timeout")
                .help(tr("How long to wait for a download, in seconds (1-600, default: 5)"))
                .value_name("SECONDS")
                .value_parser(value_parser!(u32))
        )
        .arg(
            Arg::new("url")
                .long("url")
                .help(tr_with("The HTTPS address of the mirror status (default: {url})", &[("url", &DEFAULT_URL)]))
                .value_name("URL")
        )
        .arg(
            Arg::new("cache-timeout")
                .long("cache-timeout")
                .help(tr("How long the cached mirror status is valid, in seconds (60-86400, default: 300)"))
                .value_name("SECONDS")
                .value_parser(value_parser!(u32))
        )
        .arg(
            Arg::new("cache-info")
                .long("cache-info")
                .help(tr("Show what is in the cache and exit"))
                .action(ArgAction::SetTrue)
        )
        .arg(
            Arg::new("clear-cache")
                .long("clear-cache")
                .help(tr("Delete the cache and exit"))
                .action(ArgAction::SetTrue)
        )
        .next_help_heading(tr("Options"))
        .arg(
            Arg::new("config")
                .long("config")
                .help(tr("Read the options from this file instead of the usual ones"))
                .value_name("FILE")
                .value_parser(value_parser!(PathBuf))
                .conflicts_with("no-config")
        )
        .arg(
            Arg::new("no-config")
                .long("no-config")
                .help(tr("Read no configuration file"))
                .action(ArgAction::SetTrue)
        )
        .arg(
            Arg::new("help")
                .short('h')
                .long("help")
                .help(tr("Print this help"))
                .action(ArgAction::Help)
        )
        .arg(
            Arg::new("version")
                .short('V')
                .long("version")
                .help(tr("Print the version"))
                .action(ArgAction::Version)
        )
        // So that --age -1 is a value out of range, not an unknown option
        .mut_args(|arg| {
            if arg.get_action().takes_values() {
                arg.allow_negative_numbers(true)
            } else {
                arg
            }
        })
}

/// The value on the command line, or else the one in the configuration file.
#[must_use]
pub fn get_merged_value<T>(
    cli_matches: &clap::ArgMatches,
    config_matches: Option<&clap::ArgMatches>,
    arg_name: &str,
) -> Option<T>
where
    T: Clone + Send + Sync + 'static,
{
    if let Some(value) = cli_matches.get_one::<T>(arg_name) {
        Some(value.clone())
    } else if let Some(config) = config_matches {
        config.get_one::<T>(arg_name).cloned()
    } else {
        None
    }
}

/// All values on the command line, or else all of the configuration file, but never both.
#[must_use]
pub fn get_merged_many<T>(
    cli_matches: &clap::ArgMatches,
    config_matches: Option<&clap::ArgMatches>,
    arg_name: &str,
) -> Vec<T>
where
    T: Clone + Send + Sync + 'static,
{
    if let Some(values) = cli_matches.get_many::<T>(arg_name) {
        values.cloned().collect()
    } else if let Some(config) = config_matches {
        if let Some(values) = config.get_many::<T>(arg_name) {
            values.cloned().collect()
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    }
}

/// Whether a switch is on in one of the two. The command line cannot turn it off again.
#[must_use]
pub fn get_merged_flag(
    cli_matches: &clap::ArgMatches,
    config_matches: Option<&clap::ArgMatches>,
    arg_name: &str,
) -> bool {
    if cli_matches.get_flag(arg_name) {
        true
    } else if let Some(config) = config_matches {
        config.get_flag(arg_name)
    } else {
        false
    }
}

/// The options of the command line together with those of the configuration file.
///
/// # Errors
///
/// If the configuration file cannot be used.
pub fn parse_args(cli_matches: &clap::ArgMatches) -> Result<Config> {
    let verbose = cli_matches.get_flag("verbose") && !cli_matches.get_flag("quiet");
    let file = if cli_matches.get_flag("no-config") {
        None
    } else {
        let path = cli_matches.get_one::<PathBuf>("config").cloned();
        load_config_from_file(path, verbose)?
    };
    let config_matches = file
        .map(|(path, options)| {
            parse_config_options(options).map_err(|error| unusable(&path, &error))
        })
        .transpose()?;
    Ok(merge(cli_matches, config_matches.as_ref()))
}

/// Reads the options of the configuration file, or says what is wrong with them.
fn parse_config_options(options: Vec<String>) -> std::result::Result<clap::ArgMatches, String> {
    let program = std::iter::once("minamo".to_owned());
    let only_here = || {
        tr("--help, --version, --config, --no-config, --cache-info and --clear-cache work only on the command line")
            .to_owned()
    };
    let matches = build_cli()
        .try_get_matches_from(program.chain(options))
        .map_err(|error| match error.kind() {
            ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => only_here(),
            // Without the usage, which is about the command line
            _ => {
                let text = error.to_string();
                let reason = text.split("\n\n").next().unwrap_or_default();
                reason.trim_start_matches("error: ").trim_end().to_owned()
            }
        })?;
    let has = |flag| matches.get_flag(flag);
    if has("cache-info") || has("clear-cache") || has("no-config") || matches.contains_id("config")
    {
        return Err(only_here());
    }
    Ok(matches)
}

/// A number that limits something, where 0 means no limit.
fn limit(value: Option<u32>) -> Option<u32> {
    value.filter(|&number| number != 0)
}

/// The options of both, where the command line comes first, with the defaults for the rest.
///
/// Without options, a mirrorlist would have hundreds of mirrors in no order, some of them months
/// old. So it has only those that synchronized within a day, the best first.
#[must_use]
pub fn merge(cli_matches: &clap::ArgMatches, config_matches: Option<&clap::ArgMatches>) -> Config {
    let from_command_line = |flag| cli_matches.get_flag(flag);
    let details = from_command_line("info") || from_command_line("list-countries");
    let save_here = cli_matches.contains_id("save");
    let fastest = limit(get_merged_value(cli_matches, config_matches, "fastest"));
    let latest = limit(get_merged_value(cli_matches, config_matches, "latest"));
    let score = limit(get_merged_value(cli_matches, config_matches, "score"));
    let sort = get_merged_value(cli_matches, config_matches, "sort").or_else(|| {
        // These have an order of their own
        let ordered = fastest.or(latest).or(score).is_some();
        (!ordered).then(|| "score".to_owned())
    });
    Config {
        connection_timeout: get_merged_value(cli_matches, config_matches, "connection-timeout")
            .unwrap_or(5u32),
        download_timeout: get_merged_value(cli_matches, config_matches, "download-timeout")
            .unwrap_or(5u32),
        url: get_merged_value(cli_matches, config_matches, "url")
            .unwrap_or(DEFAULT_URL.to_string()),

        cache_timeout: get_merged_value(cli_matches, config_matches, "cache-timeout")
            .unwrap_or(300u32),

        threads: get_merged_value(cli_matches, config_matches, "threads"),

        list_countries: from_command_line("list-countries")
            || !save_here
                && !from_command_line("info")
                && get_merged_flag(cli_matches, config_matches, "list-countries"),
        // What the command line asks for wins against the file
        save_path: get_merged_value(cli_matches, config_matches, "save")
            .filter(|_| save_here || !details),
        info: from_command_line("info")
            || !save_here && get_merged_flag(cli_matches, config_matches, "info"),
        verbose: get_merged_flag(cli_matches, config_matches, "verbose"),
        quiet: get_merged_flag(cli_matches, config_matches, "quiet"),

        sort,

        age: Some(get_merged_value(cli_matches, config_matches, "age").unwrap_or(24.0))
            .filter(|&hours| hours != 0.0),
        delay: get_merged_value(cli_matches, config_matches, "delay"),

        countries: get_merged_many(cli_matches, config_matches, "country"),

        protocols: get_merged_many(cli_matches, config_matches, "protocol"),
        completion_percent: get_merged_value(cli_matches, config_matches, "completion-percent")
            .unwrap_or(100.0f64),
        ipv4: get_merged_flag(cli_matches, config_matches, "ipv4"),
        ipv6: get_merged_flag(cli_matches, config_matches, "ipv6"),
        isos: get_merged_flag(cli_matches, config_matches, "isos"),

        include_regex: get_merged_many(cli_matches, config_matches, "include"),
        exclude_regex: get_merged_many(cli_matches, config_matches, "exclude"),

        fastest,
        latest,
        score,
        number: limit(get_merged_value(cli_matches, config_matches, "number")),
    }
}
