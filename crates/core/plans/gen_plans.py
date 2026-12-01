#!/usr/bin/env python3
"""Generate the built-in reading plans from the KJV pack.

    python3 crates/core/plans/gen_plans.py            # desktop repo
    python3 tool/gen_plans.py                         # Android repo

Reads the book and chapter layout (and verse counts) of the built-in King
James Version from its OMAPACK1 pack, splits each plan's chapters into days
and writes `plans.json`. Every plan is checked against the pack: each day
has at least one chapter, every chapter exists, and each plan reads every
chapter of its books exactly once, in order for the canonical plans.

Days are cut at whole chapters, balanced by verse count so a day of short
chapters is not followed by a day of long ones.

Output shape (the apps read this; see the README of each repo):

    {"format": 1, "plans": [{"id": "bible-year", "title": "...",
      "summary": "...", "days": [[["GEN", 1, 3]], ...]}]}

Each day is a list of segments `[book, first_chapter, last_chapter]`, using
USFM book codes. The script is the same in the desktop and Android repos;
only the default paths differ.
"""

import argparse
import json
import struct
import sys
import zlib
from pathlib import Path

CANON = [
    "GEN", "EXO", "LEV", "NUM", "DEU", "JOS", "JDG", "RUT", "1SA", "2SA",
    "1KI", "2KI", "1CH", "2CH", "EZR", "NEH", "EST", "JOB", "PSA", "PRO",
    "ECC", "SNG", "ISA", "JER", "LAM", "EZK", "DAN", "HOS", "JOL", "AMO",
    "OBA", "JON", "MIC", "NAM", "HAB", "ZEP", "HAG", "ZEC", "MAL",
    "MAT", "MRK", "LUK", "JHN", "ACT", "ROM", "1CO", "2CO", "GAL", "EPH",
    "PHP", "COL", "1TH", "2TH", "1TI", "2TI", "TIT", "PHM", "HEB", "JAS",
    "1PE", "2PE", "1JN", "2JN", "3JN", "JUD", "REV",
]
OLD = CANON[:39]
NEW = CANON[39:]
GOSPELS = ["MAT", "MRK", "LUK", "JHN"]

# An approximate chronological order, composed for Oma Bible from the
# generally accepted setting of each book (no published plan is copied).
# Job sits after Genesis 11, Psalms with David, Proverbs and the Song with
# Solomon, the prophets beside Kings and Chronicles, the post-exilic books
# last; in the New Testament the Gospels are read one after another and the
# letters are placed inside Acts where they were written.
CHRONOLOGICAL = [
    ("GEN", 1, 11), ("JOB", 1, 42), ("GEN", 12, 50), ("EXO", 1, 40),
    ("LEV", 1, 27), ("NUM", 1, 36), ("DEU", 1, 34), ("PSA", 90, 90),
    ("JOS", 1, 24), ("JDG", 1, 21), ("RUT", 1, 4), ("1SA", 1, 31),
    ("1CH", 1, 10), ("2SA", 1, 24), ("PSA", 1, 41), ("1CH", 11, 29),
    ("PSA", 42, 72), ("1KI", 1, 11), ("2CH", 1, 9), ("PRO", 1, 31),
    ("SNG", 1, 8), ("ECC", 1, 12), ("PSA", 73, 89), ("1KI", 12, 22),
    ("2CH", 10, 20), ("OBA", 1, 1), ("JOL", 1, 3), ("2KI", 1, 14),
    ("2CH", 21, 25), ("JON", 1, 4), ("AMO", 1, 9), ("HOS", 1, 14),
    ("2KI", 15, 17), ("2CH", 26, 28), ("ISA", 1, 39), ("MIC", 1, 7),
    ("2KI", 18, 20), ("2CH", 29, 32), ("ISA", 40, 66), ("2KI", 21, 23),
    ("2CH", 33, 35), ("NAM", 1, 3), ("ZEP", 1, 3), ("HAB", 1, 3),
    ("JER", 1, 39), ("2KI", 24, 25), ("2CH", 36, 36), ("JER", 40, 52),
    ("LAM", 1, 5), ("EZK", 1, 48), ("DAN", 1, 12), ("PSA", 91, 150),
    ("EZR", 1, 6), ("HAG", 1, 2), ("ZEC", 1, 14), ("EST", 1, 10),
    ("EZR", 7, 10), ("NEH", 1, 13), ("MAL", 1, 4),
    ("MAT", 1, 28), ("MRK", 1, 16), ("LUK", 1, 24), ("JHN", 1, 21),
    ("ACT", 1, 14), ("JAS", 1, 5), ("ACT", 15, 15), ("GAL", 1, 6),
    ("ACT", 16, 18), ("1TH", 1, 5), ("2TH", 1, 3), ("ACT", 19, 19),
    ("1CO", 1, 16), ("2CO", 1, 13), ("ACT", 20, 20), ("ROM", 1, 16),
    ("ACT", 21, 28), ("EPH", 1, 6), ("PHP", 1, 4), ("COL", 1, 4),
    ("PHM", 1, 1), ("1TI", 1, 6), ("TIT", 1, 3), ("1PE", 1, 5),
    ("HEB", 1, 13), ("2TI", 1, 4), ("2PE", 1, 3), ("JUD", 1, 1),
    ("1JN", 1, 5), ("2JN", 1, 1), ("3JN", 1, 1), ("REV", 1, 22),
]


def read_pack(path):
    """The translation JSON inside a one-entry OMAPACK1 pack."""
    data = Path(path).read_bytes()
    if data[:8] != b"OMAPACK1":
        sys.exit(f"{path}: not an OMAPACK1 pack")
    count = struct.unpack_from("<I", data, 8)[0]
    at, entries = 12, {}
    for _ in range(count):
        (key_len,) = struct.unpack_from("<H", data, at)
        at += 2
        key = data[at:at + key_len].decode()
        at += key_len
        offset, length = struct.unpack_from("<II", data, at)
        at += 8
        entries[key] = (offset, length)
    offset, length = entries["translation/eng_kjv.json"]
    return json.loads(zlib.decompress(data[at + offset:at + offset + length]))


def layout(translation):
    """`{book: [verse count of chapter 1, 2, ...]}`, checked against the canon."""
    books = {}
    for book in translation["books"]:
        numbers = [chapter["number"] for chapter in book["chapters"]]
        if numbers != list(range(1, len(numbers) + 1)):
            sys.exit(f"{book['id']}: chapters are not numbered 1..n")
        books[book["id"]] = [len(chapter["verses"]) for chapter in book["chapters"]]
    if list(books) != CANON:
        sys.exit("the pack's books are not the 66-book canon in order")
    return books


def chapters_of(books, ids):
    return [(book, number) for book in ids for number in range(1, len(books[book]) + 1)]


def chapters_in(books, ranges):
    out = []
    for book, first, last in ranges:
        if not 1 <= first <= last <= len(books[book]):
            sys.exit(f"{book} {first}-{last}: outside the book's {len(books[book])} chapters")
        out.extend((book, number) for number in range(first, last + 1))
    return out


def split(books, chapters, days):
    """Cut `chapters` into `days` runs of at least one chapter, balanced by verses."""
    if len(chapters) < days:
        sys.exit(f"{len(chapters)} chapters cannot fill {days} days")
    weights = [books[book][number - 1] for book, number in chapters]
    prefix = [0]
    for weight in weights:
        prefix.append(prefix[-1] + weight)
    total = prefix[-1]
    cuts = [0]
    for day in range(1, days):
        target = total * day / days
        index = next(i for i, value in enumerate(prefix) if value >= target)
        if index > 0 and target - prefix[index - 1] < prefix[index] - target:
            index -= 1
        index = max(index, cuts[-1] + 1)
        index = min(index, len(chapters) - (days - day))
        cuts.append(index)
    cuts.append(len(chapters))
    return [segments(chapters[cuts[d]:cuts[d + 1]]) for d in range(days)]


def segments(chapters):
    """Consecutive chapters of one book become one `[book, first, last]`."""
    out = []
    for book, number in chapters:
        if out and out[-1][0] == book and out[-1][2] + 1 == number:
            out[-1][2] = number
        else:
            out.append([book, number, number])
    return out


def flatten(days):
    return [(book, n) for day in days for book, first, last in day for n in range(first, last + 1)]


def check(plan, books, expected, ordered):
    days = plan["days"]
    if any(not day for day in days):
        sys.exit(f"{plan['id']}: a day without reading")
    read = flatten(days)
    for book, number in read:
        if not 1 <= number <= len(books[book]):
            sys.exit(f"{plan['id']}: {book} {number} does not exist")
    if ordered and read != expected:
        sys.exit(f"{plan['id']}: chapters are not read once in order")
    if sorted(read) != sorted(expected) or len(set(read)) != len(read):
        sys.exit(f"{plan['id']}: chapters are missing or read twice")


def build(books):
    plans = []

    def add(id, title, summary, days, expected, ordered=True):
        plan = {"id": id, "title": title, "summary": summary, "days": days}
        check(plan, books, expected, ordered)
        plans.append(plan)

    every = chapters_of(books, CANON)
    add("bible-year", "Bible in a year",
        "Genesis to Revelation in order, about three chapters a day.",
        split(books, every, 365), every)

    new = chapters_of(books, NEW)
    add("nt-90", "New Testament in 90 days",
        "Matthew to Revelation, about three chapters a day.",
        split(books, new, 90), new)

    psalms = split(books, chapters_of(books, ["PSA"]), 31)
    proverbs = [[["PRO", day, day]] for day in range(1, 32)]
    add("psalms-proverbs", "Psalms & Proverbs in a month",
        "About five psalms and one chapter of Proverbs a day for 31 days.",
        [p + q for p, q in zip(psalms, proverbs)],
        chapters_of(books, ["PSA", "PRO"]), ordered=False)

    chronological = chapters_in(books, CHRONOLOGICAL)
    add("chronological", "Chronological in a year",
        "The whole Bible in roughly the order events happened: Job after "
        "Genesis 11, Psalms with David, prophets beside Kings, letters within Acts.",
        split(books, chronological, 365), every, ordered=False)
    if flatten(plans[-1]["days"]) != chronological:
        sys.exit("chronological: days do not follow the order")

    gospels = chapters_of(books, GOSPELS)
    add("gospels-30", "Gospels in 30 days",
        "Matthew, Mark, Luke and John, about three chapters a day.",
        split(books, gospels, 30), gospels)
    return plans


def write(plans, path):
    """One day per line keeps the file small and its diffs readable."""
    lines = ['{', '  "format": 1,',
             '  "generator": "gen_plans.py from kjv.pack; do not edit by hand",',
             '  "plans": [']
    for index, plan in enumerate(plans):
        lines.append('    {')
        for key in ("id", "title", "summary"):
            lines.append(f'      "{key}": {json.dumps(plan[key], ensure_ascii=False)},')
        lines.append('      "days": [')
        days = [json.dumps(day, separators=(",", ":")) for day in plan["days"]]
        lines.extend(f'        {day}{"," if i < len(days) - 1 else ""}' for i, day in enumerate(days))
        lines.append('      ]')
        lines.append('    }' + (',' if index < len(plans) - 1 else ''))
    lines += ['  ]', '}', '']
    Path(path).write_text("\n".join(lines))


def main():
    here = Path(__file__).resolve().parent
    root = here.parent
    if (root / "assets/packs/kjv.pack").exists():   # Android repo: tool/
        pack, out = root / "assets/packs/kjv.pack", root / "assets/plans.json"
    else:                                           # desktop: crates/core/plans/
        pack, out = root / "bundle/kjv.pack", here / "plans.json"
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--pack", default=pack, help="KJV OMAPACK1 pack")
    parser.add_argument("--out", default=out, help="where to write plans.json")
    parser.add_argument("--check", action="store_true",
                        help="fail when the file on disk is out of date")
    args = parser.parse_args()

    books = layout(read_pack(args.pack))
    plans = build(books)
    if args.check:
        current = json.loads(Path(args.out).read_text())["plans"]
        if current != plans:
            sys.exit(f"{args.out} is out of date; run {Path(__file__).name}")
        print(f"{args.out} is up to date")
        return
    write(plans, args.out)
    for plan in plans:
        chapters = len(flatten(plan["days"]))
        print(f"{plan['id']:16} {len(plan['days']):3} days  {chapters:4} chapters")


if __name__ == "__main__":
    main()
