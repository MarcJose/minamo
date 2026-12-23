# Releasing minamo

This guide is for the maintainers. What a release contains, and how to check and rebuild it, is in
[docs/releases.md](docs/releases.md). The commands here release version 1.2.0, as an example.

## Before a release

`tools/update-pins.py --check` reports which container images of the workflows are behind; without
`--check`, it renews them. Dependabot does not see these.

`tools/dist.sh source out/` makes the source tarball, and `tools/dist.sh binary` the package from
it. Neither publishes anything. The CI does the same for every pull request.

## Preparing the release

Commit messages follow Conventional Commits, as [CONTRIBUTING.md](CONTRIBUTING.md) describes, so
that the changelog and the next version can come from them. Run on `main`

```sh
tools/release.py            # or tools/release.py 1.2.0 to choose the version
```

It takes the next version from the commits since the last release (`git-cliff`) and commits on the
new branch `release/1.2.0`:

- the version in `Cargo.toml` and `Cargo.lock`, and that and the month in the man page
- the version in the commands of `docs/releases.md` and in the example of the issue form, which a
  pre-release leaves at the latest release
- a section in `CHANGELOG.md`, made from the commits, or the date of a section that you wrote before

The section becomes the text of the release. Rewrite it for the people who use minamo, and amend
the commit. `tools/release.py --check` tells whether all the files agree, and `tests/check.py` runs
it.

`main` takes changes through pull requests only, the release too:

```sh
git push origin release/1.2.0
gh pr create --base main --title 'chore(release): 1.2.0'
```

With the first release, the README and `docs/releases.md` also have to stop saying that there is
none, and the README gets the way to install it.

## Tagging the release

Once the checks pass and the pull request is merged:

```sh
git switch main && git pull
tools/release.py --finish 1.2.0
git push origin v1.2.0
```

`--finish` tags the merge on `main` once it matches `origin/main`, with the changelog section as the
message. The tag waits for the merge, as the rules of the repository keep tags of releases from
moving: a tag pushed before a correction to the pull request would cost the version.

Pushing the tag starts `.github/workflows/release.yml`. It runs the CI and security checks, builds
the source tarball with its SBOMs, builds the package from it twice on separate runners and compares
them, and publishes everything with checksums, signatures and build provenance.

Before it publishes, the workflow waits for the approval of a maintainer, on its page under
**Review deployments**.

The workflow publishes only after every other job passed. If one fails, nothing is out yet: correct
it on `main` and release the next version. To keep the version, an administrator has to switch off
the rule `protect-release-tags` and delete the tag, before `--finish` sets it again on the corrected
`main`.

## The AUR

`packaging/aur/` holds the files of the packages on the AUR:

- `minamo-bin` installs the package of a release, so each release needs an update.
- `minamo-git` builds `main` from source and takes its version from the tags. The AUR asks not to push
  it for a new version alone, only when the PKGBUILD changes otherwise.

After a release, update `minamo-bin` and merge the change through a pull request:

```sh
tools/aur.py 1.2.0
```

This sets the version and the checksums, from the `SHA256SUMS` and `SHA512SUMS` of the release, once
`cosign` has checked their signatures, and writes every `.SRCINFO` with `makepkg`. Before the first release, the checksums are only zeros.
Pre-releases stay out, as pacman would order them after the release. The CI builds both packages with
`tests/aur.sh`, installs them and starts the program.

Then push the files to the AUR, whose branch is always `master`, with an SSH key that the account of a
maintainer there knows:

```sh
git clone ssh://aur@aur.archlinux.org/minamo-bin.git ../aur-minamo-bin
cp packaging/aur/minamo-bin/{PKGBUILD,.SRCINFO,LICENSE} ../aur-minamo-bin/
cd ../aur-minamo-bin
git add PKGBUILD .SRCINFO LICENSE
git commit --message 'Update to 1.2.0'
git push origin master
```

The files are under 0BSD, as Arch Linux asks for package sources; minamo itself stays under MIT.
