# Architecture

minamo is one Rust crate with a library and a program. The library holds what works without the
network, such as filtering and sorting, so that the tests can reach it. The program puts it
together.

## The way through the program

1. `parse_args` in `src/cli.rs` reads the options and merges them with the configuration file. An
   option on the command line replaces the one in the file.
2. `main` in `src/main.rs` carries out `--cache-info` and `--clear-cache` and ends there.
   Otherwise, `Config::validate` in `src/lib.rs` checks the options.
3. `fetch_mirrors` takes the mirror status from the cache while it is fresh. If it is not, it asks
   the server, with the `ETag` of the cached copy, and writes the answer to the cache. A cache that
   cannot be written is no error. If the server does not answer, an older copy takes the place of
   the answer, with a warning.
4. With `--list-countries`, the program counts the mirrors that match and ends.
5. `filter_mirrors` drops the inactive mirrors and those that the options leave out.
6. `select_mirrors` keeps those that `--latest` and `--score` ask for.
7. With `--fastest` or `--sort rate`, `rate_mirrors` downloads `core.db` from each mirror, then up to
   4 MB of `extra.db` from the best, and puts the fastest first. Nothing else is tested.
8. `sort_mirrors` puts them in the order of `--sort` and cuts the list to `--number`.
9. The mirrorlist goes to the terminal or, with `--save`, to a file. An empty one is an error and
   leaves the file as it is.

## The files

| File | Holds |
|---|---|
| `src/main.rs` | the flow of the program, fetching, testing and output |
| `src/cli.rs` | the options, and merging them with the configuration file |
| `src/config.rs` | finding and reading the configuration file |
| `src/lib.rs` | the data of a mirror, checking the options, filtering and sorting |
| `src/cache.rs` | the cache on disk |
| `src/files.rs` | writing a file as a whole or not at all |
| `src/performance.rs` | measuring a mirror |
| `src/error.rs` | the errors |
| `src/i18n.rs` | the language of the texts, and reading the translations |
| `po/` | the translations, one file for each language, which `build.rs` puts into the program |
| `tests/` | the tests, one file for each module, and `check.py`, which runs all checks |
| `fuzz/` | the fuzz targets, a workspace of its own as they need the nightly Rust |
| `tools/` | the tools for the checks, the installation, the releases and the upkeep of the repository |
| `packaging/` | the packages for the AUR |
| `systemd/` | the service and the timer for a weekly update |

## Decisions

- **Useful without options.** The mirror status has hundreds of mirrors, some of them months old.
  `merge` therefore sets an age and an order where none is given.
- **No configuration for the whole system.** The options of the service are for the service: it names
  its file with `--config`. In your own calls, they would be a surprise.
- **Text from outside stays on one line.** The names and URLs of the mirrors come from a server, and
  pacman obeys every line of the mirrorlist. Control characters in them become spaces as they are
  read, and a mirror whose URL has a space is left out.
- **HTTPS only for the mirror status.** The client refuses other addresses, takes TLS 1.2 or newer
  and follows at most three redirects. The test of the mirrors also takes HTTP, as only the speed
  counts there, but follows no redirect from HTTPS to HTTP.
- **Two samples for the speed.** A small file mostly shows how near a mirror is, and a large one from
  every mirror would take too long. The large ones come one at a time, as they would share the
  connection.
- **rustls instead of OpenSSL.** The program needs no TLS library of the system.
- **The options are the format of the configuration file.** There is a single place that knows
  them, `build_cli`, and nothing to translate between the two.
- **The translations are part of the program.** It works without an installation, and needs neither
  gettext nor files next to it. The files in `po/` have the format of gettext, so that the usual
  editors open them.
- **The figures come from Arch Linux.** `delay`, `duration` and `score` are those of the mirror
  status. How fast a mirror is from your computer can differ, which is what `--fastest` tests.
