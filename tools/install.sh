#!/bin/sh
# SPDX-FileCopyrightText: 2026 Marc Jose <marc@hahn-jose.de>
# SPDX-License-Identifier: MIT
# Installs minamo with everything that belongs to it, after cargo build --release --locked.
#
#   tools/install.sh [PREFIX [PROGRAM]]
#
# PREFIX is /usr/local by default, PROGRAM target/release/minamo. With DESTDIR set, the files go
# below that directory, as for a package. Nothing is turned on: neither the timer nor a
# configuration file.
set -eu

prefix=${1:-/usr/local}
program=${2:-}
root=${DESTDIR:-}$prefix
[ -z "$program" ] || program=$(realpath "$program")
cd "$(dirname "$0")/.."
program=${program:-target/release/minamo}
[ -x "$program" ] || { echo "install: $program is missing; run cargo build --release --locked first" >&2; exit 1; }

install -Dm755 "$program" "$root/bin/minamo"
install -Dm644 man/minamo.1 "$root/share/man/man1/minamo.1"
install -Dm644 shell_completions/bash/minamo "$root/share/bash-completion/completions/minamo"
install -Dm644 shell_completions/zsh/_minamo "$root/share/zsh/site-functions/_minamo"
install -Dm644 shell_completions/fish/minamo.fish "$root/share/fish/vendor_completions.d/minamo.fish"
install -Dm644 -t "$root/lib/systemd/system" systemd/minamo.service systemd/minamo.timer
install -Dm644 -t "$root/share/doc/minamo" systemd/minamo.conf THIRD_PARTY_LICENSES
install -Dm644 LICENSE "$root/share/licenses/minamo/LICENSE"
