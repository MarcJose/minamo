#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Marc Jose <marc@hahn-jose.de>
# SPDX-License-Identifier: MIT
"""Renews the container images pinned in the workflows, which Dependabot does not see.

    tools/update-pins.py [--check] [--no-wait]

Each pin moves to the newest release that came out at least a week ago, as Dependabot does it:
most malicious versions are found and pulled within days. One that is younger is named with
the day it can be taken from, and --no-wait takes it at once, as for a fix of a vulnerability.
A pin never moves back to an older release.

The Arch image moves to a newer weekly base image, TruffleHog to a newer release; each keeps a
tag to read and the digest that decides. --check only reports what is behind.
"""

import argparse
import datetime
import functools
import json
import re
import sys
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOWS = ROOT / ".github" / "workflows"
WAIT = datetime.timedelta(days=7)
HUB = "https://hub.docker.com/v2/repositories"


def fetch(url, headers=None, method="GET"):
    request = urllib.request.Request(
        url, method=method, headers={"User-Agent": "minamo-update-pins", **(headers or {})}
    )
    with urllib.request.urlopen(request, timeout=30) as response:
        return response.read(), response.headers


@functools.cache
def fetch_json(url):
    return json.loads(fetch(url)[0])


def moment(text):
    return datetime.datetime.fromisoformat(text)


def number(version):
    return tuple(int(part) for part in re.findall(r"\d+", version))


class Arch:
    name = "the Arch image"
    pin = re.compile(r"archlinux:(base-[0-9.]+)@sha256:[0-9a-f]{64}")

    @staticmethod
    def tags():
        results = fetch_json(f"{HUB}/library/archlinux/tags?page_size=100&name=base-")["results"]
        return {tag["name"]: tag for tag in results if re.fullmatch(r"base-\d{8}\.\d+\.\d+", tag["name"])}

    def versions(self):
        return list(self.tags())

    def published(self, version):
        return moment(self.tags()[version]["last_updated"])

    def write(self, version):
        return f"archlinux:{version}@{self.tags()[version]['digest']}"


class TruffleHog:
    name = "TruffleHog"
    pin = re.compile(r"ghcr\.io/trufflesecurity/trufflehog:([0-9.]+)@sha256:[0-9a-f]{64}")

    # The age has to be that of the image and not of the release: a tag can move to another
    # image later. Docker Hub has the same images and tells when each came.
    @staticmethod
    def tags():
        results = fetch_json(f"{HUB}/trufflesecurity/trufflehog/tags?page_size=100")["results"]
        return {tag["name"]: tag for tag in results if re.fullmatch(r"\d+\.\d+\.\d+", tag["name"])}

    def versions(self):
        return list(self.tags())

    def published(self, version):
        return moment(self.tags()[version]["last_updated"])

    def write(self, version):
        digest = self.tags()[version]["digest"]
        token = fetch_json("https://ghcr.io/token?scope=repository:trufflesecurity/trufflehog:pull")["token"]
        accept = "application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json"
        _, headers = fetch(
            f"https://ghcr.io/v2/trufflesecurity/trufflehog/manifests/{version}",
            {"Authorization": f"Bearer {token}", "Accept": accept},
            "HEAD",
        )
        if headers["Docker-Content-Digest"] != digest:
            sys.exit(f"update-pins: ghcr.io and Docker Hub have different images of TruffleHog {version}")
        return f"ghcr.io/trufflesecurity/trufflehog:{version}@{digest}"


def choose(pinned, source, now, wait):
    """The newest version that came out at least `wait` ago, or None if the pin is as new, and
    the newest one that still has to wait, with the moment it can be taken."""
    waiting = None
    newer = {version for version in source.versions() if number(version) > number(pinned)}
    for version in sorted(newer, key=number, reverse=True):
        ready = source.published(version) + wait
        if ready <= now:
            return version, waiting
        waiting = waiting or (version, ready)
    return None, waiting


class Renewal:
    """What changes in the files, and what is said about it."""

    def __init__(self, now, wait):
        self.now = now
        self.wait = wait
        self.behind = []
        self.waiting = []

    def wait_for(self, file, what, ready):
        self.waiting.append(f"{file}: {what} waits until {ready.astimezone(datetime.UTC):%Y-%m-%d %H:%M} UTC")

    def release(self, file, text, source):
        """`text` with each pin of `source` renewed."""
        for found in {match.group(0): match for match in source.pin.finditer(text)}.values():
            version, waiting = choose(found.group(1), source, self.now, self.wait)
            if waiting:
                self.wait_for(file, f"{source.name} {waiting[0]}", waiting[1])
            if version:
                self.behind.append(f"{file}: {source.name} {found.group(1)} -> {version}")
                text = text.replace(found.group(0), source.write(version))
        return text


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--check", action="store_true", help="only report pins that are behind")
    parser.add_argument("--no-wait", action="store_true", help="take releases younger than a week as well")
    arguments = parser.parse_args()

    renewal = Renewal(datetime.datetime.now(datetime.UTC), datetime.timedelta() if arguments.no_wait else WAIT)
    workflows = sorted(WORKFLOWS.glob("*.yml"))
    sources = [Arch(), TruffleHog()]
    before = {file: file.read_text() for file in workflows}
    after = dict(before)
    for source in sources:
        if not any(source.pin.search(before[file]) for file in workflows):
            sys.exit(f"update-pins: no pin of {source.name}")
        for file in workflows:
            after[file] = renewal.release(file.name, after[file], source)

    for line in [*renewal.behind, *renewal.waiting]:
        print(line)
    if not renewal.behind:
        print("All pins are current.")
    if not arguments.check:
        for file, text in after.items():
            if text != before[file]:
                file.write_text(text)
    sys.exit(1 if renewal.behind and arguments.check else 0)


if __name__ == "__main__":
    main()
