#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Marc Jose <marc@hahn-jose.de>
# SPDX-License-Identifier: MIT
"""Prepares a release, or checks that the version is the same everywhere.

    tools/release.py [VERSION] [--dry-run]   raise the version, write the changelog, commit
    tools/release.py --finish VERSION        tag the release once it is merged into main
    tools/release.py --check [--tag vX.Y.Z]  the version agrees everywhere (and with a tag)
    tools/release.py --notes VERSION         the changelog section of a release

Cargo.toml holds the version, and the program reads it from there. This tool also writes it into
Cargo.lock, the man page, the documents that name the files of the latest release, and the section
of the release into CHANGELOG.md. Without VERSION, git-cliff picks the next one from the
Conventional Commits since the last release; the first release keeps the version of Cargo.toml.
A changelog section that exists already, written by hand, is kept and dated.

main takes changes through pull requests only, so the release is committed on the branch
release/VERSION, made from main if the release starts there, and not pushed. Once the pull
request of that branch is merged, --finish tags the merge on main; pushing the tag starts the
release workflow. Tags of releases cannot move, so the tag waits for the merge.

A pre-release such as 1.2.0-rc.1 takes the notes of the section of 1.2.0 if there is one,
which stays unreleased. The documents stay at the latest release.
"""

import argparse
import datetime
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CARGO = ROOT / "Cargo.toml"
LOCK = ROOT / "Cargo.lock"
# The fuzz targets, a workspace of their own, use minamo as well.
FUZZ_LOCK = ROOT / "fuzz" / "Cargo.lock"
MAN = ROOT / "man" / "minamo.1"
CHANGELOG = ROOT / "CHANGELOG.md"
# What users copy from, with the files or the version of the latest release.
DOCUMENTS = {name: ROOT / name for name in ("docs/releases.md", ".github/ISSUE_TEMPLATE/bug.yml")}
# The files that hold the version, which the release commits.
FILES = (CARGO, LOCK, FUZZ_LOCK, MAN, CHANGELOG, *DOCUMENTS.values())

SEMVER = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[0-9A-Za-z.-]+)?$")
CARGO_VERSION = re.compile(r'^version = "([^"]+)"', re.MULTILINE)
LOCK_VERSION = re.compile(r'^name = "minamo"\nversion = "([^"]+)"', re.MULTILINE)
MAN_HEADER = re.compile(r'^\.TH MINAMO 1 "([^"]+)" "minamo ([^"]+)"', re.MULTILINE)
# As in the name of a file, such as minamo-1.2.0.tar.xz, or as the program tells it: minamo 1.2.0.
NAMED = re.compile(r"\b(minamo[- ])(\d+\.\d+\.\d+)\b")
SECTION = re.compile(r"^## \[([^\]]+)\](?: - (\S+))?$", re.MULTILINE)
MONTHS = ("January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
          "November", "December")


def run(*command):
    result = subprocess.run(command, cwd=ROOT, text=True, capture_output=True)
    if result.returncode != 0:
        sys.exit(f"release: {' '.join(command)} failed:\n{result.stderr}")
    return result.stdout.strip()


def first(pattern, text, what):
    match = pattern.search(text)
    if not match:
        sys.exit(f"release: {what} not found")
    return match


def key(version):
    """Orders versions; a pre-release comes before its release."""
    major, minor, patch = (int(part) for part in SEMVER.match(version).groups())
    return (major, minor, patch, "-" not in version, version)


def base(version):
    """The release of a pre-release, or the version itself."""
    return version.split("-", 1)[0]


def month(date):
    """The date of the man page, which has no day: December 2026 for 2026-12-22."""
    year, number, _ = date.split("-")
    return f"{MONTHS[int(number) - 1]} {year}"


def check(tag=None):
    """Returns the problems; with a tag, also those that keep it from being released."""
    version = first(CARGO_VERSION, CARGO.read_text(), "the version in Cargo.toml").group(1)
    locked = first(LOCK_VERSION, LOCK.read_text(), "minamo in Cargo.lock").group(1)
    fuzz_locked = first(LOCK_VERSION, FUZZ_LOCK.read_text(), "minamo in fuzz/Cargo.lock").group(1)
    man_date, man_version = first(MAN_HEADER, MAN.read_text(), "the header of the man page").groups()
    noted, date = first(SECTION, CHANGELOG.read_text(), "a section in the changelog").groups()

    problems = []
    if not SEMVER.match(version):
        problems.append(f"{version} in Cargo.toml is no Semantic Version")
    # A pre-release may stand under the unreleased section of its release.
    borrowed = version != base(version) and noted == base(version) and date == "unreleased"
    for name, found in (("Cargo.lock", locked), ("fuzz/Cargo.lock", fuzz_locked), ("man page", man_version), ("changelog", noted)):
        if found != version and not (name == "changelog" and borrowed):
            problems.append(f"the {name} has version {found}, Cargo.toml {version}")
    for name, document in DOCUMENTS.items():
        named = {match.group(2) for match in NAMED.finditer(document.read_text())}
        # A pre-release leaves them at the latest release, whichever that is.
        if len(named) != 1 or (version == base(version) and named != {version}):
            problems.append(f"{name} names version {', '.join(sorted(named)) or 'none'}, Cargo.toml {version}")
    dated = date not in (None, "unreleased")
    if dated and man_date != month(date):
        problems.append(f"the man page is of {man_date}, the changelog of {date}")
    if tag is not None:
        if tag != f"v{version}":
            problems.append(f"the tag {tag} does not name version {version}")
        if not dated and not borrowed:
            problems.append(f"the changelog section of {version} has no date")
    return problems


def notes(version):
    """The body of the changelog section of a version; for a pre-release without one, that
    of its release."""
    text = CHANGELOG.read_text()
    sections = list(SECTION.finditer(text))
    for wanted in dict.fromkeys((version, base(version))):
        for index, section in enumerate(sections):
            if section.group(1) == wanted:
                end = sections[index + 1].start() if index + 1 < len(sections) else len(text)
                return text[section.end():end].strip() + "\n"
    sys.exit(f"release: CHANGELOG.md has no section for {version}")


def published_versions():
    """The versions with a tag on GitHub. A tag that exists only in this clone is no release."""
    tags = re.findall(r"refs/tags/v(\S+)$", run("git", "ls-remote", "--tags", "--refs", "origin", "v*"), re.MULTILINE)
    return {tag for tag in tags if SEMVER.match(tag)}


def next_version(current, published):
    if current not in published:
        return current
    bumped = run("git", "cliff", "--bumped-version").removeprefix("v")
    if bumped == current:
        sys.exit("release: no commit since the last release would go into the changelog")
    return bumped


def changelog_section(version, date):
    text = CHANGELOG.read_text()
    sections = {section.group(1): section for section in SECTION.finditer(text)}
    if version != base(version) and base(version) in sections:
        return text
    if existing := sections.get(version):
        return text[: existing.start()] + f"## [{version}] - {date}" + text[existing.end():]
    generated = run("git", "cliff", "--unreleased", "--tag", f"v{version}", "--strip", "all")
    generated = SECTION.sub(f"## [{version}] - {date}", generated, count=1)
    if not SECTION.search(generated):
        generated = f"## [{version}] - {date}\n\nNo changes worth noting."
    position = min((section.start() for section in sections.values()), default=len(text))
    return text[:position] + generated.strip() + "\n\n" + text[position:]


def write(version, date):
    CARGO.write_text(CARGO_VERSION.sub(f'version = "{version}"', CARGO.read_text(), count=1))
    for lock in (LOCK, FUZZ_LOCK):
        lock.write_text(LOCK_VERSION.sub(f'name = "minamo"\nversion = "{version}"', lock.read_text(), count=1))
    MAN.write_text(MAN_HEADER.sub(f'.TH MINAMO 1 "{month(date)}" "minamo {version}"', MAN.read_text(), count=1))
    if version == base(version):
        for document in DOCUMENTS.values():
            document.write_text(NAMED.sub(rf"\g<1>{version}", document.read_text()))
    CHANGELOG.write_text(changelog_section(version, date))


def release(requested, dry_run):
    if not dry_run and run("git", "status", "--porcelain"):
        sys.exit("release: commit or stash the changes first")
    problems = check()
    if problems:
        sys.exit("release: the version disagrees before the release:\n  " + "\n  ".join(problems))
    current = first(CARGO_VERSION, CARGO.read_text(), "the version in Cargo.toml").group(1)
    published = published_versions()
    version = requested or next_version(current, published)
    if not SEMVER.match(version):
        sys.exit(f"release: {version} is no Semantic Version such as 1.2.3")
    # Before the release of the version in Cargo.toml, its pre-releases may come.
    unreleased = base(version) == current and current not in published
    if (key(version) < key(current) and not unreleased) or any(key(version) <= key(old) for old in published):
        sys.exit(f"release: {version} is not newer than {current} and the released versions")
    date = datetime.datetime.now(datetime.UTC).date().isoformat()
    if dry_run:
        print(f"Would release {version} on {date}.")
        return

    branch = run("git", "branch", "--show-current")
    if branch == "main":
        branch = f"release/{version}"
        run("git", "switch", "--quiet", "--create", branch)
    elif branch != f"release/{version}":
        print(f"note: releasing from {branch or 'a detached HEAD'}, not main")
    write(version, date)
    problems = check(f"v{version}")
    if problems:
        sys.exit("release: the files disagree after the update:\n  " + "\n  ".join(problems))
    run("git", "add", *(str(path.relative_to(ROOT)) for path in FILES))
    run("git", "commit", "--quiet", "--signoff", "-m", f"chore(release): {version}")
    print(f"Committed {version} on {branch or 'a detached HEAD'}. Look over the commit, then:")
    print(f"    git push origin {branch or 'HEAD'}")
    print(f"    gh pr create --base main --title 'chore(release): {version}'")
    print(f"and once the pull request is merged, on main: tools/release.py --finish {version}")


def finish(version):
    """Tags the merged release on main, as the commit there is the one that is published."""
    tag = f"v{version}"
    if run("git", "branch", "--show-current") != "main":
        sys.exit("release: switch to main first, where the release is merged")
    if run("git", "status", "--porcelain"):
        sys.exit("release: commit or stash the changes first")
    run("git", "fetch", "--quiet", "--tags", "origin", "main")
    if run("git", "rev-parse", "HEAD") != run("git", "rev-parse", "FETCH_HEAD"):
        sys.exit("release: main differs from origin/main; pull it first, so the tag names what is published")
    if run("git", "tag", "--list", tag):
        sys.exit(f"release: the tag {tag} exists already")
    problems = check(tag)
    if problems:
        sys.exit(f"release: main is not at {version}:\n  " + "\n  ".join(problems))
    # Verbatim, or Git would take the headings of the notes for comments and drop them.
    message = f"minamo {version}\n\n{notes(version)}"
    run("git", "tag", "--annotate", "--cleanup=verbatim", tag, "-m", message)
    print(f"Tagged {tag} on main. Publish it with:")
    print(f"    git push origin {tag}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("version", nargs="?", help="the version to release, such as 1.2.0")
    parser.add_argument("--dry-run", action="store_true", help="only say which version would be released")
    parser.add_argument("--check", action="store_true", help="check that the version agrees everywhere")
    parser.add_argument("--tag", help="with --check: the tag being released")
    parser.add_argument("--notes", metavar="VERSION", help="print the changelog section of VERSION")
    parser.add_argument("--finish", metavar="VERSION", help="tag VERSION once its pull request is merged")
    arguments = parser.parse_args()
    if arguments.check:
        problems = check(arguments.tag)
        for problem in problems:
            print(f"version: {problem}", file=sys.stderr)
        sys.exit(1 if problems else 0)
    if arguments.notes:
        sys.stdout.write(notes(arguments.notes))
    elif arguments.finish:
        finish(arguments.finish)
    else:
        release(arguments.version, arguments.dry_run)


if __name__ == "__main__":
    main()
