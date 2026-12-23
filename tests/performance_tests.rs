// SPDX-FileCopyrightText: 2025 Marc Jose <marc@hahn-jose.de>
// SPDX-License-Identifier: MIT

use minamo::Mirror;
use minamo::performance::{LARGE, SMALL, Sample, measure};
use reqwest::Client;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

const CORE: &str = "/core/os/x86_64/core.db";
const EXTRA: &str = "/extra/os/x86_64/extra.db";

fn mirror(url: &str) -> Mirror {
    let mirror = format!(
        r#"{{"url": "{url}/", "protocol": "http", "last_sync": null, "completion_pct": 1.0,
        "delay": 0, "duration_avg": null, "duration_stddev": null, "score": null, "active": true,
        "country": "", "country_code": "", "isos": true, "ipv4": true, "ipv6": true,
        "details": ""}}"#
    );
    serde_json::from_str(&mirror).unwrap()
}

fn database(start: &[u8], size: usize) -> Vec<u8> {
    let mut database = start.to_vec();
    database.resize(size, 0);
    database
}

async fn measure_answer(
    file: &str,
    sample: Sample,
    answer: ResponseTemplate,
) -> Result<u64, String> {
    let server = MockServer::start().await;
    Mock::given(path(file))
        .respond_with(answer)
        .mount(&server)
        .await;
    measure(&Client::new(), &mirror(&server.uri()), sample).await
}

#[tokio::test]
async fn the_time_counts_from_the_request() {
    let answer = ResponseTemplate::new(200)
        .set_body_bytes(database(b"\x1f\x8b", 100_000))
        .set_delay(Duration::from_millis(500));
    let speed = measure_answer(CORE, SMALL, answer).await.unwrap();
    // 100,000 bytes in at least half a second
    assert!((20_000..=200_000).contains(&speed), "{speed}");
}

#[tokio::test]
async fn every_compression_of_pacman_counts() {
    for start in [&b"\x1f\x8b"[..], b"\x28\xb5\x2f\xfd", b"\xfd7zXZ"] {
        let answer = ResponseTemplate::new(200).set_body_bytes(database(start, 100_000));
        assert!(measure_answer(CORE, SMALL, answer).await.is_ok());
    }
}

#[tokio::test]
async fn an_answer_that_is_no_database_is_a_failure() {
    let page = database(b"<!DOCTYPE html>", 100_000);
    for answer in [
        ResponseTemplate::new(200),
        ResponseTemplate::new(200).set_body_bytes(page),
        ResponseTemplate::new(200).set_body_bytes(b"\x1f\x8b"),
        ResponseTemplate::new(404).set_body_bytes(database(b"\x1f\x8b", 100_000)),
        ResponseTemplate::new(500),
    ] {
        assert!(measure_answer(CORE, SMALL, answer).await.is_err());
    }
    // Nothing listens on port 9
    let nobody = measure(&Client::new(), &mirror("http://127.0.0.1:9"), SMALL).await;
    assert!(nobody.is_err());
}

/// A mirror that sends pieces of 64 KB with a pause after each, and never ends. Gives its address.
async fn endless_mirror(pause: Duration) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut request = [0; 2048];
                let _ = stream.read(&mut request).await;
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await;
                let piece = database(b"\x1f\x8b", 65_536);
                while stream.write_all(&piece).await.is_ok() {
                    tokio::time::sleep(pause).await;
                }
            });
        }
    });
    format!("http://{address}")
}

#[tokio::test]
async fn an_endless_answer_ends_at_the_limit() {
    let url = endless_mirror(Duration::ZERO).await;
    for sample in [SMALL, LARGE] {
        let (client, mirror) = (Client::new(), mirror(&url));
        let result = measure(&client, &mirror, sample);
        let result = tokio::time::timeout(Duration::from_secs(10), result).await;
        assert!(result.expect("it ends").is_ok());
    }
}

#[tokio::test]
async fn a_slow_mirror_does_not_have_to_deliver_everything() {
    let url = endless_mirror(Duration::from_millis(100)).await;
    let start = Instant::now();
    let speed = measure(&Client::new(), &mirror(&url), LARGE).await.unwrap();
    assert!(start.elapsed() < Duration::from_secs(4));
    // At most 640 KB a second
    assert!(speed < 1_000_000, "{speed}");
}

#[tokio::test]
async fn much_from_afar_beats_little_from_nearby() {
    let far = ResponseTemplate::new(200)
        .set_body_bytes(database(b"\x1f\x8b", 5_000_000))
        .set_delay(Duration::from_millis(100));
    let far = measure_answer(EXTRA, LARGE, far).await.unwrap();
    let near = endless_mirror(Duration::from_millis(50)).await;
    let near = measure(&Client::new(), &mirror(&near), LARGE)
        .await
        .unwrap();
    assert!(far > near, "{far} {near}");
}
