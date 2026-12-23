// SPDX-FileCopyrightText: 2026 Marc Jose <marc@hahn-jose.de>
// SPDX-License-Identifier: MIT

//! The cache is a file that can be damaged. What was read must come back the same after it is
//! written again.

#![no_main]

use libfuzzer_sys::fuzz_target;
use minamo::PersistentCache;

fuzz_target!(|data: &[u8]| {
    let Ok(cache) = serde_json::from_slice::<PersistentCache>(data) else {
        return;
    };
    let _ = cache.is_valid(300);
    for mirror in &cache.mirrors {
        let _ = (mirror.last_sync_hours(), mirror.delay_hours());
    }
    let written = serde_json::to_string(&cache).expect("a cache can be written");
    let again: PersistentCache =
        serde_json::from_str(&written).expect("a written cache can be read");
    assert_eq!(again.mirrors.len(), cache.mirrors.len());
    assert!(again.is_for(&cache.url) == cache.is_for(&cache.url));
    for (again, mirror) in again.mirrors.iter().zip(&cache.mirrors) {
        assert_eq!(
            (&again.url, &again.country, &again.last_sync),
            (&mirror.url, &mirror.country, &mirror.last_sync)
        );
    }
});
