// SPDX-FileCopyrightText: 2026 Marc Jose <marc@hahn-jose.de>
// SPDX-License-Identifier: MIT

//! The answer of the server becomes a file that pacman obeys. Whatever the answer is, the
//! mirrorlist may only have comments and one `Server` line for each mirror.

#![no_main]

use libfuzzer_sys::fuzz_target;
use minamo::{
    Config, MirrorStatus, cli::SORT_METHODS, filter_mirrors, mirrorlist, select_mirrors,
    sort_mirrors,
};

fuzz_target!(|data: &[u8]| {
    // The first byte chooses the options, the rest is the answer.
    let Some((&options, answer)) = data.split_first() else {
        return;
    };
    let Ok(status) = serde_json::from_slice::<MirrorStatus>(answer) else {
        return;
    };
    let options = usize::from(options);
    let config = Config {
        sort: SORT_METHODS.get(options & 7).map(ToString::to_string),
        completion_percent: if options & 8 == 0 { 0.0 } else { 100.0 },
        age: (options & 16 != 0).then_some(24.0),
        delay: (options & 32 != 0).then_some(1.0),
        latest: (options & 64 != 0).then_some(2),
        score: (options & 128 != 0).then_some(2),
        ..Config::default()
    };

    let mirrors = sort_mirrors(
        select_mirrors(filter_mirrors(status.urls, &config), &config),
        &config,
    );
    let list = mirrorlist(&mirrors, Some("minamo"));
    let mut servers = 0;
    for line in list
        .split(['\n', '\r'])
        .filter(|line| !line.starts_with('#') && !line.is_empty())
    {
        let url = line
            .strip_prefix("Server = ")
            .and_then(|line| line.strip_suffix("$repo/os/$arch"));
        assert!(
            url.is_some_and(|url| !url.contains(char::is_whitespace) && url.contains("://")),
            "a line for pacman: {line:?}"
        );
        servers += 1;
    }
    assert_eq!(servers, mirrors.len());
    assert!(
        !list.contains(|c: char| c.is_control() && c != '\n'),
        "a control character"
    );
});
