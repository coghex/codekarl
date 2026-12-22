"""Write a scratch scenario of several separate copies of a scenario, side by side (CK-648).

    tools/scenario_copies.py --scenario assets/scenarios/ireland-768 --copies 3 --out DIRECTORY

The result is an asset root of its own, `DIRECTORY/scenarios/<name>` with its map and the game's rules, for `sim-bench`. The copies
lie on the same rows of the world, so every one keeps the distances, soils and climate of the original, with open sea between them.
The first copy keeps the shipped ids and the others add `_c2`, `_c3` and so on; the scenario keeps its own id, by which the game
finds its figures. DIRECTORY must be a new folder in the system's temporary directory; nothing is written anywhere else.
"""

import argparse
import hashlib
import importlib.machinery
import importlib.util
import json
import math
import re
import shutil
import sys
import tempfile
import tomllib
from collections.abc import Callable, Iterable
from pathlib import Path
from types import ModuleType
from typing import Any

import numpy as np
from numpy.typing import NDArray
from PIL import Image

HUB = Path(__file__).resolve().parents[1]
CELL_METRES = 839.0
MERCATOR_RADIUS_METRES = 6_378_137.0
MAX_CROP_DIMENSION = 8192
# From one copy to the next, in cells. Places of neighbouring copies are then over 215 km apart over the ground: further than any
# table of neighbours in the shipped rules reaches (209.9 km, how far a trader looks). `sim-bench --copies` checks what the game loads.
PITCH_CELLS = 1040
# The sea between two copies: further from land than any boat of the rules goes.
FAR_FROM_LAND = 65_535

Table = dict[str, Any]
Layer = NDArray[Any]


def fail(message: str) -> ValueError:
    return ValueError(message)


def read_toml(path: Path) -> Table:
    with path.open("rb") as file:
        return tomllib.load(file)


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


class ReadOnlyLoader(importlib.machinery.SourceFileLoader):
    """Loads a module without keeping its bytecode beside it."""

    def set_data(self, path: str, data: object, *, _mode: int = 0o666) -> None:
        """Write nothing: this is how the loader would store the bytecode."""


def network_tool() -> ModuleType:
    """The tool that writes the shipped network: its writer and its count of the waters are used here."""
    path = HUB / "assets/map/ireland/network.py"
    loader = ReadOnlyLoader("ireland_network", str(path))
    spec = importlib.util.spec_from_file_location("ireland_network", path, loader=loader)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def toml_value(value: Any) -> str:  # noqa: ANN401  # TOML values are heterogeneous.
    if isinstance(value, dict):
        return "{ " + ", ".join(f"{toml_key(k)} = {toml_value(v)}" for k, v in value.items()) + " }"
    if isinstance(value, list):
        return "[" + ", ".join(toml_value(item) for item in value) + "]"
    if isinstance(value, str):
        # JSON leaves DEL as it is, which TOML does not allow.
        return json.dumps(value, ensure_ascii=False).replace("\x7f", "\\u007f")
    if isinstance(value, bool | int):
        return json.dumps(value)
    if isinstance(value, float) and math.isfinite(value):
        return repr(value)
    raise fail(f"no TOML for {value!r}")


def toml_key(key: str) -> str:
    return key if re.fullmatch(r"[A-Za-z0-9_-]+", key) else json.dumps(key, ensure_ascii=False)


def dump_toml(document: Table) -> str:
    """A document as TOML: each table of it and each entry of its arrays of tables has a heading, and what they hold is inline."""
    plain, headed = [], []
    for key, value in document.items():
        if isinstance(value, dict):
            headed.append(f"\n[{toml_key(key)}]")
            headed.extend(f"{toml_key(k)} = {toml_value(v)}" for k, v in value.items())
        elif isinstance(value, list) and value and all(isinstance(item, dict) for item in value):
            for item in value:
                headed.append(f"\n[[{toml_key(key)}]]")
                headed.extend(f"{toml_key(k)} = {toml_value(v)}" for k, v in item.items())
        else:
            plain.append(f"{toml_key(key)} = {toml_value(value)}")
    return "\n".join([*plain, *headed]) + "\n"


def renamed(item: Table, copy: int, fields: Iterable[str]) -> Table:
    """The item of a later copy: the ids in these fields are that copy's."""
    return {k: own(v, copy) if k in fields and v else v for k, v in item.items()}


def own(identifier: str, copy: int, join: str = "_") -> str:
    return identifier if copy == 1 else f"{identifier}{join}c{copy}"


def keyed(table: Table, copies: int, entry: Callable[[Table, int], Table] | None = None) -> Table:
    """A table keyed by ids, with every copy's entries."""
    return {
        own(key, copy): entry(value, copy) if entry else value
        for copy in range(1, copies + 1)
        for key, value in table.items()
    }


def repeated(items: list[Table], copies: int, entry: Callable[[Table, int], Table]) -> list[Table]:
    return [entry(item, copy) for copy in range(1, copies + 1) for item in items]


def shift_degrees(cells: int) -> float:
    """How many degrees of longitude a number of cells is."""
    return math.degrees(cells * CELL_METRES / MERCATOR_RADIUS_METRES)


def expect(table: Table, known: Iterable[str], where: str) -> None:
    """A field this tool does not know may hold an id it would leave pointing at the first copy."""
    unknown = sorted(set(table) - set(known))
    if unknown:
        raise fail(f"{where}: unknown {', '.join(unknown)}; teach this tool what it refers to")


# ---------------------------------------------------------------------------------------------------------------------
# The scenario's files


def locations(document: Table, copies: int, pitch: int) -> Table:
    expect(document, ["location"], "locations.toml")

    def entry(item: Table, copy: int) -> Table:
        moved = renamed(item, copy, ["id"])
        if copy > 1:
            moved["lon"] = item["lon"] + shift_degrees((copy - 1) * pitch)
        return moved

    return {"location": repeated(document["location"], copies, entry)}


def economy(document: Table, copies: int) -> Table:
    lists, tables = ("stone_built", "horses_always"), ("places", "nobles")
    shared, contracts = ("building_forms", "defaults"), "opening_contracts"
    expect(document, [*lists, *tables, *shared, contracts], "economy.toml")
    result = dict(document)
    for key in lists:
        if key in document:
            result[key] = [own(i, c) for c in range(1, copies + 1) for i in document[key]]
    for key in tables:
        if key in document:
            result[key] = keyed(document[key], copies)
    if contracts in document:
        result[contracts] = repeated(
            document[contracts], copies, lambda item, copy: renamed(item, copy, ["place"])
        )
    return result


def houses(document: Table, copies: int) -> Table:
    expect(document, ["house", "subhouse"], "houses.toml")
    return {
        "house": keyed(document["house"], copies),
        "subhouse": keyed(
            document["subhouse"], copies, lambda item, copy: renamed(item, copy, ["house"])
        ),
    }


FIGURE_IDS = ("house", "subhouse", "house_of_birth", "father", "mother", "spouse", "location")
LIFE = (
    "born",
    "born_estimated",
    "died",
    "died_estimated",
    "died_before_start",
    "alive_at_start",
)


def figures(document: Table, copies: int) -> Table:
    """The load file: the figures' structure."""
    expect(document, ["figure", "dead_parent", "strand", "slot"], "the figures' load file")
    ids = {
        "figure": ("key", *FIGURE_IDS),
        "dead_parent": ("key", *FIGURE_IDS),
        "strand": ("a", "b"),
        "slot": ("key", "location"),
    }

    # What holds no id.
    plain = {
        "figure": ("office", "pop_kind", "died_date", *LIFE),
        "dead_parent": ("name", "genitive", "sex", "pop_kind", *LIFE),
        "strand": ("kind", "strength"),
        "slot": ("member",),
    }

    def entry(table: str) -> Callable[[Table, int], Table]:
        def moved(item: Table, copy: int) -> Table:
            expect(item, [*ids[table], *plain[table]], f"the figures' load file, {table}")
            return renamed(item, copy, ids[table])

        return moved

    return {table: repeated(items, copies, entry(table)) for table, items in document.items()}


def research(document: Table, copies: int) -> Table:
    """The research file: what is said of the figures. Its parents may have a note after the key."""
    expect(document, ["defaults", "location", "figure", "slot"], "the figures' research file")

    def entry(item: Table, copy: int) -> Table:
        moved = renamed(item, copy, ["key", "location"])
        for field in ("father", "mother", "spouse"):
            if field in moved and copy > 1:
                moved[field] = re.sub(r"^[a-z0-9_]+", lambda m: own(m[0], copy), moved[field])
        return moved

    return {
        "defaults": document.get("defaults", {}),
        "location": keyed(document.get("location", {}), copies),
        "figure": repeated(document["figure"], copies, entry),
        "slot": repeated(document.get("slot", []), copies, entry),
    }


# ---------------------------------------------------------------------------------------------------------------------
# The map's files


def rivers(document: Table, copies: int, pitch: int) -> Table:
    expect(document, ["format", "tiers", "river", "stretch"], "rivers.toml")

    def river(item: Table, copy: int) -> Table:
        if copy == 1:
            return item
        return item | {"id": own(item["id"], copy, "-"), "name": f"{item['name']} ({copy})"}

    def stretch(item: Table, copy: int) -> Table:
        if copy == 1:
            return item
        east = shift_degrees((copy - 1) * pitch)
        ends = item["ends"]
        return item | {
            "id": own(item["id"], copy, "-"),
            "river": own(item["river"], copy, "-"),
            "ends": ends if ends == "sea" else own(ends, copy, "-"),
            "points": [[lat, lon + east] for lat, lon in item["points"]],
        }

    return {
        **{key: document[key] for key in ("format", "tiers")},
        "river": repeated(document["river"], copies, river),
        "stretch": repeated(document["stretch"], copies, stretch),
    }


def spread(layer: Layer, copies: int, pitch: int, between: int | None = None) -> Layer:
    """A layer with every copy, and the nearest edge's values, or one value, in the sea between them."""
    width = layer.shape[1]
    gap = pitch - width
    if copies > 1 and gap < 1:
        raise fail(f"copies {pitch} cells apart overlap: one is {width} wide")
    left = np.repeat(layer[:, -1:], gap // 2, axis=1)
    right = np.repeat(layer[:, :1], gap - gap // 2, axis=1)
    sea = np.concatenate([left, right], axis=1)
    if between is not None:
        sea = np.full_like(sea, between)
    return np.concatenate([layer, *[part for _ in range(copies - 1) for part in (sea, layer)]], 1)


def read_png(path: Path) -> Layer:
    with Image.open(path) as image:
        return np.array(image)


def sea_and_lake(terrain: Layer, rules: Table) -> tuple[Layer, Layer]:
    """Which cells are sea and which are lake."""
    keys = {row["name"]: bytes.fromhex(row["key"]) for row in rules["terrain"]}
    sea, lake = (np.all(terrain == list(keys[name]), axis=2) for name in ("sea", "lake"))
    return sea, lake


# ---------------------------------------------------------------------------------------------------------------------
# The stored network

# The tables whose ids are numbers, with the document's next free one.
NEXT = {"node": "next_node_id", "stretch": "next_stretch_id", "landing": "next_landing_id"}


def network(document: Table, copies: int, pitch: int) -> Table:
    """The stored network with every copy's nodes, ways and waters; the bodies of water are still to be counted."""
    steps: dict[str, int] = {table: document[key] for table, key in NEXT.items()}
    steps |= {"joint": len(document["joint"]), "reach": len(document["reach"])}

    def number(value: int, table: str, copy: int) -> int:
        return value + (copy - 1) * steps[table]

    def cell(value: list[int], copy: int) -> list[int]:
        return [value[0] + (copy - 1) * pitch, value[1]]

    # What each field of each table is: the table a number counts, or a rule by name.
    fields: dict[str, dict[str, str]] = {
        "node": {"id": "node", "cell": "cell", "place": "id"},
        "stretch": {
            "id": "stretch",
            "from": "node",
            "to": "node",
            "cells": "cells",
            "crossings": "rivers",
            "wades": "rivers",
            "landing_from": "landing",
            "landing_to": "landing",
        },
        "link": {
            "id": "line",
            "road": "line",
            "from_node": "node",
            "to_node": "node",
            "stretches": "walk",
            "record": "record",
        },
        "join": {"link": "line", "parent": "line", "node": "node"},
        "road": {"id": "line", "links": "lines"},
        "access": {"place": "id", "landing": "node"},
        "river_break": {"stretch": "line", "cell": "cell", "above": "joint", "below": "joint"},
        "mark": {"place": "id"},
        "joint": {"id": "joint", "stretch": "line", "cell": "cell"},
        "reach": {"id": "reach", "stretch": "line", "from": "joint", "to": "joint"},
        "water_join": {"reach": "reach", "to_reach": "reach", "cell": "cell"},
        "landing": {
            "id": "landing",
            "node": "node",
            "survey": "line",
            "shore": "cell",
            "cell": "cell",
            "joint": "joint",
            "crossing": "stretch",
        },
        "strait": {"place": "id", "from": "node", "to": "node"},
    }
    # The fields that are the same in every copy.
    plain = {
        "stretch": ("length_m", "category", "level", "tidal"),
        "node": ("kind",),
        "join": ("end", "along_m"),
        "road": ("name",),
        "access": ("quality",),
        "river_break": ("name",),
        "reach": ("usable", "length_mm", "kind", "begin", "end"),
        "water_join": ("classes",),
        "landing": ("bank", "run", "end", "approach_m", "bodies"),
        "strait": ("length_m", "classes"),
    }
    top = ("format", "hand_list_sha256", "baseline_sha256", "cell_side_mm", "river_width_mm")
    hashes = ("terrain_sha256", "rivers_sha256", "sea_distance", "sea_distance_sha256")
    expect(document, [*top, *hashes, *NEXT.values(), "water_class", *fields], "roads.toml")
    rules: dict[str, Callable[[Any, int], Any]] = {
        "cell": cell,
        "cells": lambda value, copy: [cell(item, copy) for item in value],
        "id": own,
        "line": lambda value, copy: own(value, copy, "-"),
        "lines": lambda value, copy: [own(item, copy, "-") for item in value],
        "rivers": lambda value, copy: [
            item | {"river": own(item["river"], copy, "-")} for item in value
        ],
        "walk": lambda value, copy: [[number(n, "stretch", copy), way] for n, way in value],
        # The network tool's own note of the course it approved, which the game keeps and does not read.
        "record": lambda value, copy: value if copy == 1 else "",
    }

    def entry(table: str) -> Callable[[Table, int], Table]:
        def moved(item: Table, copy: int) -> Table:
            expect(item, [*fields[table], *plain.get(table, ())], f"roads.toml {table}")
            result = {}
            for key, value in item.items():
                rule = fields[table].get(key)
                if rule is None:
                    result[key] = value
                elif rule in rules:
                    result[key] = rules[rule](value, copy)
                else:
                    result[key] = number(value, rule, copy)
            return result

        return moved

    result = dict(document)
    for table in fields:
        if table in document:
            result[table] = repeated(document[table], copies, entry(table))
    for table, key in NEXT.items():
        result[key] = copies * steps[table]
    return result


def count_waters(
    tool: ModuleType, graph: Table, sea: Layer, lake: Layer, distance: Layer
) -> list[Table]:
    """The bodies of water of each kind of boat, numbered as the loader numbers them."""
    usable = []
    for boat in graph["water_class"]:
        rows, columns = np.nonzero(lake | (sea & (distance <= boat["reach_m"])))
        usable.append(set(zip(columns.tolist(), rows.tolist(), strict=True)))
    water = {"joints": graph["joint"], "reaches": graph["reach"], "joins": graph["water_join"]}
    height, width = distance.shape
    bodies: list[Table] = tool.water_bodies(water, usable, width, height)
    return bodies


def number_waters(graph: Table, bodies: list[Table]) -> None:
    """Write the counts and every landing's bodies."""
    marked = {mark["place"] for mark in graph.get("mark", [])}
    places = {node["id"]: node.get("place") for node in graph["node"]}
    boats = graph["water_class"]
    graph["water_class"] = [
        boat | {"bodies": worked["count"]} for boat, worked in zip(boats, bodies, strict=True)
    ]
    for landing in graph["landing"]:
        landing["bodies"] = [
            -1
            if places[landing["node"]] in marked and not boat["sea_going"]
            else worked["cells"].get(tuple(landing["cell"]), -1)
            if "cell" in landing
            else worked["joints"].get(landing["joint"], -1)
            for boat, worked in zip(boats, bodies, strict=True)
        ]


# ---------------------------------------------------------------------------------------------------------------------
# The whole


def crop_width(width: int, copies: int, pitch: int) -> int:
    """How wide the map is.

    Raises when the map loader would refuse it."""
    if copies < 1:
        raise fail("--copies must be at least 1")
    total = (copies - 1) * pitch + width
    if total > MAX_CROP_DIMENSION:
        most = (MAX_CROP_DIMENSION - width) // pitch + 1
        raise fail(
            f"{copies} copies need a map {total} cells wide, and the game's loader takes at most "
            f"{MAX_CROP_DIMENSION}: at most {most} copies fit, {pitch} cells apart"
        )
    return total


def scratch_folders() -> list[Path]:
    """Where scratch scenarios may go."""
    return [Path(folder).resolve() for folder in (tempfile.gettempdir(), "/private/tmp")]


def output_folder(out: Path) -> Path:
    """The new folder to write: in a scratch folder once its links are followed, so never in a project's own."""
    out = out.resolve()
    allowed = scratch_folders()
    if not any(out.is_relative_to(folder) for folder in allowed):
        places = " or ".join(str(folder) for folder in allowed)
        raise fail(f"{out} is not scratch: --out must be a new folder in {places}")
    if out.exists():
        raise fail(f"{out} already exists")
    return out


def generate(scenario: Path, copies: int, out: Path, pitch: int = PITCH_CELLS) -> Table:
    """Write the copies of a scenario as an asset root of its own, and say what was written."""
    scenario = scenario.resolve()
    assets = scenario.parents[1]
    settings = read_toml(scenario / "scenario.toml")
    source_map = assets / "map" / settings["map"]
    map_file = read_toml(source_map / "map.toml")
    width = crop_width(map_file["crop"]["width"], copies, pitch)
    out = output_folder(out)
    figure_base = settings["id"].replace("_", "-")

    files: dict[str, bytes] = {}

    def put(name: str, document: Table) -> None:
        files[name] = dump_toml(document).encode()

    home = f"scenarios/{scenario.name}"
    chart = f"map/{settings['map']}"
    files[f"{home}/scenario.toml"] = (scenario / "scenario.toml").read_bytes()
    put(
        f"{home}/{settings['locations']}",
        locations(read_toml(scenario / settings["locations"]), copies, pitch),
    )
    put(f"{home}/economy.toml", economy(read_toml(scenario / "economy.toml"), copies))
    put(f"{home}/houses.toml", houses(read_toml(scenario / "houses.toml"), copies))
    for name, rule in ((f"{figure_base}-load.toml", figures), (f"{figure_base}.toml", research)):
        put(f"{home}/{name}", rule(read_toml(scenario / name), copies))
    # The game reads only the hand list's hash; the ways worked from it are the stored network's.
    hand_list = (scenario / "network.toml").read_bytes()
    files[f"{home}/network.toml"] = (
        f"# The roads.toml beside this holds {copies} copies of the network worked from a hand list of sha256\n"
        f"# {sha256(hand_list)}.\n"
    ).encode()

    put(f"{chart}/map.toml", map_file | {"crop": map_file["crop"] | {"width": width}})
    layers = map_file["layers"]
    for name in (layers["terrain_rules"], "location_kinds.toml"):
        files[f"{chart}/{name}"] = (source_map / name).read_bytes()
    put(
        f"{chart}/{layers['rivers']}",
        rivers(read_toml(source_map / layers["rivers"]), copies, pitch),
    )

    out.mkdir(parents=True)
    for folder in (home, chart):
        (out / folder).mkdir(parents=True)
    for name in sorted(set(layers.values()) - {layers["terrain_rules"], layers["rivers"]}):
        Image.fromarray(spread(read_png(source_map / name), copies, pitch)).save(out / chart / name)
    terrain = read_png(out / chart / layers["terrain"])
    distance = spread(read_png(scenario / "sea_distance.png"), copies, pitch, FAR_FROM_LAND)
    Image.fromarray(distance).save(out / home / "sea_distance.png")

    tool = network_tool()
    graph = network(read_toml(scenario / "roads.toml"), copies, pitch)
    sea, lake = sea_and_lake(terrain, read_toml(source_map / layers["terrain_rules"]))
    number_waters(graph, count_waters(tool, graph, sea, lake, distance))
    graph |= {
        "hand_list_sha256": sha256(files[f"{home}/network.toml"]),
        "terrain_sha256": sha256((out / chart / layers["terrain"]).read_bytes()),
        "rivers_sha256": sha256(files[f"{chart}/{layers['rivers']}"]),
        "sea_distance_sha256": sha256((out / home / "sea_distance.png").read_bytes()),
    }
    files[f"{home}/roads.toml"] = tool.dump_roads(graph).encode()
    for name, data in files.items():
        (out / name).write_bytes(data)
    shutil.copytree(assets / "game", out / "game")
    if (assets / "map/backdrop").is_dir():
        shutil.copytree(assets / "map/backdrop", out / "map/backdrop")

    record = {
        "source": str(scenario),
        "copies": copies,
        "pitch_cells": pitch,
        "crop": [width, map_file["crop"]["height"]],
        "locations": copies * len(read_toml(scenario / settings["locations"])["location"]),
        "generator_sha256": sha256(Path(__file__).read_bytes()),
        "source_sha256": tree(scenario) | {f"map/{k}": v for k, v in tree(source_map).items()},
        "written_sha256": tree(out),
    }
    (out / "copies.json").write_text(json.dumps(record, indent=2) + "\n")
    return record


def tree(folder: Path) -> dict[str, str]:
    return {
        path.relative_to(folder).as_posix(): sha256(path.read_bytes())
        for path in sorted(folder.rglob("*"))
        if path.is_file() and "__pycache__" not in path.parts
    }


def main(arguments: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n", 1)[0])
    parser.add_argument("--scenario", type=Path, default=HUB / "assets/scenarios/ireland-768")
    parser.add_argument("--copies", type=int, required=True)
    parser.add_argument("--out", type=Path, required=True)
    options = parser.parse_args(arguments)
    try:
        record = generate(options.scenario, options.copies, options.out)
    except (OSError, ValueError) as error:
        print(f"scenario_copies: {error}", file=sys.stderr)
        return 1
    print(
        f"{options.out}: {record['copies']} copies, {record['locations']} locations, "
        f"a map of {record['crop'][0]} x {record['crop'][1]} cells"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
