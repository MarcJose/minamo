# Using minamo

`man minamo` and `minamo --help` describe every option in full. This page shows how they work
together.

## Examples

```sh
# The five mirrors in Germany and France that are least behind, over HTTPS
minamo --country Germany --country France --protocol https --sort delay --number 5

# Mirrors that synchronized in the last 6 hours, the quickest to respond first
minamo --protocol https --age 6 --sort duration --number 10

# The five mirrors in Germany that are fastest from here
minamo --country Germany --protocol https --fastest 5

# Everything about the mirrors in one country
minamo --country CH --info

# Which countries have mirrors
minamo --list-countries
```

Without options, the list has the mirrors that synchronized in the last 24 hours, those with the best
score first. `--age 0` takes all of them. Without `--protocol`, the list has the mirrors with `https`, `http` and `ftp`, but not those with
`rsync`, which pacman cannot use.

## Options

| Filter | Keeps mirrors |
|---|---|
| `-c`, `--country` | in this country, by name or code; repeat it or separate with commas; `Worldwide` for those without a country, `*` for all |
| `-p`, `--protocol` | with this protocol: `https`, `http`, `ftp` or `rsync`; repeat it or separate with commas |
| `-a`, `--age` | that synchronized in the last N hours, 24 by default |
| `--delay` | with a delay of at most N hours, or an unknown one |
| `--completion-percent` | that are at least this complete, 100 by default |
| `--ipv4`, `--ipv6`, `--isos` | that offer it |
| `-i`, `--include` | whose URL matches the regular expression, or one of several |
| `-x`, `--exclude` | whose URL matches none of them |

| Order and number | |
|---|---|
| `--sort` | `score` by default, `age`, `delay`, `duration`, `duration-std`, `country` or `rate` |
| `-n`, `--number` | at most N mirrors |
| `-l`, `--latest` | the N that synchronized last |
| `--score` | the N with the best score in the mirror status |
| `-f`, `--fastest` | the N that deliver fastest to your computer |

`--latest` and `--score` choose first, then `--fastest` tests what is left, and `--sort` and
`--number` decide about the result. For all of these numbers, 0 means no limit.

`--sort country` follows the order of `--country`: with `--country France,*`, the mirrors in France
come first. Without `--country`, it follows the alphabet.

The score of the mirror status combines delay, response time and completion, and a lower one is
better. `--fastest` and `--sort rate` do not use it but test from your computer:

1. Every mirror that is left has to deliver `core.db`, about 130 KB. That shows which are near.
2. The best of them, twice as many as you want but at most 20, deliver up to 4 MB of `extra.db`, one
   after the other. That shows which are fast.

Narrow the mirrors down first, for example with `--country`. A mirror that fails the test is left
out by `--fastest` and comes last with `--sort rate`. If all of them fail, minamo stops with an
error.

| Output | |
|---|---|
| `--save` | write the mirrorlist to a file, unless no mirror is left; a list that minamo did not write is kept once, with `.orig` after its name |
| `--info` | details instead of a mirrorlist |
| `--list-countries` | the number of mirrors in each country that match the other filters |
| `-q`, `--quiet` | only the result |
| `--verbose` | more about what minamo does |

| Network and cache | Default |
|---|---|
| `--connection-timeout`, `--download-timeout` | 5 seconds each |
| `--cache-timeout` | 300 seconds; with 0, minamo always asks the server |
| `--cache-info`, `--clear-cache` | show or delete the cache |
| `--url` | the mirror status of Arch Linux; only HTTPS |
| `--threads` | 5 tests at the same time, for `--fastest` and `--sort rate` |

minamo keeps the mirror status for five minutes. If the server does not answer afterwards, it warns
and works with the older copy. `--age` still leaves out the mirrors that are too old.

An address for `--url` can have a password or a token. The messages and the log therefore show only
its server, the header of the mirrorlist leaves it out, and only you can read the cache. While minamo
runs, other users can see its command line, so such an address belongs in a configuration file that
only you can read.

## Language

The help, the messages and the details of the mirrors appear in the language of your system, as far
as minamo has it. To see one call in another language, set it for that call:

```sh
LANGUAGE=en minamo --help
```

What other programs or a bug report may need stays English: the mirrorlist, the log and the output
of `--verbose`. Messages about options that minamo cannot read, such as a mistyped name, are in
English as well, as they come from the library that reads the options.

## Configuration file

minamo reads `~/.config/minamo/config`, or `$XDG_CONFIG_HOME/minamo/config` if that variable has an
absolute path. `--config FILE` reads another file instead, and `--no-config` none. The file holds
options as on the command line, and a `#` after a space or at the start of a line begins a comment:

```sh
# Mirrors nearby, over HTTPS only
--country Germany
--country "United States"  # quotes keep the space
--protocol https
--age 12
--sort delay
--number 10
```

A mistake in the file stops minamo, so that it never writes a list without your filters.

An option on the command line replaces the one in the file, and 0 switches off a limit such as
`--number`. Switches such as `--ipv6` cannot be turned off again there. If an option is repeated, the
last one counts, except for those that take several values.

## Updating the mirrorlist weekly

minamo comes with a service and a timer that write `/etc/pacman.d/mirrorlist` once a week. The
service takes its options from `/etc/minamo/config`: ten mirrors over HTTPS, until you change it. The
package brings that file. If you installed minamo without a package, put it there first:

```sh
sudo install -Dm644 /usr/local/share/doc/minamo/minamo.conf /etc/minamo/config
```

Then choose your country and turn the timer on:

```sh
sudoedit /etc/minamo/config
sudo systemctl enable --now minamo.timer
```

`sudo systemctl start minamo.service` updates the list right away, and
`journalctl -u minamo.service` shows what it did. If it fails, the list stays as it is, and the
service tries again every ten minutes, up to nine times. systemd counts your own starts as well: if it
refuses one, `sudo systemctl reset-failed minamo.service` helps.

`/etc/minamo/config` is only for the service. To use it in a call of your own, add
`--config /etc/minamo/config`.

## Coming from reflector

Most options have the same names and meanings. Your configuration works as well:

```sh
minamo --config /etc/xdg/reflector/reflector.conf
```

It usually has `--save`, so the call replaces that file. To move the service over, copy the
configuration and turn off both units of reflector. Its timer runs weekly, its service at each
start of the computer if it is enabled, and both would overwrite the list of minamo:

```sh
sudo install -Dm644 /etc/xdg/reflector/reflector.conf /etc/minamo/config
sudo systemctl disable --now reflector.timer reflector.service
sudo systemctl enable --now minamo.timer
```

What differs:

| | reflector | minamo |
|---|---|---|
| Without options | all mirrors | those of the last 24 hours, the best score first |
| `rsync` mirrors | in the list | only with `--protocol rsync`, as pacman cannot use them |
| Your own defaults | `@FILE` as an argument | `~/.config/minamo/config`, or `--config FILE` |
| `--fastest`, `--sort rate` | all of `extra.db` from each mirror | a small file from each, and part of `extra.db` from the best |
| A list you wrote yourself | replaced | kept once in `mirrorlist.orig` |
| Mirror status not available | an error | the last copy, with a warning |
