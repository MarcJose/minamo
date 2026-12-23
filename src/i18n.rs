// SPDX-FileCopyrightText: 2026 Marc Jose <marc@hahn-jose.de>
// SPDX-License-Identifier: MIT

//! The language of the texts: English in the code, and the translations of `po/` in the program.
//!
//! What a program or a bug report reads stays English: the mirrorlist, the log and the messages
//! of `--verbose`.

use std::collections::HashMap;
use std::fmt::{Display, Write};
use std::sync::OnceLock;

include!(concat!(env!("OUT_DIR"), "/catalogues.rs"));

/// The translations of one language, by the English text.
type Catalogue = HashMap<String, String>;

static CATALOGUE: OnceLock<Catalogue> = OnceLock::new();

/// Shows the texts in the language of the user from now on. Without this, they are English.
pub fn install() {
    let wanted = languages(|name| std::env::var(name).ok());
    if let Some(text) = choose(&wanted, CATALOGUES) {
        let _ = CATALOGUE.set(parse(text));
    }
}

/// The translation of a text, or the text itself without one.
#[must_use]
pub fn tr(text: &'static str) -> &'static str {
    CATALOGUE
        .get()
        .and_then(|catalogue| catalogue.get(text))
        .map_or(text, String::as_str)
}

/// The translation of a text with places such as `{path}`, which the values fill.
#[must_use]
pub fn tr_with(text: &'static str, values: &[(&str, &dyn Display)]) -> String {
    fill(tr(text), values)
}

/// Fills the places in one pass, so that a value with braces of its own stays as it is.
fn fill(text: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        result.push_str(before);
        let place = after.split_once('}').and_then(|(name, behind)| {
            let (_, value) = values.iter().find(|(found, _)| *found == name)?;
            Some((value, behind))
        });
        if let Some((value, behind)) = place {
            let _ = write!(result, "{value}");
            rest = behind;
        } else {
            result.push('{');
            rest = after;
        }
    }
    result.push_str(rest);
    result
}

/// The languages that the user wants, the first one first, as `gettext` takes them.
fn languages(variable: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let set = |name: &str| variable(name).filter(|value| !value.is_empty());
    let plain = |name: &str| name.split(['.', '@']).next().unwrap_or(name).to_owned();
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(set);
    let Some(locale) = locale.filter(|locale| !["C", "POSIX"].contains(&plain(locale).as_str()))
    else {
        return Vec::new();
    };
    let wanted = set("LANGUAGE").unwrap_or(locale);
    wanted
        .split(':')
        .filter(|name| !name.is_empty())
        .map(plain)
        .collect()
}

/// The catalogue for the first language that has one. English needs none and ends the search.
fn choose<'a>(languages: &[String], catalogues: &[(&str, &'a str)]) -> Option<&'a str> {
    let find = |name: &str| {
        let found = catalogues.iter().find(|(language, _)| *language == name);
        found.map(|(_, text)| *text)
    };
    languages
        .iter()
        .map(|name| (name, name.split('_').next().unwrap_or_default()))
        .take_while(|(_, base)| *base != "en")
        .find_map(|(name, base)| find(name).or_else(|| find(base)))
}

/// Reads a `.po` file. Fuzzy and untranslated entries do not count, as with `msgfmt`.
fn parse(text: &str) -> Catalogue {
    let mut catalogue = Catalogue::new();
    for block in text.split("\n\n") {
        let (mut original, mut translation) = (String::new(), String::new());
        let mut in_translation = false;
        let mut fuzzy = false;
        for line in block.lines() {
            fuzzy |= line.starts_with("#,") && line.contains("fuzzy");
            let quoted = if let Some(rest) = line.strip_prefix("msgid ") {
                rest
            } else if let Some(rest) = line.strip_prefix("msgstr ") {
                in_translation = true;
                rest
            } else if line.starts_with('"') {
                line
            } else {
                continue;
            };
            let part = unquote(quoted);
            if in_translation {
                translation.push_str(&part);
            } else {
                original.push_str(&part);
            }
        }
        if !fuzzy && !original.is_empty() && !translation.is_empty() {
            catalogue.insert(original, translation);
        }
    }
    catalogue
}

/// The text of a quoted string with the escapes of C.
fn unquote(text: &str) -> String {
    let text = text.trim();
    let inner = text
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(text);
    let mut result = String::with_capacity(inner.len());
    let mut characters = inner.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            result.push(character);
            continue;
        }
        match characters.next() {
            Some('n') => result.push('\n'),
            Some('t') => result.push('\t'),
            Some(other) => result.push(other),
            None => result.push('\\'),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn languages_of(values: &[(&str, &str)]) -> Vec<String> {
        languages(|name| {
            let found = values.iter().find(|(key, _)| *key == name);
            found.map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn languages_come_from_the_environment() {
        assert_eq!(languages_of(&[("LANG", "de_DE.UTF-8")]), ["de_DE"]);
        assert_eq!(
            languages_of(&[("LANG", "de_DE.UTF-8"), ("LC_ALL", "fr_FR@euro")]),
            ["fr_FR"]
        );
        assert_eq!(
            languages_of(&[("LANG", "en_US.UTF-8"), ("LANGUAGE", "pt_PT:es")]),
            ["pt_PT", "es"]
        );
        assert_eq!(
            languages_of(&[("LANG", "fr_FR"), ("LC_ALL", "")]),
            ["fr_FR"]
        );
        for locale in ["C", "C.UTF-8", "POSIX"] {
            assert_eq!(
                languages_of(&[("LANG", locale), ("LANGUAGE", "de")]),
                [""; 0]
            );
        }
        assert_eq!(languages_of(&[]), [""; 0]);
    }

    #[test]
    fn the_first_language_with_a_catalogue_wins() {
        let catalogues = [
            ("de", "German"),
            ("pt", "Portuguese"),
            ("pt_BR", "Brazilian"),
        ];
        let of = |names: &[&str]| {
            let names: Vec<_> = names.iter().map(ToString::to_string).collect();
            choose(&names, &catalogues)
        };
        assert_eq!(of(&["de_AT"]), Some("German"));
        assert_eq!(of(&["pt_BR"]), Some("Brazilian"));
        assert_eq!(of(&["pt_PT"]), Some("Portuguese"));
        assert_eq!(of(&["ja_JP", "de"]), Some("German"));
        assert_eq!(of(&["en_US", "de"]), None);
        assert_eq!(of(&["ja_JP"]), None);
    }

    #[test]
    fn a_catalogue_has_only_finished_translations() {
        let catalogue = parse(
            r#"msgid ""
msgstr ""
"Language: de\n"

# A note
msgid "Yes"
msgstr "Ja"

#, fuzzy
msgid "No"
msgstr "Nein"

msgid "Age"
msgstr ""

msgid ""
"one "
"\"two\""
msgstr ""
"eins\t"
"zwei\\\n"
"#,
        );
        assert_eq!(catalogue.len(), 2, "{catalogue:?}");
        assert_eq!(catalogue["Yes"], "Ja");
        assert_eq!(catalogue["one \"two\""], "eins\tzwei\\\n");
    }

    #[test]
    fn values_fill_their_places() {
        let values: [(&str, &dyn Display); 2] = [("path", &"/{error}"), ("error", &7)];
        assert_eq!(fill("{error} in {path}", &values), "7 in /{error}");
        assert_eq!(fill("{other} {path", &values), "{other} {path");
        assert_eq!(tr_with("Line {line}", &[("line", &3)]), "Line 3");
    }

    #[test]
    fn every_catalogue_can_be_read() {
        assert_eq!(CATALOGUES.len(), 23);
        let sizes: Vec<_> = CATALOGUES
            .iter()
            .map(|(_, text)| parse(text).len())
            .collect();
        assert!(
            sizes.iter().all(|size| *size > 50 && *size == sizes[0]),
            "{sizes:?}"
        );
    }
}
