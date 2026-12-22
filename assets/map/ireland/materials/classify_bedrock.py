"""Draft the explicit material class scores from the published lithology names.

Unknown names are listed for geological review; they must not be silently treated
as missing descriptions. The generated table remains a reviewed input to the
separate offline raster derivation.
"""

from __future__ import annotations

import argparse
import json
import re
import sqlite3
from collections import Counter, defaultdict
from contextlib import closing
from pathlib import Path

HERE = Path(__file__).resolve().parent

# Ordered to keep longer names from being counted again as their suffixes.
TYPES = (
    (r"marbles?", 1000, 1000),
    (
        r"(?:micro|aplo|syeno|monzo)?granites?|granodiorites?|tonalites?|granitoids?|granophyres?|syenites?|monzonites?|monzodiorites?|adamellites?|grits?",
        900,
        0,
    ),
    (r"(?:meta)?gr[ae]ywackes?|wackes?", 300, 0),
    (r"sandstones?", 900, 0),
    (
        r"metalimestones?|limestones?|lime[- ]mudstones?|calcilutites?|cementstones?|dolostones?|dolomites?|calcarenites?|calcisiltites?|grainstones?|packstones?|wackestones?|oolites?|micrites?|carbonates?",
        800,
        1000,
    ),
    (r"chalk", 500, 1000),
    (
        r"metabasaltic[- ]rock|metavolcanics?|metabasites?|metagabbros?|metadolerites?|amphibolites?|hornblendic(?: rocks?)?|mylonites?|myloniti[sz]ed(?: rocks?)?|fault rocks?|m[eé]langes?|complex banded zones?|diamictites?|aplites?|pegmatites?|agglomerates?|volcaniclastics?|pebble beds",
        300,
        0,
    ),
    (
        r"basalts?|dolerites?|microgabbros?|gabbros?|diorites?|andesites?|lavas?|felsites?|rhyolites?|porphyr(?:y|ies)|slates?|psammites?|basic intrusives?|clinopyroxenites?|trachytes?|mugearites?|dacites?|rhyodacites?",
        500,
        0,
    ),
    (
        r"quartzites?|quarztites?|(?:para|ortho)?gneiss(?:es)?|conglomerates?|breccias?|tuffs?|metalavas?|metatuffs?|metadiamictites?|serpentinites?|lamprophyres?|metamorphic rocks?",
        300,
        0,
    ),
    (r"schists?|shists?|pelites?|semipelites?|siltstones?|phyllites?", 200, 0),
    (r"shales?|mudstones?|argillaceous rocks?|argillites?", 100, 0),
    (r"bauxite[- ]clays?|clays?|lignites?|bauxites?|evaporites?", 0, 0),
    (r"pyroclastic(?: rocks?)?", 300, 0),
    (r"volcanic(?: rocks?)?|volcanics?", 500, 0),
)


def classify(description: str) -> tuple[list[int] | None, list[str]]:
    """Score the plain mean of distinct rock types named in one description."""
    spans: list[tuple[int, int]] = []
    types: dict[str, tuple[int, int]] = {}
    for pattern, quality, lime in TYPES:
        for match in re.finditer(rf"\b(?:{pattern})\b", description, flags=re.IGNORECASE):
            if any(match.start() < end and match.end() > start for start, end in spans):
                continue
            spans.append(match.span())
            types[match.group().casefold().rstrip("s")] = (quality, lime)
    if not types:
        return None, []
    values = list(types.values())
    return [
        sum(value[0] for value in values) // len(values),
        sum(value[1] for value in values) // len(values),
    ], list(types)


def lexicon() -> dict[str, tuple[str, str]]:
    """Read the pinned GSI formation descriptions by NEW_CODE."""
    with closing(sqlite3.connect(HERE / "src/bedrock_lexicon.gpkg")) as connection:
        rows = connection.execute(
            "SELECT NEW_CODE, ROCKTYPE, LITHLEGEND FROM bedrock_lexicon"
        ).fetchall()
    result: dict[str, tuple[str, str]] = {}
    for row in rows:
        code, rock, legend = (value or "" for value in row)
        if code and (rock or legend) and code not in result:
            result[str(code)] = (str(legend), str(rock))
    return result


def choose_fields(legend: str, rock: str, description: str) -> tuple[list[int] | None, str]:
    """Use the detailed lexicon field first, then the broad field, then the map."""
    for field in (legend, rock, description):
        values, _ = classify(field)
        if values is not None:
            return values, field
    return None, ""


def update() -> None:
    """Update the two bedrock sections and list source codes requiring review."""
    file = HERE / "classes.toml"
    original = file.read_text().split("\n[bedrock]\n", 1)[0].splitlines()
    for name, fields in (
        ("bedrock", ["NEWCODE", "LITHCODE", "DESCRIPT"]),
        ("ni_bedrock", ["LEX_RCS", "RCS_D"]),
    ):
        with closing(sqlite3.connect(HERE / "src" / f"{name}.gpkg")) as connection:
            rows = connection.execute(f"SELECT {', '.join(fields)} FROM {name}").fetchall()
        grouped: dict[str, Counter[str]] = defaultdict(Counter)
        for values in rows:
            row = [value if value is not None else "" for value in values]
            key = "|".join(str(value) for value in row[:-1])
            grouped[key][str(row[-1])] += 1
        original.extend(["", f"[{name}]"])
        for key, descriptions in sorted(grouped.items()):
            description = " ".join(descriptions.most_common(1)[0][0].split()).replace("#", "")
            original.append(f"{json.dumps(key)} = [0, 0] # {description}")
    lookup = lexicon()
    section = ""
    no_description: list[str] = []
    for index, line in enumerate(original):
        if line.startswith("["):
            section = line.strip("[]")
            continue
        if section not in {"bedrock", "ni_bedrock"} or " = [" not in line:
            continue
        before, _, comment = line.partition(" # ")
        key_text = before.split(" = ", 1)[0]
        code = json.loads(key_text)
        description = comment.split(" [lexicon:", 1)[0].strip()
        while description.startswith("No named rock type in map or lexicon; r13 fallback."):
            description = description.removeprefix(
                "No named rock type in map or lexicon; r13 fallback."
            ).strip()
        if description == "nan":
            description = ""
        comment = description
        legend, rock = (
            lookup.get(code.split("|", 1)[0], ("", "")) if section == "bedrock" else ("", "")
        )
        values, selected = choose_fields(legend, rock, description)
        reference = " ".join(selected.split()) if selected in (legend, rock) else ""
        if values is not None and reference:
            comment = f"{description} [lexicon: {reference}]"
        if values is None:
            label = ("gsi:" if section == "bedrock" else "gsni:") + code
            no_description.append(label)
            values = [300, 0]
            comment = f"No named rock type in map or lexicon; r13 fallback. {description}"
        original[index] = f"{key_text} = {values} # {comment}"
    original.extend(["", "[unclassified_bedrock]"])
    original.extend(f"{json.dumps(key)} = true" for key in sorted(no_description))
    file.write_text("\n".join(original) + "\n")
    print(f"{len(no_description)} codes have no description after the GSI lexicon")


if __name__ == "__main__":
    argparse.ArgumentParser(description=__doc__).parse_args()
    update()
