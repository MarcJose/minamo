// SPDX-FileCopyrightText: 2026 Marc Jose <marc@hahn-jose.de>
// SPDX-License-Identifier: MIT

//! The configuration file, from its text to the checked options. Options in quotes must be read
//! as the same options again.

#![no_main]

use std::sync::LazyLock;

use libfuzzer_sys::fuzz_target;
use minamo::{
    cli::{build_cli, merge},
    config::parse_config,
};

fuzz_target!(|text: &str| {
    static CLI: LazyLock<clap::Command> = LazyLock::new(build_cli);

    let Ok(options) = parse_config(text) else {
        return;
    };
    let quoted: Vec<_> = options
        .iter()
        .map(|option| format!("\"{}\"", option.replace('"', r#""'"'""#)))
        .collect();
    assert_eq!(parse_config(&quoted.join(" ")).as_ref(), Ok(&options));

    let program = std::iter::once("minamo".to_owned());
    if let Ok(matches) = CLI.clone().try_get_matches_from(program.chain(options)) {
        let _ = merge(&matches, Some(&matches)).validate();
    }
});
