#!/bin/sh
# SPDX-FileCopyrightText: 2026 Marc Jose <marc@hahn-jose.de>
# SPDX-License-Identifier: MIT
# Coverage-guided fuzzing of what reads foreign input, with cargo-fuzz on nightly:
#
#   tools/fuzz.sh [--seconds N] [TARGET...]
#
# Runs the targets of fuzz/ (all without TARGET) at the same time for N seconds, 60 by default,
# from the seeds in fuzz/seeds/TARGET; what they learn stays in fuzz/corpus/TARGET for the next
# run. A crash leaves its input in fuzz/artifacts/TARGET, which `cargo fuzz run TARGET FILE` in
# fuzz/ repeats. Needs `rustup toolchain install nightly`
# and cargo-fuzz, which Arch Linux has as a package.
set -eu

cd "$(dirname "$0")/../fuzz"
seconds=60
if [ "${1-}" = --seconds ]; then
    seconds=$2
    shift 2
fi
# shellcheck disable=SC2046 # one target a line, names without spaces
[ $# -gt 0 ] || set -- $(rustup run nightly cargo fuzz list)

rustup run nightly cargo fuzz build
logs=$(mktemp -d)
trap 'rm -rf "$logs"' EXIT
for target in "$@"; do
    mkdir -p "corpus/$target"
    {
        rustup run nightly cargo fuzz run "$target" "corpus/$target" "seeds/$target" -- \
            -max_total_time="$seconds" -timeout=10 -rss_limit_mb=2048 -print_final_stats=1 \
            > "$logs/$target" 2>&1 && touch "$logs/$target.passed"
    } &
done
wait
failed=
for target in "$@"; do
    echo "== $target"
    if [ -e "$logs/$target.passed" ]; then
        grep -E '^(#[0-9]+.*DONE|stat::number_of_executed_units|stat::peak_rss_mb)' "$logs/$target" || true
    else
        # The panic, the summary and where the input went, without the long trace of libFuzzer.
        grep -E -A3 '^thread .* panicked' "$logs/$target" || true
        grep -E '^(SUMMARY|==[0-9]+==ERROR|Test unit written|artifact_prefix)' "$logs/$target" ||
            tail -n 5 "$logs/$target"
        failed="$failed $target"
    fi
done
if [ -n "$failed" ]; then
    echo "Fuzzing failed in:$failed"
    exit 1
fi
