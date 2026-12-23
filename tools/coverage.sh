#!/bin/sh
# SPDX-FileCopyrightText: 2026 Marc Jose <marc@hahn-jose.de>
# SPDX-License-Identifier: MIT
# Measures how much of the code the tests run, those that start the program included.
#
#   tools/coverage.sh [--html] [--fail-under PERCENT]
#
# --html also writes a report to browse, --fail-under fails when fewer lines than that are
# covered. Needs cargo-llvm-cov, and the llvm-tools of rustup or the llvm package of Arch Linux.
set -eu

cd "$(dirname "$0")/.."
html=
fail_under=
while [ $# -gt 0 ]; do
    case $1 in
        --html) html=1 ;;
        --fail-under) fail_under=${2:?--fail-under needs a percentage}; shift ;;
        *) echo "Usage: tools/coverage.sh [--html] [--fail-under PERCENT]" >&2; exit 2 ;;
    esac
    shift
done

# The Rust of Arch Linux comes without LLVM tools of its own.
if ! command -v rustup > /dev/null && command -v llvm-cov > /dev/null; then
    export LLVM_COV="${LLVM_COV:-llvm-cov}" LLVM_PROFDATA="${LLVM_PROFDATA:-llvm-profdata}"
fi

# In one thread for the same reason as in tests/check.py.
RUST_TEST_THREADS=1 cargo llvm-cov --locked --no-report --quiet

if [ -n "$html" ]; then
    cargo llvm-cov report --html
fi
cargo llvm-cov report --summary-only ${fail_under:+--fail-under-lines "$fail_under"}
