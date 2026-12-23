#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Marc Jose <marc@hahn-jose.de>
# SPDX-License-Identifier: MIT
"""Keeps the packages for the AUR in packaging/aur up to date.

    tools/aur.py VERSION [--sums DIRECTORY]   minamo-bin to a release, and every .SRCINFO
    tools/aur.py --srcinfo                    every .SRCINFO, after a change of a PKGBUILD
    tools/aur.py --check                      every .SRCINFO agrees with its PKGBUILD

minamo-bin installs the package of a release, minamo-git builds the newest state of main. After a
release, VERSION sets the version of minamo-bin and the checksums of what it installs, from the
SHA256SUMS and SHA512SUMS of the release. `gh` downloads them and `cosign` checks that the release
workflow signed them for this tag; files in a directory given with --sums are taken as they are. Only releases count, not pre-releases such as 1.2.0-rc.1, which pacman would
order wrongly. Nothing here publishes; RELEASING.md says how.
"""

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUR = ROOT / "packaging" / "aur"
REPOSITORY = "MarcJose/minamo"
# The checksums of the package that the PKGBUILD names, with their length; makepkg checks both.
ALGORITHMS = {"sha256": 64, "sha512": 128}
RELEASE = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$")


def srcinfo(directory):
    """What makepkg makes of the PKGBUILD in directory. makepkg refuses to run as root and
    wants to write next to the PKGBUILD, so it reads a copy in a directory of its own."""
    command = ["makepkg", "--printsrcinfo"]
    if os.geteuid() == 0:
        command = ["runuser", "-u", "nobody", "--", *command]
    with tempfile.TemporaryDirectory() as build:
        copy = Path(build) / "PKGBUILD"
        shutil.copyfile(directory / "PKGBUILD", copy)
        if os.geteuid() == 0:
            # Only for the user who runs makepkg, as others could change what it runs.
            shutil.chown(build, "nobody")
            shutil.chown(copy, "nobody")
        result = subprocess.run(command, cwd=build, text=True, capture_output=True)
    if result.returncode != 0:
        sys.exit(f"aur: makepkg --printsrcinfo failed for {directory.name}:\n{result.stderr}")
    return result.stdout


def signed_sums(version, file):
    """The checksums of a release, once their signature is known to be from its workflow."""
    bundle = f"{file}.sigstore.json"
    with tempfile.TemporaryDirectory() as download:
        subprocess.run(
            ["gh", "release", "download", f"v{version}", "--repo", REPOSITORY,
             "--pattern", file, "--pattern", bundle, "--dir", download],
            check=True,
        )
        subprocess.run(
            ["cosign", "verify-blob", file, "--bundle", bundle,
             "--certificate-identity", f"https://github.com/{REPOSITORY}/.github/workflows/release.yml@refs/tags/v{version}",
             "--certificate-oidc-issuer", "https://token.actions.githubusercontent.com"],
            cwd=download, check=True,
        )
        return (Path(download) / file).read_text()


def checksum(version, algorithm, sums):
    file = f"{algorithm.upper()}SUMS"
    name = f"minamo-{version}-x86_64-linux.tar.xz"
    if sums:
        text = (Path(sums) / file).read_text()
    else:
        text = signed_sums(version, file)
    for line in text.splitlines():
        parts = line.split()
        if len(parts) == 2 and parts[1].lstrip("*") == name:
            # makepkg runs the PKGBUILD as a script, so nothing but a checksum may get into it.
            if not re.fullmatch(rf"[0-9a-f]{{{ALGORITHMS[algorithm]}}}", parts[0]):
                sys.exit(f"aur: {file} has no valid checksum for {name}")
            return parts[0]
    sys.exit(f"aur: {name} is not in {file}")


def update(version, sums):
    if not RELEASE.match(version):
        sys.exit(f"aur: {version} is no release; minamo-bin follows releases only")
    recipe = AUR / "minamo-bin" / "PKGBUILD"
    text = recipe.read_text()
    text = re.sub(r"^pkgver=.*$", f"pkgver={version}", text, count=1, flags=re.MULTILINE)
    text = re.sub(r"^pkgrel=.*$", "pkgrel=1", text, count=1, flags=re.MULTILINE)
    for algorithm in ALGORITHMS:
        field = f"{algorithm}sums_x86_64"
        value = checksum(version, algorithm, sums)
        text, found = re.subn(rf"^{field}=\('[0-9a-f]*'\)$", f"{field}=('{value}')", text, count=1, flags=re.MULTILINE)
        if not found:
            sys.exit(f"aur: the PKGBUILD of minamo-bin has no {field}")
    recipe.write_text(text)
    write_srcinfo()
    print(f"minamo-bin is at {version}. RELEASING.md says how to publish it.")


def packages():
    return sorted(path for path in AUR.iterdir() if (path / "PKGBUILD").is_file())


def write_srcinfo():
    for package in packages():
        (package / ".SRCINFO").write_text(srcinfo(package))


def check():
    stale = [p.name for p in packages() if (p / ".SRCINFO").read_text() != srcinfo(p)]
    if stale:
        sys.exit(f"aur: .SRCINFO is out of date in {', '.join(stale)}; run tools/aur.py --srcinfo")
    print(f"{len(packages())} packages for the AUR, .SRCINFO up to date")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("version", nargs="?")
    parser.add_argument("--sums", help="the directory with SHA256SUMS and SHA512SUMS of the release")
    parser.add_argument("--srcinfo", action="store_true")
    parser.add_argument("--check", action="store_true")
    arguments = parser.parse_args()
    if arguments.check:
        check()
    elif arguments.srcinfo:
        write_srcinfo()
    elif arguments.version:
        update(arguments.version, arguments.sums)
    else:
        parser.error("a version, --srcinfo or --check")


if __name__ == "__main__":
    main()
