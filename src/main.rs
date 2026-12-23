// SPDX-FileCopyrightText: 2025 Marc Jose <marc@hahn-jose.de>
// SPDX-License-Identifier: MIT

//! The program: fetches the mirror status, tests mirrors and writes the mirrorlist.

#![forbid(unsafe_code)]

use std::cmp::Reverse;
use std::collections::HashMap;
use std::error::Error as _;
use std::fmt::{Display, Write as _};
use std::fs;
use std::io::{IsTerminal as _, Read as _, Write as _};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::HeaderValue;
use tokio::task::JoinSet;

use colored::{ColoredString, Colorize};
use indicatif::{ProgressBar, ProgressStyle};

use tracing::{debug, info};

use minamo::{
    Config, LIST_HEADER, MinamoError, Mirror, MirrorStatus, Result,
    cache::{PersistentCache, clear_cache, get_cache_stats, load_cache, save_cache},
    check_countries,
    cli::{build_cli, parse_args},
    error::without_secrets,
    files::{replace_file, target_of},
    filter_mirrors,
    i18n::{self, tr, tr_with},
    mirrorlist,
    performance::{LARGE, SMALL, measure},
    select_mirrors, sort_mirrors, validate_save_path,
};

/// The seconds since 1970.
fn get_current_timestamp() -> Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(MinamoError::from)
}

#[allow(clippy::cast_precision_loss)]
fn cache_age_hours(current_time: u64, cache_timestamp: u64) -> f64 {
    let age_seconds = current_time.saturating_sub(cache_timestamp);
    age_seconds as f64 / 3600.0
}

/// The client for the mirror status, which takes HTTPS only.
fn create_secure_client(config: &Config) -> Result<reqwest::Client> {
    let client = client_builder(config).https_only(true).build()?;

    if config.verbose && !config.quiet {
        eprintln!("Created secure HTTP client with TLS 1.2+ and redirect limits");
    }

    Ok(client)
}

/// The client for testing mirrors. It also takes HTTP, which many mirrors offer: only the time
/// of the answer counts, and nothing of its content is used.
fn create_test_client(config: &Config) -> Result<reqwest::Client> {
    // The packages are compressed already, and their size counts as it is
    let redirect = reqwest::redirect::Policy::custom(|attempt| {
        let from_https = attempt
            .previous()
            .last()
            .is_some_and(|url| url.scheme() == "https");
        if attempt.previous().len() > 3 {
            attempt.error("too many redirects")
        } else if from_https && attempt.url().scheme() != "https" {
            attempt.error("a redirect from HTTPS to HTTP")
        } else {
            attempt.follow()
        }
    });
    Ok(client_builder(config)
        .redirect(redirect)
        .no_gzip()
        .build()?)
}

fn client_builder(config: &Config) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(u64::from(config.connection_timeout)))
        .timeout(Duration::from_secs(u64::from(config.download_timeout)))
        // The servers need not know from where a redirect came
        .referer(false)
        .user_agent(format!(
            "minamo/{} (Arch Linux mirror tool; +https://github.com/MarcJose/minamo)",
            env!("CARGO_PKG_VERSION")
        ))
        .min_tls_version(reqwest::tls::Version::TLS_1_2)
        // Security: Limit redirects to prevent infinite redirect loops
        .redirect(reqwest::redirect::Policy::limited(3))
}

/// The mirrors from the cache while it is fresh, or else from the server.
async fn fetch_mirrors(config: &Config) -> Result<Vec<Mirror>> {
    let current_time = get_current_timestamp()?;

    let cached = load_cache()
        .ok()
        .flatten()
        .filter(|cache| cache.is_for(&config.url));
    if let Some(cache) = &cached {
        if cache.is_valid(config.cache_timeout) {
            if config.verbose && !config.quiet {
                eprintln!(
                    "Using persistent cache ({} mirrors, {:.1}h old)",
                    cache.mirrors.len(),
                    cache_age_hours(current_time, cache.timestamp)
                );
            }
            return Ok(cache.mirrors.clone());
        } else if config.verbose && !config.quiet {
            eprintln!("Persistent cache expired, asking the server");
        }
    }

    let client = create_secure_client(config)?;
    let mut answer = ask_server(&client, config, cached.clone(), current_time).await;
    if let Err(MinamoError::Network(error)) = &answer {
        debug!("Trying once more after: {error:?}");
        tokio::time::sleep(Duration::from_secs(1)).await;
        answer = ask_server(&client, config, cached.clone(), current_time).await;
    }
    match (answer, cached) {
        (Ok(cache), _) => {
            update_cache(&cache, config);
            Ok(cache.mirrors)
        }
        // The filters go by the time of the last sync, so an old copy can still be right
        (Err(error), Some(old)) => {
            let hours = format!("{:.1}", cache_age_hours(current_time, old.timestamp));
            let warning = tr_with(
                "{error}. The mirror status from {hours} h ago is used instead.",
                &[("error", &message(&error)), ("hours", &hours)],
            );
            eprintln!("{}: {warning}", for_errors(tr("Warning").yellow().bold()));
            Ok(old.mirrors)
        }
        (Err(error), None) => Err(error),
    }
}

/// Gets the mirror status from the server, as a cache for the next run.
///
/// The request has the `ETag` of the cached copy, so that the server need not send the same again.
/// If nothing changed, the copy comes back as new, and the cache timeout starts again.
async fn ask_server(
    client: &reqwest::Client,
    config: &Config,
    cached: Option<PersistentCache>,
    current_time: u64,
) -> Result<PersistentCache> {
    info!(
        "Fetching mirror data from: {}",
        without_secrets(&config.url)
    );
    let mut request_builder = client.get(&config.url);
    // Without one that a damaged cache cannot give, the server sends everything again
    let etag = cached.as_ref().and_then(|cache| cache.etag.as_ref());
    if let Some(etag) = etag.and_then(|etag| HeaderValue::from_str(etag).ok()) {
        debug!("Using conditional request with ETag: {:?}", etag);
        request_builder = request_builder.header("If-None-Match", etag);
    }
    let response = request_builder.send().await?.error_for_status()?;

    if response.status() == reqwest::StatusCode::NOT_MODIFIED {
        let Some(mut cache) = cached else {
            return Err(MinamoError::network(
                "Received 304 Not Modified but no cache available",
            ));
        };
        if config.verbose && !config.quiet {
            eprintln!("Server returned 304 Not Modified - data unchanged, using cache");
        }
        cache.timestamp = current_time;
        return Ok(cache);
    }

    let response_etag = response
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .map(std::string::ToString::to_string);

    if let Some(ref etag) = response_etag {
        debug!("Received ETag from server: {}", etag);
    }

    let answer = read_body(response, MAX_STATUS_BYTES).await?;
    let mirror_status: MirrorStatus = serde_json::from_slice(&answer)?;
    if mirror_status.urls.is_empty() {
        return Err(MinamoError::network(tr(
            "The answer of the server has no mirrors",
        )));
    }

    if config.verbose && !config.quiet {
        eprintln!("Retrieved {} mirrors", mirror_status.urls.len());
        eprintln!("Last check: {}", mirror_status.last_check);
        if let Some(cutoff) = mirror_status.cutoff {
            eprintln!("Cutoff: {cutoff}");
        }
        if let Some(num_checks) = mirror_status.num_checks {
            eprintln!("Number of checks: {num_checks}");
        }
        if let Some(check_frequency) = mirror_status.check_frequency {
            eprintln!("Check frequency: {check_frequency} seconds");
        }
    }

    Ok(PersistentCache::new(
        config.url.clone(),
        mirror_status.urls,
        current_time,
        response_etag,
    ))
}

/// The most that the mirror status may have. It has about 500 KB.
const MAX_STATUS_BYTES: usize = 16 * 1024 * 1024;

/// Reads an answer, up to this many bytes.
async fn read_body(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if body.len() + chunk.len() > limit {
            return Err(MinamoError::network(tr(
                "The answer of the server is too large",
            )));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Writes the cache. A failure is no error, as the mirrors are there all the same.
fn update_cache(cache: &PersistentCache, config: &Config) {
    let result = save_cache(cache);
    if config.verbose && !config.quiet {
        match result {
            Ok(()) => eprintln!("Saved {} mirrors to persistent cache", cache.mirrors.len()),
            Err(e) => eprintln!("Warning: Failed to save persistent cache: {e}"),
        }
    }
}

/// How many mirrors are tested at the same time without `--threads`. More of them share the
/// bandwidth and make each other look slower.
const DEFAULT_THREADS: u32 = 5;

/// Whether the options need a test of the mirrors.
fn needs_rating(config: &Config) -> bool {
    config.fastest.is_some() || config.sort.as_deref() == Some("rate")
}

/// What a test told about a mirror, the best first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rating {
    /// The speed with the large sample
    Fast(Reverse<u64>),
    /// The speed with the small sample, for a mirror that was not among the best with it
    Near(Reverse<u64>),
    Failed,
}

/// How many mirrors get the large sample: twice as many as are wanted, as the small one can be
/// wrong about them, but not so many that it takes minutes.
fn finalists(config: &Config) -> usize {
    let wanted = config.fastest.or(config.number).unwrap_or(10) as usize;
    (wanted * 2).clamp(5, 20)
}

/// Tests the mirrors and returns them with the fastest first.
///
/// At most `threads` mirrors are tested at the same time with the small sample. The best of them
/// get the large one, each alone, since they would share the connection of the user. With
/// `--fastest`, only that many remain, and none that failed. Otherwise, those that failed come
/// last.
async fn rate_mirrors(mirrors: Vec<Mirror>, threads: u32, config: &Config) -> Result<Vec<Mirror>> {
    let count = mirrors.len();
    if count == 0 {
        return Ok(mirrors);
    }
    let client = create_test_client(config)?;
    let verbose = config.verbose && !config.quiet;
    let report = move |mirror: &Mirror, speed: &std::result::Result<u64, String>| {
        if verbose {
            match speed {
                Ok(speed) => eprintln!("{}: {} KB/s", mirror.url, speed / 1024),
                Err(error) => eprintln!("{} failed: {error}", mirror.url),
            }
        }
    };

    let finalists = finalists(config).min(count);
    let pb = if config.verbose || config.quiet {
        ProgressBar::hidden()
    } else {
        ProgressBar::new((count + finalists) as u64)
    };
    pb.set_style(
        ProgressStyle::default_bar()
            .template("{spinner:.green} [{elapsed_precise}] [{bar:40.cyan/blue}] {pos}/{len} {msg}")
            .unwrap_or_else(|_| ProgressStyle::default_bar())
            .progress_chars("#>-"),
    );
    pb.set_message(tr("Testing mirrors..."));

    let mut waiting = mirrors.into_iter().enumerate();
    let mut set = JoinSet::new();
    let mut rated = Vec::with_capacity(count);
    loop {
        while set.len() < threads.max(1) as usize
            && let Some((position, mirror)) = waiting.next()
        {
            let client = client.clone();
            set.spawn(async move {
                let speed = measure(&client, &mirror, SMALL).await;
                report(&mirror, &speed);
                let rating = speed.map_or(Rating::Failed, |speed| Rating::Near(Reverse(speed)));
                (rating, position, mirror)
            });
        }
        let Some(result) = set.join_next().await else {
            break;
        };
        rated.push(result.map_err(|e| MinamoError::network(format!("Mirror test failed: {e}")))?);
        pb.inc(1);
    }

    // Equal ones stay in the order they had
    rated.sort_by_key(|(rating, position, _)| (*rating, *position));
    for (rating, _, mirror) in rated.iter_mut().take(finalists) {
        if *rating != Rating::Failed {
            let speed = measure(&client, mirror, LARGE).await;
            report(mirror, &speed);
            *rating = speed.map_or(Rating::Failed, |speed| Rating::Fast(Reverse(speed)));
        }
        pb.inc(1);
    }
    rated.sort_by_key(|(rating, position, _)| (*rating, *position));
    pb.finish_and_clear();

    if !matches!(rated.first(), Some((Rating::Fast(_), ..))) {
        return Err(MinamoError::network(tr_with(
            "None of the {count} mirrors could be tested",
            &[("count", &count)],
        )));
    }
    if let Some(fastest) = config.fastest {
        rated.retain(|(rating, ..)| *rating != Rating::Failed);
        rated.truncate(fastest as usize);
    }

    Ok(rated.into_iter().map(|(_, _, mirror)| mirror).collect())
}

/// Writes the mirrorlist for `--save`.
fn save_mirrorlist_to_file(mirrors: &[Mirror], path: &str, config: &Config) -> Result<()> {
    let cannot_write = |error: std::io::Error| {
        MinamoError::validation(tr_with(
            "Cannot write {path}: {error}",
            &[("path", &path), ("error", &error)],
        ))
    };
    if let Some(kept) = keep_foreign_list(Path::new(path)).map_err(cannot_write)?
        && !config.quiet
    {
        eprintln!(
            "{}",
            tr_with(
                "The previous list is in {path}",
                &[("path", &kept.display())]
            )
        );
    }
    replace_file(
        Path::new(path),
        &mirrorlist(mirrors, Some(&command(std::env::args_os().skip(1)))),
    )
    .map_err(cannot_write)
}

/// The command line, for the header of the mirrorlist. Everybody can read that file, so the value
/// of `--url`, which can have a password or a token, is left out.
fn command(arguments: impl Iterator<Item = std::ffi::OsString>) -> String {
    let mut text = String::from("minamo");
    let mut secret = false;
    for argument in arguments {
        let argument = argument.to_string_lossy();
        if std::mem::take(&mut secret) {
            continue;
        }
        if argument == "--url" || argument.starts_with("--url=") {
            secret = argument == "--url";
            text.push_str(" --url ...");
            continue;
        }
        let quote = if argument.contains(char::is_whitespace) {
            "'"
        } else {
            ""
        };
        let _ = write!(text, " {quote}{argument}{quote}");
    }
    text
}

/// Copies a list that minamo did not write to a file with `.orig` after its name, and gives the
/// name of that file. It is there for good: what it holds already, minamo never replaces.
fn keep_foreign_list(path: &Path) -> std::io::Result<Option<PathBuf>> {
    let target = target_of(path)?;
    match fs::metadata(&target) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
        // A pipe is not read
        Ok(metadata) if !metadata.is_file() => return Ok(None),
        Ok(_) => {}
    }
    // One handle for everything, so that nobody can swap the file in between
    let mut source = fs::File::open(&target)?;
    let metadata = source.metadata()?;
    let mut old = Vec::new();
    source.read_to_end(&mut old)?;
    if old.is_empty() || old.starts_with(LIST_HEADER.as_bytes()) {
        return Ok(None);
    }
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".orig");
    let kept = target.with_file_name(name);
    // For nobody else until it has the owner and the permissions of the old one
    let mut options = fs::OpenOptions::new();
    let mut file = match options.write(true).create_new(true).mode(0o600).open(&kept) {
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Ok(None),
        result => result?,
    };
    file.write_all(&old)
        .and_then(|()| {
            let _ = std::os::unix::fs::fchown(&file, Some(metadata.uid()), Some(metadata.gid()));
            // Without the bits that let a program run as its owner
            file.set_permissions(fs::Permissions::from_mode(metadata.mode() & 0o777))
        })
        .and_then(|()| file.sync_all())
        .inspect_err(|_| {
            let _ = fs::remove_file(&kept);
        })?;
    Ok(Some(kept))
}

/// Writes to standard output. A reader that wants no more, such as `head`, is no error.
fn print(text: &str) -> Result<()> {
    let mut output = std::io::stdout().lock();
    match output
        .write_all(text.as_bytes())
        .and_then(|()| output.flush())
    {
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        result => Ok(result?),
    }
}

/// A text for standard error, without its color if that is no terminal. `colored` only looks at
/// standard output.
fn for_errors(text: ColoredString) -> ColoredString {
    if std::io::stderr().is_terminal() {
        text
    } else {
        text.clear()
    }
}

/// Adds a line of the details of a mirror or the cache.
fn show(out: &mut String, label: &str, value: impl Display) {
    let _ = writeln!(out, "{}: {value}", label.bright_blue().bold());
}

/// A text in green if the value is good, in yellow if it is fair, and in red otherwise.
fn graded(text: &str, good: bool, fair: bool) -> ColoredString {
    if good {
        text.green()
    } else if fair {
        text.yellow()
    } else {
        text.red()
    }
}

/// Adds everything about a mirror, for `--info`.
fn show_details(out: &mut String, mirror: &Mirror) {
    let unknown = || tr("Unknown").dimmed();
    let yes_or_no = |value: bool| graded(if value { tr("Yes") } else { tr("No") }, value, false);

    show(out, "URL", &mirror.url);
    show(out, tr("Protocol"), &mirror.protocol);
    show(out, tr("Country"), country(mirror));

    let last_sync = match (&mirror.last_sync, mirror.last_sync_hours()) {
        (Some(sync), Some(hours)) => {
            let ago = tr_with("{hours} h ago", &[("hours", &format!("{hours:.1}"))]);
            format!("{} ({ago})", graded(sync, hours < 6.0, hours < 24.0)).into()
        }
        (Some(sync), None) => sync.normal(),
        (None, _) => unknown(),
    };
    show(out, tr("Last sync"), last_sync);

    let completion = mirror.completion_pct.map_or_else(unknown, |part| {
        graded(&format!("{:.1}%", part * 100.0), part >= 1.0, part >= 0.95)
    });
    show(out, tr("Completion"), completion);

    let delay = mirror.delay.map_or_else(unknown, |delay| {
        let hours = mirror.delay_hours().unwrap_or_default();
        graded(
            &format!("{delay} s ({hours:.1} h)"),
            hours < 2.0,
            hours < 12.0,
        )
    });
    show(out, tr("Delay"), delay);

    let score = mirror.score.map(|score| format!("{score:.2}").normal());
    show(out, tr("Score"), score.unwrap_or_else(unknown));
    show(out, tr("Active"), yes_or_no(mirror.active));
    show(out, tr("ISO images"), yes_or_no(mirror.isos));
    show(out, "IPv4", yes_or_no(mirror.ipv4));
    show(out, "IPv6", yes_or_no(mirror.ipv6));
    if let Some(average) = mirror.duration_avg {
        show(out, tr("Average response time"), format!("{average:.2} s"));
    }
    if let Some(deviation) = mirror.duration_stddev {
        show(
            out,
            tr("Variation of the response time"),
            format!("{deviation:.2} s"),
        );
    }
    if !mirror.details.is_empty() {
        show(out, tr("Details"), &mirror.details);
    }
    let _ = writeln!(out, "{}", "---".dimmed());
}

/// The mirrorlist, or the details of each mirror with `--info`.
fn generate_mirrorlist(mirrors: &[Mirror], config: &Config) -> String {
    if !config.info {
        return mirrorlist(mirrors, None);
    }
    let mut text = String::new();
    for mirror in mirrors {
        show_details(&mut text, mirror);
    }
    text
}

/// The country of a mirror with its code. Worldwide mirrors have none.
fn country(mirror: &Mirror) -> String {
    if mirror.country_code.is_empty() {
        return mirror.country_name().to_owned();
    }
    format!("{} ({})", mirror.country_name(), mirror.country_code)
}

/// How many mirrors each country has.
fn list_countries(mirrors: &[Mirror]) -> String {
    let mut text = String::new();
    let out = &mut text;
    let mut country_counts: HashMap<String, i32> = HashMap::new();

    for mirror in mirrors {
        *country_counts.entry(country(mirror)).or_insert(0) += 1;
    }

    let mut countries: Vec<_> = country_counts.into_iter().collect();
    countries.sort_by(|a, b| a.0.cmp(&b.0));

    let _ = writeln!(out, "{:<30} {}", tr("Country"), tr("Mirrors"));
    let _ = writeln!(out, "{}", "-".repeat(38));
    for (country, count) in countries {
        let _ = writeln!(out, "{country:<30} {count}");
    }
    text
}

/// Sets up the log. `RUST_LOG` replaces the level that the options ask for.
fn init_logging(verbose: bool, quiet: bool) {
    use tracing_subscriber::{EnvFilter, fmt};

    let level = if quiet {
        "minamo=off"
    } else if verbose {
        "minamo=debug"
    } else {
        "minamo=warn"
    };

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(level));

    // Standard output is for the mirrorlist alone
    fmt()
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none())
        .with_env_filter(filter)
        .with_target(false)
        .with_file(false)
        .with_line_number(false)
        .init();
}

/// Carries out `--clear-cache` and `--cache-info`, and tells whether one of them was there.
fn handle_cache_commands(cli_matches: &clap::ArgMatches) -> Result<bool> {
    if cli_matches.get_flag("clear-cache") {
        clear_cache()?;
        print(&format!("{}\n", tr("Cache deleted").green().bold()))?;
        return Ok(true);
    }

    if cli_matches.get_flag("cache-info") {
        let mut text = String::new();
        let out = &mut text;
        if let Some(stats) = get_cache_stats()? {
            show(out, tr("Size"), stats.size_human());
            show(out, tr("Mirrors"), stats.mirror_count);
            show(out, tr("Age"), format!("{:.1} h", stats.age_hours()));
            show(out, tr("Version"), stats.cache_version);
            if let Some(etag) = stats.etag {
                show(out, "ETag", etag);
            }
        } else {
            let _ = writeln!(out, "{}", tr("No cache found").yellow());
        }
        print(&text)?;
        return Ok(true);
    }

    Ok(false)
}

/// The message of an error and, if it does not say so itself, what is behind it.
fn message(error: &MinamoError) -> String {
    if let MinamoError::Network(error) = error
        && error.is_timeout()
    {
        return tr(
            "The server did not answer in time, --connection-timeout and --download-timeout give it more",
        )
        .to_owned();
    }
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(next) = source.and_then(std::error::Error::source) {
        source = Some(next);
    }
    if let Some(cause) = source.map(ToString::to_string)
        && !text.contains(&cause)
    {
        let _ = write!(text, ": {cause}");
    }
    text
}

fn main() -> ExitCode {
    i18n::install();
    let result = tokio::runtime::Runtime::new()
        .map_err(MinamoError::from)
        .and_then(|runtime| {
            let result = runtime.block_on(run());
            // A lookup of a name can go on for long after its timeout
            runtime.shutdown_background();
            result
        });
    if let Err(error) = result {
        eprintln!(
            "{}: {}",
            for_errors(tr("Error").red().bold()),
            message(&error)
        );
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// The way through the program, as `docs/architecture.md` describes it.
async fn run() -> Result<()> {
    let command_line = build_cli().get_matches();
    if handle_cache_commands(&command_line)? {
        return Ok(());
    }
    let mut config = parse_args(&command_line)?;
    init_logging(config.verbose, config.quiet);

    config.validate()?;

    info!("Starting minamo with configuration");
    debug!(
        "Configuration: {:#?}",
        Config {
            url: without_secrets(&config.url),
            ..config.clone()
        }
    );

    // Before the mirrors are tested, which can take a while
    if let Some(save_path) = &config.save_path {
        validate_save_path(save_path)?;
    }

    let mirrors = fetch_mirrors(&config).await?;

    if config.list_countries {
        // Where else there are mirrors is the question, whatever country the file has
        config.countries.clear();
        return print(&list_countries(&filter_mirrors(mirrors, &config)));
    }

    check_countries(&mirrors, &config)?;

    let matching = filter_mirrors(mirrors, &config);
    let matching_count = matching.len();
    let mut selected = select_mirrors(matching, &config);

    if needs_rating(&config) {
        let threads = config.threads.unwrap_or(DEFAULT_THREADS);
        if config.verbose && !config.quiet {
            eprintln!("Testing {} mirrors, {threads} at a time", selected.len());
        }
        selected = rate_mirrors(selected, threads, &config).await?;
    }

    let sorted_mirrors = sort_mirrors(selected, &config);

    if let Some(save_path) = &config.save_path {
        // pacman cannot work with an empty mirrorlist, so the old one stays
        if sorted_mirrors.is_empty() {
            return Err(MinamoError::validation(tr_with(
                "No mirror matches the options, {path} is unchanged",
                &[("path", save_path)],
            )));
        }
        save_mirrorlist_to_file(&sorted_mirrors, save_path, &config)?;

        if !config.quiet {
            let saved = tr_with(
                "Saved {count} of {matching} matching mirrors to {path}",
                &[
                    ("count", &sorted_mirrors.len()),
                    ("matching", &matching_count),
                    ("path", save_path),
                ],
            );
            eprintln!("{}", for_errors(saved.green().bold()));
        }
    } else if sorted_mirrors.is_empty() {
        return Err(MinamoError::validation(tr("No mirror matches the options")));
    } else {
        print(&generate_mirrorlist(&sorted_mirrors, &config))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    use tempfile::TempDir;

    // Test get_current_timestamp function
    #[test]
    fn test_get_current_timestamp() {
        let timestamp = get_current_timestamp().unwrap();
        let system_timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();

        // Should be within a few seconds of system time
        #[allow(clippy::cast_possible_wrap)]
        let time_diff = (timestamp as i64 - system_timestamp as i64).abs();
        assert!(time_diff < 5);
    }

    // Test create_secure_client function
    #[test]
    fn test_create_secure_client() {
        let config = Config::default();
        let client = create_secure_client(&config).unwrap();

        // Should successfully create a client
        // Just verify we got a client object back
        let _ = client;
    }

    #[test]
    fn test_create_secure_client_with_custom_config() {
        let config = Config {
            connection_timeout: 10,
            download_timeout: 30,
            verbose: true,
            ..Default::default()
        };

        let client = create_secure_client(&config).unwrap();
        // Should successfully create a client with custom config
        let _ = client;
    }

    // Test init_logging function
    // Note: tracing can only be initialized once per process
    #[test]
    fn test_init_logging() {
        // Try to initialize logging - it might already be initialized by other tests
        // This should not panic either way
        std::panic::catch_unwind(|| init_logging(true, false)).ok();
        std::panic::catch_unwind(|| init_logging(false, false)).ok();
        std::panic::catch_unwind(|| init_logging(false, true)).ok();
    }

    // Test save_mirrorlist_to_file function
    #[test]
    fn test_save_mirrorlist_to_file() {
        let temp_dir = TempDir::new().unwrap();
        let file_path = temp_dir.path().join("test_mirrorlist");

        let mirrors = vec![Mirror {
            url: "https://example.com/archlinux/".to_string(),
            protocol: "https".to_string(),
            country: "Test Country".to_string(),
            country_code: "TC".to_string(),
            last_sync: Some("2023-01-01T00:00:00Z".to_string()),
            completion_pct: Some(1.0),
            delay: Some(3600),
            duration_avg: Some(0.5),
            duration_stddev: Some(0.1),
            score: Some(2.5),
            active: true,
            isos: true,
            ipv4: true,
            ipv6: false,
            details: "Test mirror".to_string(),
        }];

        let config = Config::default();
        let result = save_mirrorlist_to_file(&mirrors, file_path.to_str().unwrap(), &config);

        assert!(result.is_ok());
        assert!(file_path.exists());

        let content = std::fs::read_to_string(&file_path).unwrap();
        assert!(content.contains("# Arch Linux mirrorlist generated by minamo"));
        assert!(content.contains("Server = https://example.com/archlinux/"));
    }

    #[test]
    fn test_save_mirrorlist_to_file_verbose() {
        let temp_dir = TempDir::new().unwrap();
        let file_path = temp_dir.path().join("test_mirrorlist_verbose");

        let mirrors = vec![Mirror {
            url: "https://verbose.example.com/archlinux/".to_string(),
            protocol: "https".to_string(),
            country: "Verbose Country".to_string(),
            country_code: "VC".to_string(),
            last_sync: Some("2023-01-01T00:00:00Z".to_string()),
            completion_pct: Some(1.0),
            delay: Some(3600),
            duration_avg: Some(0.5),
            duration_stddev: Some(0.1),
            score: Some(2.5),
            active: true,
            isos: true,
            ipv4: true,
            ipv6: false,
            details: "Verbose test mirror".to_string(),
        }];

        let config = Config {
            verbose: true,
            ..Default::default()
        };

        let result = save_mirrorlist_to_file(&mirrors, file_path.to_str().unwrap(), &config);
        assert!(result.is_ok());
    }

    // Test list_countries function
    #[test]
    fn test_list_countries() {
        let mirrors = vec![
            Mirror {
                url: "https://germany.example.com/archlinux/".to_string(),
                protocol: "https".to_string(),
                country: "Germany".to_string(),
                country_code: "DE".to_string(),
                last_sync: Some("2023-01-01T00:00:00Z".to_string()),
                completion_pct: Some(1.0),
                delay: Some(3600),
                duration_avg: Some(0.5),
                duration_stddev: Some(0.1),
                score: Some(2.5),
                active: true,
                isos: true,
                ipv4: true,
                ipv6: false,
                details: "German mirror".to_string(),
            },
            Mirror {
                url: "https://france.example.com/archlinux/".to_string(),
                protocol: "https".to_string(),
                country: "France".to_string(),
                country_code: "FR".to_string(),
                last_sync: Some("2023-01-01T00:00:00Z".to_string()),
                completion_pct: Some(1.0),
                delay: Some(3600),
                duration_avg: Some(0.5),
                duration_stddev: Some(0.1),
                score: Some(2.5),
                active: true,
                isos: true,
                ipv4: true,
                ipv6: false,
                details: "French mirror".to_string(),
            },
        ];

        // Should not panic
        list_countries(&mirrors);
    }

    // Test generate_mirrorlist function
    #[test]
    fn test_generate_mirrorlist_simple() {
        let mirrors = vec![Mirror {
            url: "https://simple.example.com/archlinux/".to_string(),
            protocol: "https".to_string(),
            country: "Simple Country".to_string(),
            country_code: "SC".to_string(),
            last_sync: Some("2023-01-01T00:00:00Z".to_string()),
            completion_pct: Some(1.0),
            delay: Some(3600),
            duration_avg: Some(0.5),
            duration_stddev: Some(0.1),
            score: Some(2.5),
            active: true,
            isos: true,
            ipv4: true,
            ipv6: false,
            details: "Simple mirror".to_string(),
        }];

        let config = Config::default();

        // Should not panic
        generate_mirrorlist(&mirrors, &config);
    }

    #[test]
    fn test_generate_mirrorlist_info_mode() {
        let mirrors = vec![Mirror {
            url: "https://info.example.com/archlinux/".to_string(),
            protocol: "https".to_string(),
            country: "Info Country".to_string(),
            country_code: "IC".to_string(),
            last_sync: Some("2023-01-01T00:00:00Z".to_string()),
            completion_pct: Some(0.95),
            delay: Some(7200),
            duration_avg: Some(1.5),
            duration_stddev: Some(0.3),
            score: Some(1.8),
            active: true,
            isos: false,
            ipv4: true,
            ipv6: true,
            details: "Info mode test mirror".to_string(),
        }];

        let config = Config {
            info: true,
            ..Default::default()
        };

        // Should not panic
        generate_mirrorlist(&mirrors, &config);
    }

    #[test]
    fn test_generate_mirrorlist_info_mode_edge_cases() {
        let mirrors = vec![Mirror {
            url: "https://edge.example.com/archlinux/".to_string(),
            protocol: "https".to_string(),
            country: "Edge Country".to_string(),
            country_code: "EC".to_string(),
            last_sync: None,            // Test None last_sync
            completion_pct: Some(0.85), // Test lower completion
            delay: Some(43200),         // Test high delay
            duration_avg: None,         // Test None duration
            duration_stddev: None,      // Test None stddev
            score: None,                // Test None score
            active: false,              // Test inactive mirror
            isos: false,
            ipv4: false,            // Test no IPv4
            ipv6: false,            // Test no IPv6
            details: String::new(), // Test empty details
        }];

        let config = Config {
            info: true,
            ..Default::default()
        };

        // Should not panic with edge case values
        generate_mirrorlist(&mirrors, &config);
    }

    #[test]
    fn saving_replaces_the_target_of_a_link_and_keeps_its_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("list");
        let link = dir.path().join("link");
        fs::write(&file, "old and longer").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink("list", &link).unwrap();

        replace_file(&link, "new").unwrap();

        assert!(link.is_symlink());
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        // Nothing is left of the file that took its place
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_failed_save_leaves_nothing_behind() {
        let dir = TempDir::new().unwrap();
        assert!(replace_file(&dir.path().join("missing/list"), "new").is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        replace_file(Path::new("/dev/null"), "new").unwrap();
        assert!(!Path::new("/dev/null").is_file());
    }

    /// A server for the mirror status that gives this answer once.
    async fn status_server(answer: wiremock::ResponseTemplate) -> (wiremock::MockServer, Config) {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::path("/status/"))
            .respond_with(answer)
            .expect(1)
            .mount(&server)
            .await;
        let config = Config {
            url: format!("{}/status/", server.uri()),
            verbose: true,
            ..Default::default()
        };
        (server, config)
    }

    #[tokio::test]
    async fn an_answer_becomes_a_cache_with_its_etag() {
        let answer = wiremock::ResponseTemplate::new(200)
            .insert_header("etag", "\"new\"")
            .set_body_string(
                r#"{"cutoff": 86400, "last_check": "2026-12-22T12:00:00Z", "num_checks": 96,
                    "check_frequency": 900, "urls": [{"url": "https://a.example/",
                    "protocol": "https", "last_sync": null, "completion_pct": null, "delay": null,
                    "duration_avg": null, "duration_stddev": null, "score": null, "active": true,
                    "country": "", "country_code": "", "isos": true, "ipv4": true, "ipv6": true,
                    "details": ""}]}"#,
            );
        let (_server, config) = status_server(answer).await;
        let client = create_test_client(&config).unwrap();
        let cache = ask_server(&client, &config, None, 500).await.unwrap();
        assert!(cache.is_for(&config.url));
        assert_eq!(urls(&cache.mirrors), ["https://a.example/"]);
        assert_eq!(cache.etag.as_deref(), Some("\"new\""));
        assert_eq!(cache.timestamp, 500);
    }

    #[tokio::test]
    async fn unchanged_data_makes_the_cache_new_again() {
        let (server, config) = status_server(wiremock::ResponseTemplate::new(304)).await;
        let client = create_test_client(&config).unwrap();
        let old = PersistentCache::new(config.url.clone(), Vec::new(), 100, Some("\"old\"".into()));
        let cache = ask_server(&client, &config, Some(old), 500).await.unwrap();
        assert_eq!(cache.timestamp, 500);
        assert_eq!(cache.etag.as_deref(), Some("\"old\""));
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests[0].headers["if-none-match"], "\"old\"");
    }

    #[tokio::test]
    async fn a_damaged_etag_is_not_sent() {
        let (server, config) = status_server(wiremock::ResponseTemplate::new(500)).await;
        let client = create_test_client(&config).unwrap();
        let old = PersistentCache::new(config.url.clone(), Vec::new(), 100, Some("a\nb".into()));
        let error = ask_server(&client, &config, Some(old), 500).await;
        assert!(error.unwrap_err().to_string().contains("500"));
        let requests = server.received_requests().await.unwrap();
        assert!(!requests[0].headers.contains_key("if-none-match"));
    }

    #[tokio::test]
    async fn the_mirror_status_may_come_compressed_and_core_db_not() {
        let config = Config::default();
        for (client, compressed) in [
            (client_builder(&config).build().unwrap(), true),
            (create_test_client(&config).unwrap(), false),
        ] {
            let (server, config) = status_server(wiremock::ResponseTemplate::new(200)).await;
            client.get(&config.url).send().await.unwrap();
            let requests = server.received_requests().await.unwrap();
            assert_eq!(
                requests[0].headers.contains_key("accept-encoding"),
                compressed
            );
        }
    }

    #[tokio::test]
    async fn a_bad_answer_is_an_error() {
        for (answer, message) in [
            (wiremock::ResponseTemplate::new(500), "500"),
            (wiremock::ResponseTemplate::new(304), "304"),
            (
                wiremock::ResponseTemplate::new(200).set_body_string("no JSON"),
                "JSON",
            ),
            (
                wiremock::ResponseTemplate::new(200)
                    .set_body_string(r#"{"last_check": "", "urls": []}"#),
                "has no mirrors",
            ),
            (
                wiremock::ResponseTemplate::new(200)
                    .set_body_string(r#"{"last_check": "", "urls": [{"url": 1}]}"#),
                "JSON",
            ),
            (
                wiremock::ResponseTemplate::new(200)
                    .set_body_bytes(vec![b' '; MAX_STATUS_BYTES + 1]),
                "too large",
            ),
        ] {
            let (_server, config) = status_server(answer).await;
            let client = create_test_client(&config).unwrap();
            let error = ask_server(&client, &config, None, 500).await.unwrap_err();
            assert!(error.to_string().contains(message), "{error}");
        }
    }

    #[tokio::test]
    async fn the_mirror_status_comes_over_https_only() {
        let config = Config {
            url: "http://127.0.0.1:9/status/".to_string(),
            ..Default::default()
        };
        let client = create_secure_client(&config).unwrap();
        let error = ask_server(&client, &config, None, 500).await.unwrap_err();
        assert!(format!("{error:?}").contains("BadScheme"), "{error:?}");
    }

    /// The databases as a mirror has them, with this many bytes.
    fn database(size: usize) -> Vec<u8> {
        let mut database = vec![0; size];
        database[..2].copy_from_slice(b"\x1f\x8b");
        database
    }

    /// A mirror on a local server that delivers `core.db` after one delay and `extra.db` after
    /// another, or nothing without them.
    async fn local_mirror(delays: Option<(u64, u64)>) -> (wiremock::MockServer, Mirror) {
        use wiremock::matchers::{method, path};
        let server = wiremock::MockServer::start().await;
        if let Some((small, large)) = delays {
            for (file, size, delay) in [
                ("/core/os/x86_64/core.db", 130_000, small),
                ("/extra/os/x86_64/extra.db", 5_000_000, large),
            ] {
                wiremock::Mock::given(method("GET"))
                    .and(path(file))
                    .respond_with(
                        wiremock::ResponseTemplate::new(200)
                            .set_body_bytes(database(size))
                            .set_delay(Duration::from_millis(delay)),
                    )
                    .mount(&server)
                    .await;
            }
        }
        let mirror = Mirror {
            url: format!("{}/", server.uri()),
            protocol: "http".to_string(),
            country: String::new(),
            country_code: String::new(),
            last_sync: None,
            completion_pct: Some(1.0),
            delay: None,
            duration_avg: None,
            duration_stddev: None,
            score: None,
            active: true,
            isos: true,
            ipv4: true,
            ipv6: false,
            details: String::new(),
        };
        (server, mirror)
    }

    fn urls(mirrors: &[Mirror]) -> Vec<&str> {
        mirrors.iter().map(|mirror| mirror.url.as_str()).collect()
    }

    #[tokio::test]
    async fn rating_puts_the_fastest_first_and_failures_last() {
        let (_s1, broken) = local_mirror(None).await;
        let (_s2, slow) = local_mirror(Some((0, 400))).await;
        let (_s3, fast) = local_mirror(Some((100, 0))).await;
        let mirrors = vec![broken.clone(), slow.clone(), fast.clone()];
        for threads in [1, 3] {
            let config = Config {
                sort: Some("rate".to_string()),
                quiet: true,
                ..Default::default()
            };
            let rated = rate_mirrors(mirrors.clone(), threads, &config)
                .await
                .unwrap();
            assert_eq!(urls(&rated), [&fast.url, &slow.url, &broken.url]);
            // The order survives the sorting that follows
            assert_eq!(urls(&sort_mirrors(rated, &config))[0], fast.url);
        }
    }

    #[tokio::test]
    async fn fastest_keeps_that_many_and_none_that_failed() {
        let (_s1, broken) = local_mirror(None).await;
        let (_s2, slow) = local_mirror(Some((0, 400))).await;
        let (_s3, fast) = local_mirror(Some((100, 0))).await;
        let mirrors = vec![broken.clone(), slow.clone(), fast.clone()];
        for (fastest, expected) in [(1, vec![&fast.url]), (3, vec![&fast.url, &slow.url])] {
            let config = Config {
                fastest: Some(fastest),
                quiet: true,
                ..Default::default()
            };
            let rated = rate_mirrors(mirrors.clone(), 3, &config).await.unwrap();
            assert_eq!(urls(&rated), expected);
        }
        let config = Config {
            fastest: Some(1),
            quiet: true,
            ..Default::default()
        };
        assert!(
            rate_mirrors(vec![broken.clone()], 1, &config)
                .await
                .is_err()
        );
        let by_speed = Config {
            sort: Some("rate".to_string()),
            quiet: true,
            ..Default::default()
        };
        assert!(rate_mirrors(vec![broken], 1, &by_speed).await.is_err());
        assert!(rate_mirrors(vec![], 1, &config).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn only_the_best_get_the_large_sample() {
        let mut servers = Vec::new();
        let mut mirrors = Vec::new();
        for delay in [0, 0, 0, 0, 0, 400] {
            let (server, mirror) = local_mirror(Some((delay, 0))).await;
            servers.push(server);
            mirrors.push(mirror);
        }
        let config = Config {
            sort: Some("rate".to_string()),
            number: Some(2),
            quiet: true,
            ..Default::default()
        };
        assert_eq!(finalists(&config), 5);
        let far = mirrors[5].url.clone();
        let rated = rate_mirrors(mirrors, 6, &config).await.unwrap();
        assert_eq!(rated.len(), 6);
        assert_eq!(rated[5].url, far);
        for (server, requests) in servers.iter().zip([2, 2, 2, 2, 2, 1]) {
            assert_eq!(server.received_requests().await.unwrap().len(), requests);
        }
    }

    #[test]
    fn the_header_does_not_tell_the_address() {
        let secret = "https://me:password@example.org/?token=1";
        let joined = format!("--url={secret}");
        for url in [vec!["--url", secret], vec![joined.as_str()]] {
            let arguments = url.into_iter().chain(["-c", "United States"]);
            let command = command(arguments.map(Into::into));
            assert_eq!(command, "minamo --url ... -c 'United States'");
        }
    }

    #[test]
    fn only_fastest_and_rate_need_a_test() {
        let sorted_by = |sort: &str| Config {
            sort: Some(sort.to_string()),
            threads: Some(4),
            ..Default::default()
        };
        assert!(needs_rating(&sorted_by("rate")));
        assert!(!needs_rating(&sorted_by("score")));
        assert!(needs_rating(&Config {
            fastest: Some(1),
            ..Default::default()
        }));
    }

    // Test handle_cache_commands function (simplified due to CLI complexity)
    #[test]
    fn test_handle_cache_commands_integration() {
        // Use the real CLI builder to ensure argument compatibility

        let cli = build_cli();

        // Test with no cache flags
        let matches = cli.try_get_matches_from(["minamo"]).unwrap();
        let result = handle_cache_commands(&matches);
        assert!(result.is_ok());
        assert!(!result.unwrap()); // Should return false (no cache command processed)
    }

    // Test more edge cases for generate_mirrorlist
    #[test]
    fn test_generate_mirrorlist_edge_cases_sync_hours() {
        // Test mirrors with different sync times to hit all color coding branches
        let mirrors = vec![
            Mirror {
                url: "https://recent.example.com/archlinux/".to_string(),
                protocol: "https".to_string(),
                country: "Recent Country".to_string(),
                country_code: "RC".to_string(),
                last_sync: Some(jiff::Timestamp::now().to_string()), // Very recent
                completion_pct: Some(1.0),
                delay: Some(1800), // 0.5 hours - should be green
                duration_avg: Some(0.3),
                duration_stddev: Some(0.05),
                score: Some(3.0),
                active: true,
                isos: true,
                ipv4: true,
                ipv6: true,
                details: "Recent sync mirror".to_string(),
            },
            Mirror {
                url: "https://medium.example.com/archlinux/".to_string(),
                protocol: "https".to_string(),
                country: "Medium Country".to_string(),
                country_code: "MC".to_string(),
                last_sync: Some(
                    (jiff::Timestamp::now() - jiff::SignedDuration::from_hours(12)).to_string(),
                ), // 12 hours ago
                completion_pct: Some(0.98),
                delay: Some(36000), // 10 hours - should be yellow
                duration_avg: Some(0.8),
                duration_stddev: Some(0.2),
                score: Some(2.0),
                active: true,
                isos: false,
                ipv4: true,
                ipv6: false,
                details: "Medium sync mirror".to_string(),
            },
            Mirror {
                url: "https://old.example.com/archlinux/".to_string(),
                protocol: "https".to_string(),
                country: "Old Country".to_string(),
                country_code: "OC".to_string(),
                last_sync: Some(
                    (jiff::Timestamp::now() - jiff::SignedDuration::from_hours(36)).to_string(),
                ), // 36 hours ago
                completion_pct: Some(0.80),
                delay: Some(86400), // 24 hours - should be red
                duration_avg: None,
                duration_stddev: None,
                score: Some(1.0),
                active: false,
                isos: false,
                ipv4: false,
                ipv6: false,
                details: "Old sync mirror".to_string(),
            },
        ];

        let config = Config {
            info: true,
            ..Default::default()
        };

        // Should test all the color coding branches for sync time, delay, completion, etc.
        generate_mirrorlist(&mirrors, &config);
    }

    // Test additional generate_mirrorlist branches
    #[test]
    fn test_generate_mirrorlist_list_countries_branch() {
        let mirrors = vec![
            Mirror {
                url: "https://test1.example.com/archlinux/".to_string(),
                protocol: "https".to_string(),
                country: "Country A".to_string(),
                country_code: "CA".to_string(),
                last_sync: Some("2023-01-01T00:00:00Z".to_string()),
                completion_pct: Some(1.0),
                delay: Some(3600),
                duration_avg: Some(0.5),
                duration_stddev: Some(0.1),
                score: Some(2.5),
                active: true,
                isos: true,
                ipv4: true,
                ipv6: false,
                details: "Test mirror 1".to_string(),
            },
            Mirror {
                url: "https://test2.example.com/archlinux/".to_string(),
                protocol: "https".to_string(),
                country: "Country B".to_string(),
                country_code: "CB".to_string(),
                last_sync: Some("2023-01-01T00:00:00Z".to_string()),
                completion_pct: Some(1.0),
                delay: Some(3600),
                duration_avg: Some(0.5),
                duration_stddev: Some(0.1),
                score: Some(2.5),
                active: true,
                isos: true,
                ipv4: true,
                ipv6: false,
                details: "Test mirror 2".to_string(),
            },
        ];

        let config = Config {
            list_countries: true,
            ..Default::default()
        };

        // Should trigger the list_countries branch in generate_mirrorlist
        generate_mirrorlist(&mirrors, &config);
    }

    // Test save_mirrorlist_to_file error conditions
    #[test]
    fn test_save_mirrorlist_to_file_errors() {
        let mirrors = vec![Mirror {
            url: "https://error.example.com/archlinux/".to_string(),
            protocol: "https".to_string(),
            country: "Error Country".to_string(),
            country_code: "EC".to_string(),
            last_sync: Some("2023-01-01T00:00:00Z".to_string()),
            completion_pct: Some(1.0),
            delay: Some(3600),
            duration_avg: Some(0.5),
            duration_stddev: Some(0.1),
            score: Some(2.5),
            active: true,
            isos: true,
            ipv4: true,
            ipv6: false,
            details: "Error test mirror".to_string(),
        }];

        let config = Config::default();

        // Test with invalid path
        let result = save_mirrorlist_to_file(&mirrors, "/root/invalid/path/mirrorlist", &config);
        // Should handle invalid paths gracefully
        assert!(result.is_err());
    }

    // Test more edge cases for generate_mirrorlist output formatting
    #[test]
    fn test_generate_mirrorlist_no_mirrors() {
        let mirrors = vec![];
        let config = Config::default();

        // Should handle empty mirror list
        generate_mirrorlist(&mirrors, &config);
    }

    #[test]
    fn test_generate_mirrorlist_verbose_output() {
        let mirrors = vec![Mirror {
            url: "https://verbose.example.com/archlinux/".to_string(),
            protocol: "https".to_string(),
            country: "Verbose Country".to_string(),
            country_code: "VC".to_string(),
            last_sync: Some("2023-01-01T00:00:00Z".to_string()),
            completion_pct: Some(0.95),
            delay: Some(7200),
            duration_avg: Some(1.2),
            duration_stddev: Some(0.3),
            score: Some(1.8),
            active: true,
            isos: true,
            ipv4: true,
            ipv6: true,
            details: "Verbose output test".to_string(),
        }];

        let config = Config {
            verbose: true,
            ..Default::default()
        };

        // Should trigger verbose output paths
        generate_mirrorlist(&mirrors, &config);
    }
}
