#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Marc Jose <marc@hahn-jose.de>
# SPDX-License-Identifier: MIT
"""Everything that has to pass before a commit. Used by the CI as well.

    tests/check.py [--rust | --texts]

--rust runs only what builds minamo: formatting, lints and unit tests. --texts runs only the
rest: the third-party licenses, the translations, the version, the tests of the tools, the
packages for the AUR, the license headers, the English of the documentation and of the comments, and the man page. The CI runs the two in
jobs of their own, as the unit tests need an ordinary user and the texts the tools of Arch Linux.
"""

import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PYTHON = sys.executable


def step(title):
    print(f"== {title}", flush=True)


def run(*command, **options):
    """Runs a command with its output on the terminal; a failing one ends the script."""
    status = subprocess.run(command, **options).returncode
    if status:
        print(f"Failed: {' '.join(map(str, command))}", file=sys.stderr)
        sys.exit(status)


def need(*tools):
    """The tools of the checks, before any of them runs: a missing one would stop them halfway."""
    missing = [tool for tool in tools if not shutil.which(tool)]
    if missing:
        print(f"The checks need: {' '.join(missing)}; see Setting up in CONTRIBUTING.md.", file=sys.stderr)
        sys.exit(1)


def rust():
    step("Formatting")
    run("cargo", "fmt", "--check")
    step("Rust lints")
    run("cargo", "clippy", "--locked", "--all-targets", "--", "--deny", "warnings")
    step("Unit tests")
    # Some tests change environment variables, which all threads of a process share. Others read
    # the arguments of the process, so --test-threads=1 would make them fail.
    run("cargo", "test", "--locked", "--quiet", env=dict(os.environ, RUST_TEST_THREADS="1"))


def vale_needs_sync():
    """Whether Vale, from 3.27 on, still lacks the grammars that find the comments in code."""
    if (ROOT / ".vale" / "styles" / "config" / "grammars").is_dir():
        return False
    version = subprocess.run(["vale", "--version"], capture_output=True, text=True).stdout
    found = re.search(r"(\d+)\.(\d+)", version)
    return bool(found) and (int(found[1]), int(found[2])) >= (3, 27)


def prose():
    if vale_needs_sync():
        run("vale", "sync")
    listed = subprocess.run(["git", "ls-files", "-z", "*.md", "*.rs", "*.py"],
                            check=True, capture_output=True, text=True).stdout
    run("vale", "--no-wrap", *[path for path in listed.split("\0") if path])


def man_page():
    # groff reports a mistake but still succeeds, so any message of it fails here.
    result = subprocess.run(["groff", "-man", "-Tutf8", "-ww", "-z", "man/minamo.1"],
                            capture_output=True, text=True)
    if result.returncode or result.stderr:
        sys.exit(f"Failed: man/minamo.1\n{result.stderr}")


def aur_packages():
    # namcap succeeds whatever it finds.
    for recipe in sorted(ROOT.glob("packaging/aur/*/PKGBUILD")):
        findings = subprocess.run(["namcap", str(recipe)], check=True, capture_output=True, text=True).stdout
        if findings:
            sys.exit(f"Failed: {recipe.relative_to(ROOT)}\n{findings}")


def texts():
    step("Third-party licenses")
    run(PYTHON, "tools/third_party_licenses.py", "--check")
    step("Translations")
    run(PYTHON, "tools/translations.py")
    step("Version")
    run(PYTHON, "tools/release.py", "--check")
    step("Tools")
    run(PYTHON, "tests/update_pins_test.py")
    run(PYTHON, "tests/release_test.py")
    step("Packages for the AUR")
    run(PYTHON, "tools/aur.py", "--check")
    aur_packages()
    step("License headers")
    run("reuse", "lint", "--lines")
    step("Prose")
    prose()
    step("Man page")
    man_page()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    only = parser.add_mutually_exclusive_group()
    only.add_argument("--rust", action="store_true", help="only formatting, lints and unit tests")
    only.add_argument("--texts", action="store_true", help="only the checks that build nothing")
    arguments = parser.parse_args()
    os.chdir(ROOT)
    need("cargo", *(() if arguments.rust else ("git", "git-cliff", "vale", "reuse", "groff", "makepkg", "namcap")))
    if not arguments.rust:
        texts()
    if not arguments.texts:
        rust()
    print("All checks passed.")


if __name__ == "__main__":
    main()
