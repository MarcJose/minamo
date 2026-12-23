#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Marc Jose <marc@hahn-jose.de>
# SPDX-License-Identifier: MIT
"""Compares the texts in the code with the translations in po/.

    tools/translations.py [--update]

Fails if a language lacks a text or has one that the code no longer uses, or if a translation
does not keep the places that the program fills, such as {path}. --update adds the missing
texts to each file, without a translation, removes the unused ones, and sorts them as in the
code.
"""

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CALL = re.compile(r"(?<![\w.])tr(?:_with)?\(\s*")
STRING = re.compile(r'"((?:[^"\\]|\\.)*)"')
PLACE = re.compile(r"\{\w+\}")


def unescape(text):
    return re.sub(r"\\(.)", lambda match: {"n": "\n", "t": "\t"}.get(match[1], match[1]), text)


def quote(text):
    for character, escaped in (("\\", "\\\\"), ('"', '\\"'), ("\n", "\\n"), ("\t", "\\t")):
        text = text.replace(character, escaped)
    return f'"{text}"'


def used_texts():
    """The texts of all calls of tr and tr_with, in their order, and the calls without a literal."""
    texts, dynamic = {}, []
    for path in sorted((ROOT / "src").glob("*.rs")):
        # The functions themselves and their tests are no texts of the program.
        if path.name == "i18n.rs":
            continue
        code = path.read_text(encoding="utf-8")
        for call in CALL.finditer(code):
            literal = STRING.match(code, call.end())
            if literal:
                texts[unescape(literal[1])] = True
            else:
                dynamic.append(f"{path.relative_to(ROOT)}:{code.count(chr(10), 0, call.start()) + 1}")
    return list(texts), dynamic


def read(path):
    """The header of a .po file, and its translations by the English text; fuzzy ones are missing."""
    header, *blocks = path.read_text(encoding="utf-8").strip().split("\n\n")
    found = {}
    for block in blocks:
        parts = {"msgid": "", "msgstr": ""}
        current = None
        for line in block.splitlines():
            keyword = line.split(" ", 1)[0]
            current = keyword if keyword in parts else current
            literal = STRING.search(line)
            if current and literal and not line.startswith("#"):
                parts[current] += unescape(literal[1])
        fuzzy = re.search(r"^#,.*\bfuzzy\b", block, re.MULTILINE)
        found[parts["msgid"]] = "" if fuzzy else parts["msgstr"]
    return header, found


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--update", action="store_true", help="add the missing texts and remove the unused ones")
    options = parser.parse_args()

    texts, dynamic = used_texts()
    problems = [f"{place}: the text is not a literal, so nothing can check it" for place in dynamic]
    files = sorted((ROOT / "po").glob("*.po"))
    for path in files:
        header, found = read(path)
        if options.update:
            entries = [f"msgid {quote(text)}\nmsgstr {quote(found.get(text, ''))}" for text in texts]
            path.write_text("\n\n".join([header, *entries]) + "\n", encoding="utf-8")
            found = {text: found.get(text, "") for text in texts}
        problems += [f"{path.name}: not translated: {text!r}" for text in texts if not found.get(text)]
        problems += [f"{path.name}: no longer used: {text!r}" for text in found if text not in texts]
        problems += [
            f"{path.name}: other places than in the original: {translation!r}"
            for text, translation in found.items()
            if translation and sorted(PLACE.findall(text)) != sorted(PLACE.findall(translation))
        ]
    for problem in problems:
        print(problem)
    print(f"{len(texts)} texts in {len(files)} languages, {len(problems)} problems")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
