# Contributing to minamo

Thank you for helping. Bug reports, ideas and code are all welcome. Everyone taking part follows
the [Code of Conduct](CODE_OF_CONDUCT.md). Security problems go through
[SECURITY.md](SECURITY.md), not public issues.

## Issues

Bugs and ideas go into the [issues](https://github.com/MarcJose/minamo/issues/new/choose), each
with its form, and questions into the
[discussions](https://github.com/MarcJose/minamo/discussions). For a larger change, open an Idea
first, so that you can agree on the way before you spend time on it.

## Setting up

minamo needs Rust 1.100 or newer and a C compiler. `tests/check.py` needs some tools more:
[Vale](https://vale.sh) for the English of the texts, `reuse` for the license headers and
`groff` for the man page. `tools/security.py` uses those of the second line and TruffleHog, which
is in the AUR as `trufflehog-bin`. On Arch Linux:

```sh
sudo pacman -S --needed rust python vale reuse groff git-cliff base-devel namcap
sudo pacman -S --needed cargo-deny osv-scanner gitleaks actionlint shellcheck zizmor
```

Turn on the Git hooks once, so that the checks run before each commit and push:

```sh
git config core.hooksPath .githooks
```

To try a build without your own configuration and cache, give it an empty home directory:

```sh
cargo build
env HOME="$(mktemp -d)" -u XDG_CONFIG_HOME -u XDG_CACHE_HOME target/debug/minamo --quiet --number 3
```

## Making a change

- **Tests.** New behavior gets a test. Tests use no network: `wiremock` stands in for servers,
  and `tempfile` for directories.
- **Options.** A new or changed option goes into `src/cli.rs`, `docs/usage.md`, `man/minamo.1` and
  all three files in `shell_completions/`.
- **Code.** `cargo fmt` formats, and clippy runs with warnings as errors. Code, comments and commit
  messages are in English. Comments say why, not what. Vale checks the English of the documentation
  and the comments against the Google developer documentation style, with the exceptions in
  `.vale.ini`. Words of the project that it does not know go into
  `.vale/styles/config/vocabularies/Minamo/accept.txt`.
- **Layout.** [docs/architecture.md](docs/architecture.md) describes the files and how they work
  together. What needs no network belongs into the library, where the tests reach it.
- **License headers.** Every file names its copyright and license, in its first lines or in
  `REUSE.toml`.
- **Generated files.** `tools/third_party_licenses.py` writes `THIRD_PARTY_LICENSES` when the
  crates change.
- **Dependencies.** A new crate needs a good reason. `deny.toml` lists the licenses allowed;
  a further one also goes into `.github/dependency-review-config.yml`. TLS goes through rustls,
  not OpenSSL.

## The checks

```sh
tests/check.py             # formatting, lints, unit tests, translations, prose, man page, licenses
tests/check.py --texts     # only what needs no build
tools/coverage.sh --html   # how much of the code the tests run, with a report to browse
tools/security.py          # secrets, dependencies, workflows, shell scripts
tools/fuzz.sh              # a minute of random input for the cache, the options and the mirror status
tools/update-pins.py       # renews the container images pinned in the workflows
```

`tests/check.py` runs the unit tests in a single thread, as some of them change environment
variables. Run them as an ordinary user: root can read and write everything, and the tests of
unreadable files then fail.

`tools/security.py` runs the checks of the security workflow. It skips tools that are not installed
and names them at the end. The workflow also runs weekly, so that it finds new advisories without
a push. Dependabot proposes updates only a week after their release, which keeps out most malicious
versions. Security fixes come at once. It does not see the container images of the workflows, so
`tools/update-pins.py` renews those, also after a week.

`tools/coverage.sh` needs `cargo-llvm-cov` and `llvm`. The CI runs it too and fails when the tests
reach less than 90 % of the lines.

`tools/fuzz.sh` needs the nightly Rust and `cargo-fuzz`. A crash leaves its input in
`fuzz/artifacts/`. Add that input to `fuzz/seeds/` with the fix, so that every later run tries it.

With the Git hooks turned on, the quick checks run before a commit: secrets in the staged changes,
formatting, the third-party licenses and the license headers. Before a push, `tests/check.py` and
`tools/security.py` run in full. The CI runs all of them for every pull request and builds with the
oldest supported Rust as well.

## Translations

minamo has translations for the official languages of the European Union. Those other than German
were made by machine, as the top of each file in `po/` says. If you speak one of these languages,
please correct what reads wrong. Editors such as Lokalize and Poedit open the files. Keep places
such as `{path}`, which the program fills. Once you have read a whole file, replace the note at its
top with your name.

In the code, a text for people goes through `tr` or `tr_with` in `src/i18n.rs`, as a literal. The
mirrorlist, the log and the output of `--verbose` stay English. After you add or change a text:

```sh
tools/translations.py --update   # adds the new texts to each file and removes the old ones
tools/translations.py            # names what is still missing
```

`tests/check.py` fails while a language lacks a text. If you cannot translate it, a machine
translation is fine where the note at the top of the file says so.

For another language, copy a file to `po/` under the code of the language, such as `nb.po`, and
change its header and the number of languages in the test in `src/i18n.rs`.

## Commits and pull requests

Commit messages follow [Conventional Commits](https://www.conventionalcommits.org):

```
type(scope): what the change does, in the present tense

Why it is needed, and what a reviewer should know.
```

The types are `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci`, `chore`, `style`
and `revert`. The scope is optional, such as `cli` or `cache`. A `!` after the type or scope marks
a change that breaks the options or the configuration file. The subject has at most 100
characters. The title of a pull request follows the same form.

Branch off `main` and open the pull request against it. Start the name of the branch with
`feature/`, `fix/`, `hotfix/`, `perf/`, `refactor/`, `docs/`, `test/`, `build/`, `ci/` or `chore/`,
in lower case, such as `fix/short-name`. Sign off every commit with `git commit -s`, which
certifies the [Developer Certificate of Origin](https://developercertificate.org), and sign it
with your key: `main` takes signed commits only. A workflow checks the title, the branch and the
commits.

[RELEASING.md](RELEASING.md) describes how the maintainers make a release.

Describe a change that users notice in `CHANGELOG.md`, in the section of the next release.

## License

minamo is under the [MIT license](LICENSE). By contributing, you agree to publish your
contribution under it.
