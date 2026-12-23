// SPDX-FileCopyrightText: 2025 Marc Jose <marc@hahn-jose.de>
// SPDX-License-Identifier: MIT

// Integration tests for main.rs functionality
// These tests invoke the actual binary to test end-to-end functionality

use minamo::{Config, Mirror, PersistentCache};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};
use tempfile::TempDir;

/// Runs the program with a home directory of its own, so that no test sees the user's files.
fn run_minamo_command(args: &[&str]) -> Result<Output, std::io::Error> {
    let home = TempDir::new()?;
    run_at(home.path(), args)
}

fn run_at(home: &Path, args: &[&str]) -> Result<Output, std::io::Error> {
    run_in("C", home, args)
}

/// Runs minamo in this locale, with a home directory of its own.
fn run_in(locale: &str, home: &Path, args: &[&str]) -> Result<Output, std::io::Error> {
    Command::new(env!("CARGO_BIN_EXE_minamo"))
        .args(args)
        .env("LC_ALL", locale)
        .env_remove("LANGUAGE")
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_CACHE_HOME")
        .env_remove("RUST_LOG")
        .output()
}

fn mirror(url: &str, country: &str, delay: i64) -> Mirror {
    Mirror {
        url: url.to_string(),
        protocol: url.split(':').next().unwrap().to_string(),
        last_sync: Some(jiff::Timestamp::now().to_string()),
        completion_pct: Some(1.0),
        delay: Some(delay),
        duration_avg: Some(0.5),
        duration_stddev: Some(0.1),
        score: Some(1.0),
        active: true,
        country: country.to_string(),
        country_code: country.chars().take(2).collect::<String>().to_uppercase(),
        isos: true,
        ipv4: true,
        ipv6: true,
        details: String::new(),
    }
}

/// A home directory with a fresh cache, so that the program needs no network.
fn home_with(mirrors: Vec<Mirror>) -> TempDir {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    home_with_cache(mirrors, &Config::default().url, now.as_secs())
}

fn home_with_cache(mirrors: Vec<Mirror>, url: &str, timestamp: u64) -> TempDir {
    let home = TempDir::new().unwrap();
    let cache = PersistentCache::new(url.to_string(), mirrors, timestamp, None);
    let directory = home.path().join(".cache/minamo");
    fs::create_dir_all(&directory).unwrap();
    let json = serde_json::to_string(&cache).unwrap();
    fs::write(directory.join("mirrors.json"), json).unwrap();
    home
}

fn home_with_three() -> TempDir {
    home_with(vec![
        mirror("https://slow.example/", "Germany", 900),
        mirror("https://quick.example/", "Germany", 60),
        mirror("https://other.example/", "France", 30),
    ])
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

/// The addresses of the servers in a mirrorlist, in their order.
fn servers(list: &str) -> Vec<&str> {
    list.lines()
        .filter_map(|line| {
            line.strip_prefix("Server = ")?
                .strip_suffix("$repo/os/$arch")
        })
        .collect()
}

#[test]
fn a_mirrorlist_goes_to_standard_output_alone() {
    let home = home_with_three();
    let args = ["--country", "Germany", "--sort", "delay", "--verbose"];
    let output = run_at(home.path(), &args).unwrap();
    assert!(output.status.success());
    let list = text(&output.stdout);
    assert_eq!(
        servers(list),
        ["https://quick.example/", "https://slow.example/"]
    );
    assert!(
        list.lines()
            .all(|line| line.is_empty() || line.starts_with(['#', 'S']))
    );
    assert!(text(&output.stderr).contains("Using persistent cache (3 mirrors"));
}

#[test]
fn the_command_line_replaces_the_configuration_file() {
    let home = home_with_three();
    let directory = home.path().join(".config/minamo");
    fs::create_dir_all(&directory).unwrap();
    let options = "# Mine\n--country \"Germany\"\n--sort delay\n--number 1\n--quiet\n";
    fs::write(directory.join("config"), options).unwrap();

    let output = run_at(home.path(), &[]).unwrap();
    assert_eq!(servers(text(&output.stdout)), ["https://quick.example/"]);
    assert_eq!(text(&output.stderr), "");
    let output = run_at(home.path(), &["--country", "France"]).unwrap();
    assert_eq!(servers(text(&output.stdout)), ["https://other.example/"]);
}

#[test]
fn a_configuration_file_can_be_named_or_left_out() {
    let home = home_with_three();
    let directory = home.path().join(".config/minamo");
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("config"), "--country France\n").unwrap();
    let other = home.path().join("other");
    fs::write(&other, "--country Germany\n--number 1\n").unwrap();
    let count = |args: &[&str]| {
        let output = run_at(home.path(), args).unwrap();
        servers(text(&output.stdout)).len()
    };
    assert_eq!(count(&["--number", "0"]), 1);
    assert_eq!(count(&["--no-config"]), 3);
    let other = other.to_str().unwrap();
    assert_eq!(count(&["--config", other, "--number", "0"]), 2);
    // A file that is asked for has to be there
    let output = run_at(home.path(), &["--config", "/missing"]).unwrap();
    assert_eq!(output.status.code(), Some(1));
    // And it cannot lead to a third
    fs::write(directory.join("config"), "--config /missing\n").unwrap();
    let output = run_at(home.path(), &[]).unwrap();
    assert!(text(&output.stderr).contains("only on the command line"));
}

#[test]
fn saving_writes_a_list_but_never_an_empty_one() {
    let home = home_with_three();
    let list = home.path().join("mirrorlist");
    let path = list.to_str().unwrap();

    let output = run_at(home.path(), &["-c", "France", "--save", path]).unwrap();
    assert!(output.status.success());
    assert_eq!(text(&output.stdout), "");
    assert!(text(&output.stderr).contains("Saved 1 of 1 matching mirrors to"));
    let saved = fs::read_to_string(&list).unwrap();
    assert_eq!(servers(&saved), ["https://other.example/"]);

    let output = run_at(home.path(), &["-i", "nowhere", "--save", path]).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("No mirror matches"));
    assert_eq!(fs::read_to_string(&list).unwrap(), saved);

    let output = run_at(home.path(), &["--save", "/missing/mirrorlist"]).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("does not exist"));
}

#[test]
fn countries_are_counted() {
    let output = run_at(home_with_three().path(), &["--list-countries"]).unwrap();
    let table = text(&output.stdout);
    let counts: Vec<Vec<&str>> = table
        .lines()
        .skip(2)
        .map(|line| line.split_whitespace().collect())
        .collect();
    assert_eq!(counts, [["France", "(FR)", "1"], ["Germany", "(GE)", "2"]]);
}

#[test]
fn mirrors_without_a_country_are_worldwide() {
    let everywhere = mirror("https://everywhere.example/", "", 1);
    let home = home_with(vec![everywhere, mirror("https://a.example/", "France", 1)]);
    let output = run_at(home.path(), &["--list-countries"]).unwrap();
    let counted = text(&output.stdout).lines().last().unwrap();
    assert_eq!(
        counted.split_whitespace().collect::<Vec<_>>(),
        ["Worldwide", "1"]
    );
    let output = run_at(home.path(), &["--country", "worldwide"]).unwrap();
    let list = text(&output.stdout);
    assert_eq!(servers(list), ["https://everywhere.example/"]);
    assert!(list.contains("\n# Worldwide\n"));
}

#[test]
fn a_reader_that_leaves_early_is_no_error() {
    let home = home_with_three();
    for option in ["--list-countries", "--info", "--cache-info", "--quiet"] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let output = Command::new(env!("CARGO_BIN_EXE_minamo"))
            .arg(option)
            .env("HOME", home.path())
            .env("LC_ALL", "C")
            .env("RUST_LOG", "off")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_CACHE_HOME")
            .stdout(writer)
            .output()
            .unwrap();
        assert!(output.status.success(), "{option}");
        assert_eq!(text(&output.stderr), "", "{option}");
    }
}

#[test]
fn the_cache_can_be_shown_and_deleted() {
    let home = home_with_three();
    let output = run_at(home.path(), &["--cache-info"]).unwrap();
    assert!(text(&output.stdout).contains("Mirrors: 3"));
    assert!(
        run_at(home.path(), &["--clear-cache"])
            .unwrap()
            .status
            .success()
    );
    assert!(!home.path().join(".cache/minamo/mirrors.json").exists());
    let output = run_at(home.path(), &["--cache-info"]).unwrap();
    assert!(output.status.success());
    assert!(text(&output.stdout).contains("No cache found"));

    fs::write(home.path().join(".cache/minamo/mirrors.json"), "damaged").unwrap();
    let output = run_at(home.path(), &["--cache-info"]).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("is damaged"));

    // A home directory that is a file has no room for a cache
    let file = home.path().join("file");
    fs::write(&file, "").unwrap();
    let output = run_at(&file, &["--clear-cache"]).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("Error: Cannot create the directory"));
}

#[test]
fn options_out_of_range_are_an_error() {
    let output = run_minamo_command(&["--number", "1001"]).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("Error: --number must be between 1 and 1000"));
}

#[test]
fn a_configuration_file_with_a_mistake_stops_the_program() {
    let home = home_with_three();
    let directory = home.path().join(".config/minamo");
    let list = home.path().join("list");
    fs::create_dir_all(&directory).unwrap();
    fs::write(&list, "Server = https://mine.example.com/\n").unwrap();
    for (options, reason) in [
        (
            "--number 1\n--country \"Fr\n",
            "Line 2: A quote does not end",
        ),
        ("--contry France", "unexpected argument '--contry' found"),
        ("country = France", "unexpected argument 'country' found"),
        (
            "--number many",
            "invalid value 'many' for '--number <COUNT>'",
        ),
        ("--version", "work only on the command line"),
        ("--clear-cache", "work only on the command line"),
    ] {
        fs::write(directory.join("config"), options).unwrap();
        let output = run_at(home.path(), &["--save", list.to_str().unwrap()]).unwrap();
        let error = text(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{options}: {error}");
        assert!(
            error.contains("minamo/config cannot be used: "),
            "{options}: {error}"
        );
        assert!(error.contains(reason), "{options}: {error}");
        assert!(!error.contains("Usage"), "{options}: {error}");
        assert_eq!(
            fs::read_to_string(&list).unwrap(),
            "Server = https://mine.example.com/\n"
        );
        // Help is there all the same
        for option in ["--help", "--version", "--cache-info"] {
            assert!(run_at(home.path(), &[option]).unwrap().status.success());
        }
    }
}

#[test]
fn an_old_cache_helps_while_the_server_does_not_answer() {
    // Nothing listens on port 9
    let url = "https://127.0.0.1:9/";
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let mirrors = vec![mirror("https://a.example/", "Germany", 1)];
    // Two hours old, and from a time when the clock was wrong
    for (timestamp, age) in [
        (now.as_secs() - 7200, "from 2.0 h ago"),
        (now.as_secs() + 7200, "from 0.0 h ago"),
    ] {
        let home = home_with_cache(mirrors.clone(), url, timestamp);
        let output = run_at(home.path(), &["--quiet", "--url", url]).unwrap();
        assert!(output.status.success());
        assert_eq!(servers(text(&output.stdout)), ["https://a.example/"]);
        let warning = text(&output.stderr);
        assert!(warning.starts_with("Warning: Network error"), "{warning}");
        assert!(warning.contains(age), "{warning}");
    }
    // The cache of another address is no help
    let home = home_with_three();
    let output = run_at(home.path(), &["--url", url]).unwrap();
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn what_an_address_can_hide_stays_out_of_the_messages() {
    // In parts, as scanners for secrets take a whole one for real
    let user = "user:secret";
    let url = &format!("https://{user}@127.0.0.1:9/secret/?token=secret#secret");
    let output = run_minamo_command(&["--verbose", "--url", url]).unwrap();
    assert_eq!(output.status.code(), Some(1));
    let messages = text(&output.stderr);
    assert!(messages.contains("Configuration: Config"), "{messages}");
    // The configuration, the request and the error
    assert!(
        messages.matches("https://127.0.0.1:9/...").count() >= 3,
        "{messages}"
    );
    assert!(!messages.contains("secret"), "{messages}");
    // The usual address has nothing to hide
    let usual = Config::default().url;
    assert_eq!(minamo::error::without_secrets(&usual), usual);
    assert_eq!(minamo::error::without_secrets("secret"), "...");
}

#[test]
fn an_unknown_country_is_an_error() {
    let home = home_with_three();
    for country in ["Germny", "France,Atlantis", "France, ,xx"] {
        let output = run_at(home.path(), &["--country", country]).unwrap();
        assert_eq!(output.status.code(), Some(1), "{country}");
        assert!(output.stdout.is_empty(), "{country}");
        assert!(text(&output.stderr).contains("There is no mirror in '"));
    }
    // A comma too many adds nothing
    let output = run_at(home.path(), &["--quiet", "--country", "France,"]).unwrap();
    assert_eq!(servers(text(&output.stdout)).len(), 1);
}

#[test]
fn an_empty_result_is_an_error() {
    let home = home_with_three();
    let output = run_at(home.path(), &["--quiet", "--include", "nowhere"]).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(text(&output.stdout), "");
    assert_eq!(
        text(&output.stderr),
        "Error: No mirror matches the options\n"
    );
}

#[test]
fn a_list_from_elsewhere_is_kept_once() {
    let home = home_with_three();
    let list = home.path().join("mirrorlist");
    let kept = home.path().join("mirrorlist.orig");
    let save = || run_at(home.path(), &["--save", list.to_str().unwrap()]).unwrap();
    let read = |path: &Path| fs::read_to_string(path).unwrap();

    // A new file has nothing to keep, and neither has a list of minamo
    assert!(save().status.success());
    assert!(save().status.success());
    assert!(!kept.exists());

    fs::write(&list, "# mine\n").unwrap();
    fs::set_permissions(&list, fs::Permissions::from_mode(0o4640)).unwrap();
    let output = save();
    assert!(text(&output.stderr).contains("The previous list is in "));
    assert_eq!(read(&kept), "# mine\n");
    assert_eq!(fs::metadata(&kept).unwrap().mode() & 0o7777, 0o640);
    assert!(read(&list).starts_with("# Arch Linux mirrorlist generated by minamo"));

    fs::write(&list, "# another\n").unwrap();
    let output = save();
    assert!(output.status.success());
    assert!(!text(&output.stderr).contains("The previous list"));
    assert_eq!(read(&kept), "# mine\n");
}

#[test]
fn people_read_their_language_and_programs_read_english() {
    let home = home_with_three();
    let run = |args: &[&str]| run_in("de_DE.UTF-8", home.path(), args).unwrap();

    let help = run(&["--help"]);
    let help = text(&help.stdout);
    for part in [
        "Aufruf: minamo",
        "Optionen:",
        "Beispiele:",
        "Diese Hilfe ausgeben",
    ] {
        assert!(help.contains(part), "{help}");
    }
    let details = run(&["--info", "--number", "1"]);
    assert!(text(&details.stdout).contains("Land: "));
    let error = run(&["--sort", "age", "--number", "1001"]);
    assert_eq!(
        text(&error.stderr),
        "Fehler: --number muss zwischen 1 und 1000 liegen\n"
    );

    let list = run(&["--verbose"]);
    assert!(text(&list.stdout).starts_with("# Arch Linux mirrorlist generated by minamo"));
    assert!(text(&list.stderr).contains("Using persistent cache"));
}

#[tokio::test(flavor = "multi_thread")]
async fn fastest_tests_the_mirrors_and_drops_those_that_fail() {
    let server = wiremock::MockServer::start().await;
    let mut database = vec![0; 200_000];
    database[..2].copy_from_slice(b"\x1f\x8b");
    for file in ["/core/os/x86_64/core.db", "/extra/os/x86_64/extra.db"] {
        wiremock::Mock::given(wiremock::matchers::path(file))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_bytes(database.clone()))
            .expect(2)
            .mount(&server)
            .await;
    }
    let good = format!("{}/", server.uri());
    let missing = format!("{}/missing/", server.uri());
    let home = home_with(vec![
        mirror(&missing, "France", 1),
        mirror(&good, "France", 2),
    ]);
    for more in ["--verbose", "--info"] {
        let output = run_at(home.path(), &["--fastest", "2", more]).unwrap();
        let list = text(&output.stdout);
        assert!(list.contains(&good) && !list.contains(&missing), "{list}");
    }
}

#[test]
fn test_main_help_command() {
    let output = run_minamo_command(&["--help"]).unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();

    // Verify help output contains expected sections
    assert!(stdout.contains("Usage:"));
    assert!(stdout.contains("Options:"));
    assert!(stdout.contains("--country"));
    assert!(stdout.contains("--protocol"));
    assert!(stdout.contains("--sort"));
    assert!(stdout.contains("--save"));
    assert!(stdout.contains("--verbose"));

    // Verify examples are included
    assert!(stdout.contains("Examples:") || stdout.contains("minamo --country"));
}

#[test]
fn the_examples_can_be_copied_from_a_narrow_terminal() {
    let po = Path::new(env!("CARGO_MANIFEST_DIR")).join("po");
    let mut languages: Vec<_> = fs::read_dir(po)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "po"))
        .map(|path| path.file_stem().unwrap().to_str().unwrap().to_owned())
        .collect();
    assert!(languages.len() > 20, "{languages:?}");
    languages.push("en".to_owned());
    for language in languages {
        let output = Command::new(env!("CARGO_BIN_EXE_minamo"))
            .arg("--help")
            .env("LC_ALL", format!("{language}.UTF-8"))
            .env_remove("LANGUAGE")
            .env("COLUMNS", "80")
            .output()
            .unwrap();
        let help = text(&output.stdout);
        assert_eq!(help.contains("\nExamples:"), language == "en", "{help}");
        let examples: Vec<_> = help
            .lines()
            .filter_map(|line| line.strip_prefix("    minamo "))
            .collect();
        assert_eq!(
            examples,
            [
                "--country Germany --protocol https --age 12 --fastest 10",
                "--protocol https --number 20 --save /etc/pacman.d/mirrorlist",
                "--list-countries",
            ],
            "{help}"
        );
    }
}

#[test]
fn test_main_version_command() {
    let output = run_minamo_command(&["--version"]).unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();

    // Should contain version information
    assert!(stdout.contains("minamo"));
    assert!(stdout.contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn test_main_invalid_argument() {
    let output = run_minamo_command(&["--nonexistent-flag"]).unwrap();

    // Should exit with error
    assert!(!output.status.success());

    let stderr = String::from_utf8(output.stderr).unwrap();
    // Should mention the invalid argument
    assert!(stderr.contains("nonexistent-flag") || stderr.contains("unexpected"));
}

#[test]
fn test_main_invalid_numeric_value() {
    let output = run_minamo_command(&["--threads", "not-a-number"]).unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();

    // Should mention parsing error
    assert!(stderr.contains("invalid") || stderr.contains("parse") || stderr.contains("number"));
}

#[test]
fn the_list_can_go_to_a_pipe_by_name() {
    let home = home_with_three();
    // The output of the tests is a pipe
    let output = run_at(home.path(), &["--save", "/dev/stdout"]).unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(servers(text(&output.stdout)).len(), 3);
}
