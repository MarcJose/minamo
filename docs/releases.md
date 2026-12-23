# Releases

This page describes what a [release](https://github.com/MarcJose/minamo/releases) of minamo contains,
with version 0.1.0 as the example.
Versions follow [Semantic Versioning](https://semver.org). How a release is made is in
[RELEASING.md](../RELEASING.md).

| File | What it is |
|---|---|
| `minamo-X.Y.Z.tar.xz` | the source, with all Rust crates, so it builds without network |
| `minamo-X.Y.Z-x86_64-linux.tar.xz` | the installed files under `usr/`, built on Arch Linux |
| `minamo-X.Y.Z.cdx.json`, `minamo-X.Y.Z.spdx.json` | SBOMs in CycloneDX and SPDX: the crates in the program |
| `SHA256SUMS`, `SHA512SUMS` | checksums of these files |
| `*.sigstore.json` | the Sigstore signatures of the checksums |
| `minamo-X.Y.Z.intoto.jsonl` | the build provenance |

## Checking a download

Sigstore signs the checksums without a key. The signature names the workflow and the tag that made
them. With [cosign](https://docs.sigstore.dev/cosign/), check the signature, then the files:

```sh
cosign verify-blob SHA256SUMS --bundle SHA256SUMS.sigstore.json \
    --certificate-oidc-issuer https://token.actions.githubusercontent.com \
    --certificate-identity-regexp '^https://github.com/MarcJose/minamo/\.github/workflows/release\.yml@refs/tags/v'
sha256sum --check --ignore-missing SHA256SUMS
```

The GitHub CLI checks where and from which commit a file was built. With `--bundle`, it takes the
provenance from the release instead of asking GitHub for it:

```sh
gh attestation verify minamo-0.1.0.tar.xz --repo MarcJose/minamo --bundle minamo-0.1.0.intoto.jsonl
```

## The packages for Arch Linux

The AUR has two packages, which exclude each other.
[minamo-bin](https://aur.archlinux.org/packages/minamo-bin) installs the package of a release, as the
release workflow built it. [minamo-git](https://aur.archlinux.org/packages/minamo-git) builds the newest
state of `main` from source.

## Rebuilding the package

The package is reproducible. On Arch Linux, it can be rebuilt from its source tarball:

```sh
tools/dist.sh binary minamo-0.1.0.tar.xz out/
```

With the same versions of Rust and the other Arch packages as the release build, the result matches
the published one byte for byte, wherever it builds. The release workflow checks that with two
builds on separate runners before it publishes.
