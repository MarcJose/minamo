# Changelog

All notable changes to minamo. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-23

The first release. minamo reads the mirror status of Arch Linux, filters and sorts the mirrors,
and writes a mirrorlist for pacman.

### Features

- Filters by country, protocol, age of the last sync, delay, completion, IPv4, IPv6, ISO images,
  and regular expressions on the URL. `--include` and `--exclude` can be repeated.
- Sorts by last sync, delay, response time, country or score. `--sort country` follows the order of
  `--country`, in which `*` stands for all other countries.
- Without options, takes the mirrors that synchronized in the last 24 hours, those with the best score
  first.
- Tests the mirrors from your computer and keeps the fastest. The best ones also have to deliver up to
  4 MB of `extra.db`, as the small `core.db` shows which mirrors are near, not which are fast.
- Writes a mirrorlist to the terminal or to a file, shows the details of each mirror, or counts the
  mirrors in each country.
- Replaces the mirrorlist in one step, and only if there are mirrors to write. A list that minamo did
  not write stays in a file with `.orig` after its name.
- Stops with an error instead of writing a wrong list, such as for a mistake in the configuration file,
  a country that no mirror has, or a speed test in which every mirror fails.
- Keeps the mirror status in a cache and asks the server only for what changed. If the server does not
  answer, minamo warns and works with an older copy.
- Reads a configuration file with the options of the command line. `--config` names another one, and
  `--no-config` reads none.
- Shows its help and messages in the 24 official languages of the European Union.
- Comes with a man page, completions for Bash, Zsh and fish, and a systemd service with few rights and
  a timer for a weekly update, which tries again if it fails.
