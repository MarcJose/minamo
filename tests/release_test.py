#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Marc Jose <marc@hahn-jose.de>
# SPDX-License-Identifier: MIT
"""tools/release.py raises the version in every file that holds it, commits and tags it, and
its check finds a file left behind. It works in a clone of the repository, so nothing here
changes and nothing is published. tests/check.py runs this.

    tests/release_test.py
"""

import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VERSION = "99.0.0"


def git(*arguments, cwd):
    return subprocess.run(("git", *arguments), check=True, cwd=cwd, text=True, capture_output=True).stdout


def release(clone, *arguments, fails=False):
    """Runs the tool in the clone and gives what it printed."""
    result = subprocess.run((sys.executable, "tools/release.py", *arguments), cwd=clone, text=True, capture_output=True)
    output = result.stdout + result.stderr
    assert (result.returncode != 0) == fails, f"release.py {' '.join(arguments)}:\n{output}"
    return output


def clone_with_changes(folder):
    """An origin and a clone of it, both with the files as they are here, committed or not."""
    origin, clone = folder / "origin", folder / "clone"
    git("init", "--quiet", "--initial-branch=main", str(origin), cwd=folder)
    for name in git("ls-files", "-z", "--cached", "--others", "--exclude-standard", cwd=ROOT).split("\0"):
        if name and (ROOT / name).is_file():
            (origin / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT / name, origin / name)
    identify(origin)
    git("add", "--all", cwd=origin)
    git("commit", "--quiet", "-m", "feat: everything", cwd=origin)
    git("clone", "--quiet", str(origin), str(clone), cwd=folder)
    identify(clone)
    return origin, clone


def identify(repository):
    for name, value in (("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false"),
                        ("tag.gpgsign", "false"), ("core.hooksPath", "/dev/null")):
        git("config", name, value, cwd=repository)


def main():
    # Git names its repository to a hook; the commands for the clone would write there instead.
    for name in git("rev-parse", "--local-env-vars", cwd=ROOT).split():
        os.environ.pop(name, None)

    with tempfile.TemporaryDirectory() as folder:
        origin, clone = clone_with_changes(Path(folder))
        release(clone, "--check")
        # A tag that only this clone has is no release.
        git("tag", "v98.0.0", cwd=clone)
        assert "Would release" in release(clone, "--dry-run")
        assert "is no Semantic Version" in release(clone, "1.2", fails=True)
        assert "is not newer" in release(clone, "0.0.1", fails=True)

        release(clone, VERSION)
        assert git("branch", "--show-current", cwd=clone).strip() == f"release/{VERSION}"
        assert git("log", "-1", "--format=%s", cwd=clone).strip() == f"chore(release): {VERSION}"
        assert not git("status", "--porcelain", cwd=clone), "a changed file is not in the commit"
        changed = git("diff", "--name-only", "HEAD~", cwd=clone).split()
        assert sorted(changed) == [".github/ISSUE_TEMPLATE/bug.yml", "CHANGELOG.md", "Cargo.lock", "Cargo.toml",
                                   "docs/releases.md", "fuzz/Cargo.lock", "man/minamo.1"], changed
        release(clone, "--check", "--tag", f"v{VERSION}")
        assert "does not name version" in release(clone, "--check", "--tag", "v1.2.3", fails=True)

        # The tag waits for the merge.
        assert "switch to main" in release(clone, "--finish", VERSION, fails=True)
        git("switch", "--quiet", "main", cwd=clone)
        assert "main is not at" in release(clone, "--finish", VERSION, fails=True)
        git("merge", "--quiet", f"release/{VERSION}", cwd=clone)
        assert "differs from origin" in release(clone, "--finish", VERSION, fails=True)
        git("fetch", "--quiet", str(clone), f"release/{VERSION}", cwd=origin)
        git("merge", "--quiet", "FETCH_HEAD", cwd=origin)
        release(clone, "--finish", VERSION)
        message = git("tag", "--list", "--format=%(contents)", f"v{VERSION}", cwd=clone)
        assert message.startswith(f"minamo {VERSION}\n"), message
        assert release(clone, "--notes", VERSION).strip() in message
        assert not git("tag", cwd=origin), "the tool published the tag"

        # Each file that is left behind is a problem.
        for name in changed:
            path = clone / name
            text = path.read_text()
            path.write_text(text.replace(VERSION, "99.0.1", 1))
            assert "99.0.1" in release(clone, "--check", fails=True), name
            path.write_text(text)
    print("release_test: the version is the same everywhere, and the tag waits for the merge")


if __name__ == "__main__":
    main()
