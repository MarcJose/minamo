#!/bin/sh
# SPDX-FileCopyrightText: 2026 Marc Jose <marc@hahn-jose.de>
# SPDX-License-Identifier: MIT
# Builds a package for the AUR as an AUR helper would, installs it and starts the program;
# the CI runs it as root in an Arch container:
#
#   tests/aur.sh git            minamo-git, from the commit checked out here
#   tests/aur.sh bin            minamo-bin, from the release that its PKGBUILD names
#   tests/aur.sh bin PACKAGE    minamo-bin, from this package of tools/dist.sh instead
#
# makepkg does not run as root, so a user of its own builds. Without PACKAGE, minamo-bin is
# skipped while GitHub does not know its release, which happens before the first one.
set -eu

die() { echo "aur: $*" >&2; exit 1; }
[ "$(id -u)" = 0 ] || die "needs root, to install the dependencies and the package"
case ${1:-} in git | bin) ;; *) die "usage: tests/aur.sh git|bin [PACKAGE]" ;; esac
kind=$1 name=minamo-$1 archive=${2:-}

root=$(cd "$(dirname "$0")/.." && pwd)
recipe=$root/packaging/aur/$name
if [ "$kind" = bin ] && [ -z "$archive" ]; then
    source=$(sed -n 's/^\tsource_x86_64 = //p' "$recipe/.SRCINFO")
    status=$(curl --silent --head --location --output /dev/null --write-out '%{http_code}' "$source")
    if [ "$status" = 404 ]; then
        echo "::notice::$name skipped: $source is not published (yet)"
        exit 0
    fi
fi
work=$(mktemp -d)
built=$(mktemp -d)
trap 'rm -rf "$work" "$built"' EXIT
id builder > /dev/null 2>&1 || useradd --create-home builder
cp "$recipe/PKGBUILD" "$work/"
if [ "$kind" = git ]; then
    # This commit instead of main on GitHub; makepkg clones it as the user who builds. In the
    # CI, the checkout belongs to another user than root, which git distrusts without the
    # safe.directory.
    commit=$(git -c safe.directory="$root" -C "$root" rev-parse HEAD)
    sed -i "s|^source=(\"git+\$url.git\")|source=(\"minamo::git+file://$root#commit=$commit\")|" "$work/PKGBUILD"
    grep -q "#commit=$commit" "$work/PKGBUILD" || die "the source of $name did not change"
    runuser -u builder -- git config --global --add safe.directory "$root"
elif [ -n "$archive" ]; then
    # makepkg takes a source that lies next to the PKGBUILD instead of downloading it.
    cp "$archive" "$work/"
    for algorithm in sha256 sha512; do
        sum=$("${algorithm}sum" "$archive" | cut -d' ' -f1)
        sed -i "s|^${algorithm}sums_x86_64=.*|${algorithm}sums_x86_64=('$sum')|" "$work/PKGBUILD"
    done
fi
# Only for the user who builds, as others could change what is built.
chown -R builder "$work"

# What makepkg --syncdeps would install, without the sudo that it needs for that.
# shellcheck disable=SC2046 # the list of packages is meant to split
pacman -S --noconfirm --needed $(sed -n 's/^\t\(make\)\?depends = //p' "$recipe/.SRCINFO")
(cd "$work" && runuser -u builder -- makepkg --noconfirm)
package=$(find "$work" -maxdepth 1 -name "$name-[0-9]*.pkg.tar.zst" | head -1)
[ -n "$package" ] || die "makepkg made no package"
# What is checked is what root installs, out of reach of the user who builds.
cp "$package" "$built/"
package=$built/${package##*/}

findings=$(namcap "$package")
echo "$findings"
if echo "$findings" | grep -q ' E: '; then
    die "namcap found errors in $name"
fi
pacman -U --noconfirm "$package"
minamo --version
# The images of Arch Linux leave out /usr/share/doc, so the licenses have to be here.
for license in LICENSE THIRD_PARTY_LICENSES; do
    [ -s "/usr/share/licenses/$name/$license" ] || die "$name has no license file $license"
done
# The options of the service, which pacman must not replace once they are changed.
[ -s /etc/minamo/config ] || die "$name has no /etc/minamo/config"
pacman -Qii "$name" | grep -q /etc/minamo/config || die "/etc/minamo/config is no backup file of $name"
pacman -R --noconfirm "$name"
