# Security

minamo often runs as root, takes data from the network and writes the list from which pacman
downloads packages. Reports of flaws are welcome, and each one gets serious attention.

## Reporting a vulnerability

Please report it privately, not in a public issue or pull request:

- through GitHub, under
  [Security → Report a vulnerability](https://github.com/MarcJose/minamo/security/advisories/new),
  the preferred way, or
- by mail to Marc Jose, [marc@hahn-jose.de](mailto:marc@hahn-jose.de).

Helpful are the version (`minamo --version`), how you installed minamo, the steps that show the
problem, and what an attacker gains by it. A rough report is better than none.

You can expect an answer within a week. Once the problem is clear, a new release fixes it, and a
GitHub security advisory describes it. Unless you prefer otherwise, the advisory and the changelog
name you. Please keep the details private until the release is out. If a fix takes longer than 90
days, you and the maintainer agree on a date together.

## Supported versions

Fixes go into the newest release only.

## What counts

Among others:

- A mirror status, or a cached copy of it, that makes minamo write anything but valid mirrors
  into the mirrorlist, or write to another file.
- minamo fetching the mirror status without HTTPS or accepting an invalid certificate.
- The systemd service doing more than writing the mirrorlist, the list it found there at first, and
  its cache.
- A release that someone can replace without its checksums or signatures showing it.

Not a vulnerability of minamo is a mirror that serves outdated or altered packages: pacman checks
the signature of each package, whichever mirror it comes from. A flaw in a Rust crate belongs to
its project; report it here as well if minamo should work around it.

## What minamo does

- It fetches the mirror status over HTTPS only, with TLS 1.2 or newer and through rustls. The test
  of mirrors with `--fastest` and `--sort rate` also takes HTTP, and uses nothing but the time, the
  size and the first bytes.
- It sends no data about you. The servers see your IP address and the name and version of minamo.
  The server of the mirror status gets back the `ETag` of its last answer.
- It writes the file you name with `--save`, a copy of a list it finds there that it did not write,
  and its cache in `$XDG_CACHE_HOME/minamo` or `~/.cache/minamo`, nothing else.
- The CI checks the dependencies for known vulnerabilities on every change and weekly.
