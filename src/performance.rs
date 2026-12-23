// SPDX-FileCopyrightText: 2025 Marc Jose <marc@hahn-jose.de>
// SPDX-License-Identifier: MIT

//! Measures how fast a mirror delivers, for `--fastest` and `--sort rate`.
//!
//! [`SMALL`] shows quickly which mirrors answer at all and which are near. It is too small to
//! show how much a mirror delivers, so the best of them then have to deliver part of [`LARGE`].

use crate::Mirror;
use reqwest::Client;
use std::time::{Duration, Instant};
use tracing::debug;

/// A database of pacman to download for a test.
#[derive(Debug, Clone, Copy)]
pub struct Sample {
    /// Where the file is on a mirror
    path: &'static str,
    /// The least it can have; less is no database
    least: usize,
    /// How much of it to download
    most: usize,
    /// After this time, what has arrived is enough
    enough: Duration,
}

/// `core.db`, about 130 KB.
pub const SMALL: Sample = Sample {
    path: "core/os/x86_64/core.db",
    least: 10_000,
    most: 1024 * 1024,
    enough: Duration::MAX,
};

/// The first 4 MB of `extra.db`, or less from a slow mirror.
pub const LARGE: Sample = Sample {
    path: "extra/os/x86_64/extra.db",
    least: 100_000,
    most: 4 * 1024 * 1024,
    enough: Duration::from_millis(1500),
};

/// How the databases can start: gzip, Zstandard and xz.
const COMPRESSED: [&[u8]; 3] = [b"\x1f\x8b", b"\x28\xb5\x2f\xfd", b"\xfd7zXZ"];

/// Tests how fast a mirror delivers a sample, in bytes per second.
///
/// The time counts from the request, so a mirror that takes long to answer is slower as well. The
/// timeouts are those of `client`.
///
/// # Errors
///
/// If the mirror does not answer, or with something else than a database, such as the login page
/// of a network.
pub async fn measure(client: &Client, mirror: &Mirror, sample: Sample) -> Result<u64, String> {
    let url = format!("{}{}", mirror.url, sample.path);
    debug!("Testing {url}");

    let start = Instant::now();
    let answer = client.get(&url).send().await;
    let mut answer = answer
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| error.to_string())?;

    // Only the first bytes are kept, whatever the mirror sends
    let mut head = Vec::new();
    let mut size = 0;
    while size < sample.most && (start.elapsed() < sample.enough || size < sample.least) {
        let Some(chunk) = answer.chunk().await.map_err(|error| error.to_string())? else {
            break;
        };
        size += chunk.len();
        if head.len() < 8 {
            head.extend(chunk.iter().take(8));
        }
    }
    let time = start.elapsed();

    if size < sample.least || !COMPRESSED.iter().any(|start| head.starts_with(start)) {
        return Err(format!("{url} is no database of pacman ({size} bytes)"));
    }
    let speed = size as u128 * 1_000_000 / time.as_micros().max(1);
    Ok(u64::try_from(speed).unwrap_or(u64::MAX))
}
