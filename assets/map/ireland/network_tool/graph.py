"""Hand-list validation, road graph construction, seed import, and river indexing."""

import json
import math
import tomllib
from collections.abc import Callable
from fractions import Fraction
from itertools import pairwise
from pathlib import Path
from typing import Any

from .geometry import (
    _DISTANCE,
    _MAX_LEVEL,
    _TWO,
    Cell,
    Land,
    allocate_ids,
    complete_join,
    ground_length,
    legal_course,
    project_cell,
    project_point,
    split_courses,
    starting_state,
)
from .water_geometry import validate_water


def validate_hand_list(  # noqa: PLR0912, PLR0915  # Validation names the table and fault at each boundary.
    data: dict[str, Any], locations: dict[str, Cell], land: Land, origin: Cell = (0, 0)
) -> None:
    """Refuse malformed hand-list entries before a proposal writes anything."""

    def keys(
        table: str, entry: dict[str, Any], allowed: set[str], required: frozenset[str] = frozenset()
    ) -> None:
        if not isinstance(entry, dict):
            raise ValueError(f"{table}: expected a table")
        unknown = set(entry) - allowed
        if unknown:
            raise ValueError(f"{table}: unknown key {sorted(unknown)[0]}")
        missing = required - set(entry)
        if missing:
            raise ValueError(f"{table}: missing {sorted(missing)[0]}")

    def on_land(cell: Cell, label: str) -> None:
        if not legal_course(land, [cell]):
            raise ValueError(f"{label}: cell {cell} outside crop or on water")

    def cell_value(value: object, label: str) -> Cell:
        if (
            not isinstance(value, list)
            or len(value) != _TWO
            or any(type(n) is not int for n in value)
        ):
            raise ValueError(f"{label}: cell must have two integers")
        cell = (value[0], value[1])
        on_land(cell, label)
        return cell

    keys(
        "network",
        data,
        {
            "costs",
            "road",
            "access",
            "landing",
            "link",
            "crossing",
            "water",
            "water_class",
            "river_break",
            "mark",
        },
    )
    validate_water(data, locations)
    for entry in data.get("crossing", []):
        fields = {"river", "at", "kind", "note"}
        keys("crossing", entry, fields, frozenset(fields))
        if any(not isinstance(entry[name], str) or not entry[name] for name in fields - {"at"}):
            raise ValueError("crossing: river, kind and note must be nonempty strings")
        at = entry["at"]
        if (
            not isinstance(at, list)
            or len(at) != _TWO
            or any(type(value) is not int for value in at)
            or not 0 <= at[1] < len(land)
            or not 0 <= at[0] < len(land[0])
        ):
            raise ValueError("crossing: at must be a cell inside the crop")
        if entry["kind"] not in {"ford", "none"}:
            raise ValueError(f"crossing: invalid kind {entry['kind']}")
    if "costs" in data:
        costs = data["costs"]
        fields = {"terrain", "slope", "fertile", "crossing_base", "crossing_per_m", "reuse"}
        keys("costs", costs, fields, frozenset(fields))
        if not isinstance(costs["terrain"], dict) or not costs["terrain"]:
            raise ValueError("costs terrain: expected nonempty table")
        for name, number in costs["terrain"].items():
            if type(number) not in (int, float) or not math.isfinite(number) or number <= 0:
                raise ValueError(f"costs terrain {name}: expected a positive number")
        for name in fields - {"terrain"}:
            number = costs[name]
            if type(number) not in (int, float) or not math.isfinite(number) or number < 0:
                raise ValueError(f"costs {name}: expected a nonnegative number")
        if not 0 < costs["reuse"] <= 1:
            raise ValueError("costs reuse: expected a value above zero and at most one")
    roads: set[str] = set()
    for item in data.get("road", []):
        keys("road", item, {"id", "name"}, frozenset({"id", "name"}))
        name = item["id"]
        if name in roads:
            raise ValueError(f"road {name}: repeated id")
        roads.add(name)
    accesses: set[str] = set()
    for item in data.get("access", []):
        keys("access", item, {"place", "quality"}, frozenset({"place", "quality"}))
        name = item["place"]
        if name in accesses or name not in locations:
            raise ValueError(f"access {name}: repeated or unknown place")
        if item["quality"] not in {"offshore", "offshore_at_high_tide"}:
            raise ValueError(f"access {name}: unknown quality")
        accesses.add(name)
    landings: set[str] = set()
    landing_cells: dict[str, Cell] = {}
    for item in data.get("landing", []):
        keys("landing", item, {"place", "cell"}, frozenset({"place", "cell"}))
        name = item["place"]
        if name in landings or name not in accesses:
            raise ValueError(f"landing {name}: repeated or no access quality")
        landing_cells[name] = cell_value(item["cell"], f"landing {name}")
        landings.add(name)
    if landings != accesses:
        raise ValueError(f"access {sorted(accesses - landings)[0]}: missing landing")
    for name, cell in locations.items():
        on_land(cell, f"location {name}")
    seen: set[str] = set()
    for item in data.get("link", []):
        keys(
            "link",
            item,
            {"id", "road", "from", "to", "via", "category", "level", "note"},
            frozenset({"id", "from", "to", "category", "level"}),
        )
        name = item["id"]
        if name in seen:
            raise ValueError(f"link {name}: repeated id")
        if item.get("road") is not None and item["road"] not in roads:
            raise ValueError(f"link {name}: unknown road")
        if item.get("category") not in {"road", "path"}:
            raise ValueError(f"link {name}: unknown category")
        if type(item.get("level")) is not int or not 0 <= item["level"] <= _MAX_LEVEL:
            raise ValueError(f"link {name}: invalid level")
        resolved: list[tuple[str, str | None, Cell]] = []
        for end in (item["from"], item["to"]):
            if isinstance(end, str):
                if end not in locations:
                    raise ValueError(f"link {name}: unknown place {end}")
                resolved.append(("place", end, landing_cells.get(end, locations[end])))
            elif isinstance(end, dict):
                keys(f"link {name} parent", end, {"parent", "cell"}, frozenset({"parent", "cell"}))
                if end.get("parent") not in seen:
                    raise ValueError(f"link {name}: unknown or later parent {end.get('parent')}")
                resolved.append(
                    ("parent", None, cell_value(end.get("cell"), f"link {name} parent"))
                )
            else:
                raise ValueError(f"link {name}: invalid end")
        via = item.get("via", [])
        left, right = resolved
        same_node = left[2] == right[2] and (
            left[0] == "parent" or right[0] == "parent" or left[1] == right[1]
        )
        if same_node and via:
            raise ValueError(f"link {name}: same node cannot have a pin or through place")
        for waypoint in via:
            if isinstance(waypoint, str):
                if waypoint not in locations:
                    raise ValueError(f"link {name}: unknown place {waypoint}")
            elif isinstance(waypoint, dict):
                keys(
                    f"link {name} pin",
                    waypoint,
                    {"lat", "lon", "note"},
                    frozenset({"lat", "lon", "note"}),
                )
                if not isinstance(waypoint["note"], str) or not waypoint["note"].strip():
                    raise ValueError(f"link {name} pin: note is required")
                if any(
                    type(waypoint[key]) not in (int, float) or not math.isfinite(waypoint[key])
                    for key in ("lat", "lon")
                ):
                    raise ValueError(f"link {name} pin: invalid latitude or longitude")
                try:
                    pin = project_cell(waypoint["lat"], waypoint["lon"], origin)
                except ValueError as error:
                    raise ValueError(f"link {name} pin: {error}") from error
                on_land(pin, f"link {name} pin")
            else:
                raise ValueError(f"link {name}: invalid waypoint")
        seen.add(name)


_WATER_TOP = (
    "river_width_mm",
    "terrain_sha256",
    "rivers_sha256",
    "sea_distance",
    "sea_distance_sha256",
    "next_landing_id",
)


def _by_id(item: dict[str, Any]) -> tuple[Any, ...]:
    return (item["id"],)


_TABLE_ORDER: dict[str, Callable[[dict[str, Any]], tuple[Any, ...]]] = {
    "join": lambda item: (item["link"], item["end"]),
    "access": lambda item: (item["place"],),
    "river_break": lambda item: (item["name"],),
    "mark": lambda item: (item["place"],),
    "water_join": lambda item: (
        item["reach"],
        item.get("to_reach", -1),
        tuple(item.get("cell", ())),
    ),
    "strait": lambda item: (item["from"], item["to"]),
}


def dump_roads(graph: dict[str, Any]) -> str:
    """Serialize the network in stable table and field order."""
    table_fields = {
        "node": ("id", "kind", "cell", "place"),
        "stretch": (
            "id",
            "from",
            "to",
            "cells",
            "length_m",
            "category",
            "level",
            "tidal",
            "crossings",
            "wades",
            "landing_from",
            "landing_to",
        ),
        "link": ("id", "road", "from_node", "to_node", "stretches", "record"),
        "join": ("link", "end", "parent", "node", "along_m"),
        "road": ("id", "name", "links"),
        "access": ("place", "quality", "landing"),
        "water_class": ("id", "reach_m", "sea_going", "bodies"),
        "river_break": ("name", "stretch", "cell", "above", "below"),
        "mark": ("place",),
        "joint": ("id", "stretch", "cell"),
        "reach": ("id", "stretch", "from", "to", "usable", "length_mm", "kind", "begin", "end"),
        "water_join": ("reach", "to_reach", "cell", "classes"),
        "landing": (
            "id",
            "node",
            "bank",
            "survey",
            "shore",
            "run",
            "cell",
            "joint",
            "crossing",
            "end",
            "approach_m",
            "bodies",
        ),
        "strait": ("place", "from", "to", "length_m", "classes"),
    }
    top_fields = (
        "format",
        "hand_list_sha256",
        "baseline_sha256",
        "next_node_id",
        "next_stretch_id",
        "cell_side_mm",
    )
    lines = ["# Generated by the network tool; do not edit by hand."]

    def toml_value(value: Any) -> str:  # noqa: ANN401  # Serialized graph values are heterogeneous.
        if isinstance(value, dict):
            return (
                "{ "
                + ", ".join(f"{key} = {toml_value(item)}" for key, item in value.items())
                + " }"
            )
        if isinstance(value, list):
            return "[" + ", ".join(toml_value(item) for item in value) + "]"
        return json.dumps(value, ensure_ascii=True)

    for field in (*top_fields, *_WATER_TOP):
        if field in graph:
            lines.append(f"{field} = {json.dumps(graph[field], ensure_ascii=True)}")
    for table, fields in table_fields.items():
        entries = graph.get(table, [])
        if table != "water_class":
            entries = sorted(entries, key=_TABLE_ORDER.get(table, _by_id))
        for entry in entries:
            lines.extend(("", f"[[{table}]]"))
            for field in fields:
                if field in entry:
                    lines.append(f"{field} = {toml_value(entry[field])}")
    return "\n".join(lines) + "\n"


def make_graph(  # noqa: PLR0913, PLR0915, PLR0912  # Graph construction binds nodes, paths and prior identities.
    places: dict[str, Cell],
    access: dict[str, tuple[str, Cell]],
    links: list[dict[str, Any]],
    courses: dict[str, list[Cell]],
    roads: list[dict[str, str]],
    origin: Cell,
    hand_hash: str,
    baseline_hash: str,
    *,
    previous: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Materialize nodes, shared stretches, links and joins from complete courses."""
    previous = previous or {}
    if set(courses) != {link["id"] for link in links} or len(courses) != len(links):
        raise ValueError("link and course IDs differ or repeat")
    for link in links:
        course = courses[link["id"]]
        if not course:
            raise ValueError(f"link {link['id']}: empty course")
        if len(course) > 1 and course[0] == course[-1]:
            raise ValueError(f"link {link['id']}: same node cannot have a nonempty course")
        for end, actual in (("from", course[0]), ("to", course[-1])):
            ref = link[end]
            expected = (
                (access[ref][1] if ref in access else places[ref])
                if isinstance(ref, str)
                else tuple(ref["cell"])
            )
            if actual != expected:
                raise ValueError(f"link {link['id']}: {end} endpoint differs from its course")
    named_land: dict[Cell, tuple[str, str]] = {}
    entries: list[dict[str, Any]] = []
    for place, cell in sorted(places.items()):
        entries.append({"kind": "place", "place": place, "cell": list(cell)})
        if place in access:
            landing = access[place][1]
            entries.append({"kind": "landing", "place": place, "cell": list(landing)})
            key = ("landing", place)
            ground_cell = landing
        else:
            key = ("place", place)
            ground_cell = cell
        if ground_cell in named_land:
            raise ValueError(f"two land nodes occupy {ground_cell}")
        named_land[ground_cell] = key
    lines, link_paths = split_courses(courses, set(named_land))
    endpoints = {cell for line in lines for cell in (line[0], line[-1])}
    for cell in sorted(endpoints - set(named_land)):
        entries.append({"kind": "junction", "cell": list(cell)})

    def node_key(entry: dict[str, Any]) -> tuple[Any, ...]:
        return (entry["kind"], entry.get("place", ""), tuple(entry["cell"]))

    old_nodes = {node_key(node): node["id"] for node in previous.get("node", [])}
    node_ids, next_node = allocate_ids(
        [node_key(entry) for entry in entries],
        old_nodes,
        previous.get("next_node_id", 1),
        "next_node_id",
    )
    for entry in entries:
        entry["id"] = node_ids[node_key(entry)]
    by_place = {
        (entry["kind"], entry.get("place")): entry["id"] for entry in entries if "place" in entry
    }
    ground_nodes = {cell: by_place[key] for cell, key in named_land.items()}
    ground_nodes.update(
        {tuple(entry["cell"]): entry["id"] for entry in entries if entry["kind"] == "junction"}
    )
    old_node_by_id = {node["id"]: node for node in previous.get("node", [])}

    def stretch_key(entry: dict[str, Any]) -> tuple[Any, ...]:
        cells = tuple(tuple(cell) for cell in entry["cells"])
        if entry["tidal"]:
            return ("tidal", old_node_by_id[entry["to"]]["place"], cells)
        if cells <= cells[::-1]:
            return ("land", cells, entry["from"], entry["to"])
        return ("land", cells[::-1], entry["to"], entry["from"])

    old_stretches = {stretch_key(stretch): stretch["id"] for stretch in previous.get("stretch", [])}
    stretch_entries: list[dict[str, Any]] = []
    stretch_keys: list[tuple[Any, ...]] = []
    users: dict[int, list[tuple[str, int]]] = {i: [] for i in range(len(lines))}
    for link in links:
        for index, _ in link_paths[link["id"]]:
            users[index].append((link["category"], link["level"]))
    for index, line in enumerate(lines):
        category, level = starting_state(users[index])
        stretch_keys.append(("land", line, ground_nodes[line[0]], ground_nodes[line[-1]]))
        stretch_entries.append(
            {
                "from": ground_nodes[line[0]],
                "to": ground_nodes[line[-1]],
                "cells": [list(c) for c in line],
                "length_m": ground_length(list(line), origin),
                "category": category,
                "level": level,
                "tidal": False,
            }
        )
    for place, (quality, landing) in sorted(access.items()):
        if quality != "offshore_at_high_tide":
            continue
        tidal_line = [landing] if landing == places[place] else [landing, places[place]]
        stretch_keys.append(("tidal", place, tuple(tidal_line)))
        stretch_entries.append(
            {
                "from": by_place[("landing", place)],
                "to": by_place[("place", place)],
                "cells": [list(c) for c in tidal_line],
                "length_m": ground_length(tidal_line, origin),
                "category": "path",
                "level": 0,
                "tidal": True,
            }
        )
    ids, next_stretch = allocate_ids(
        stretch_keys, old_stretches, previous.get("next_stretch_id", 1), "next_stretch_id"
    )
    for key, entry in zip(stretch_keys, stretch_entries, strict=True):
        entry["id"] = ids[key]
    graph_links = []
    joins = []
    links_by_id = {item["id"]: item for item in links}
    stretch_by_id = {entry["id"]: entry for entry in stretch_entries}
    for link in links:
        name = link["id"]
        course = courses[name]
        entry = {
            "id": name,
            "from_node": ground_nodes[course[0]],
            "to_node": ground_nodes[course[-1]],
            "stretches": [
                [
                    ids[("land", lines[i], ground_nodes[lines[i][0]], ground_nodes[lines[i][-1]])],
                    direction,
                ]
                for i, direction in link_paths[name]
            ],
            "record": link["record"],
        }
        if "road" in link:
            entry["road"] = link["road"]
        graph_links.append(entry)
    graph_by_id = {entry["id"]: entry for entry in graph_links}
    for link in links:
        for end in ("from", "to"):
            target = link[end]
            if not isinstance(target, dict):
                continue
            parent = target["parent"]
            if parent not in links_by_id:
                raise ValueError(f"link {link['id']}: unknown parent {parent}")
            node = ground_nodes[tuple(target["cell"])]
            parent_link = graph_by_id[parent]
            current = parent_link["from_node"]
            distance = 0
            for stretch_id, direction in parent_link["stretches"]:
                if current == node:
                    break
                stretch = stretch_by_id[stretch_id]
                distance += stretch["length_m"]
                current = stretch["to"] if direction == "forward" else stretch["from"]
            if current != node:
                raise ValueError(f"link {link['id']}: join absent from parent {parent}")
            joins.append(
                {
                    "link": link["id"],
                    "end": end,
                    "parent": parent,
                    "node": node,
                    "along_m": distance,
                }
            )
    return {
        "format": 1,
        "hand_list_sha256": hand_hash,
        "baseline_sha256": baseline_hash,
        "next_node_id": next_node,
        "next_stretch_id": next_stretch,
        "node": entries,
        "stretch": stretch_entries,
        "link": graph_links,
        "join": joins,
        "road": [
            {**road, "links": [link["id"] for link in links if link.get("road") == road["id"]]}
            for road in roads
        ],
        "access": [
            {"place": place, "quality": quality, "landing": by_place[("landing", place)]}
            for place, (quality, _) in sorted(access.items())
        ],
    }


def resolve_links(
    data: dict[str, Any], locations: dict[str, Cell], origin: Cell
) -> list[dict[str, Any]]:
    """Resolve land-side ends, ordered waypoints and declared parent joins."""
    landings = {item["place"]: tuple(item["cell"]) for item in data.get("landing", [])}

    def resolve(ref: Any) -> Cell:  # noqa: ANN401  # Hand-list ends have tagged string and table forms.
        if isinstance(ref, str):
            return landings.get(ref, locations[ref])
        if "parent" in ref:
            return tuple(ref["cell"])
        return project_cell(ref["lat"], ref["lon"], origin)

    result = []
    for link in data.get("link", []):
        refs = [link["from"], *link.get("via", []), link["to"]]
        joins = [
            (ref["parent"], resolve(ref))
            for ref in (link["from"], link["to"])
            if isinstance(ref, dict)
        ]
        join_ends = [
            (end, ref["parent"], resolve(ref))
            for end in ("from", "to")
            if isinstance((ref := link[end]), dict)
        ]
        result.append(
            {
                "id": link["id"],
                "points": [resolve(ref) for ref in refs],
                "joins": joins,
                "join_ends": join_ends,
            }
        )
    return result


def read_locations(path: Path, origin: Cell) -> dict[str, Cell]:
    """Project each scenario location once, retaining its scenario ID."""
    locations: dict[str, Cell] = {}
    for item in tomllib.loads(path.read_text(encoding="utf-8"))["location"]:
        name = item["id"]
        if name in locations:
            raise ValueError(f"location {name}: repeated id")
        try:
            locations[name] = project_cell(item["lat"], item["lon"], origin)
        except (ValueError, TypeError, OverflowError) as error:
            raise ValueError(f"location {name}: invalid coordinates: {error}") from error
    return locations


def import_seed(
    links: list[dict[str, Any]],
    seed: dict[str, list[Cell]],
    land: Land,
    *,
    approved_points: dict[str, list[Cell]] | None = None,
) -> tuple[dict[str, dict[str, Any]], list[dict[str, Any]]]:
    """Make the approved baseline, completing only seed endpoints beside parents."""
    if set(seed) != {link["id"] for link in links}:
        raise ValueError("seed and hand-list link IDs differ")
    approved_points = approved_points or {}
    baseline: dict[str, dict[str, Any]] = {}
    completions: list[dict[str, Any]] = []
    for link in links:
        name = link["id"]
        course = list(seed[name])
        joins = link.get(
            "join_ends", [("to", parent, cell) for parent, cell in link.get("joins", [])]
        )
        points = list(approved_points.get(name, link["points"]))
        for end, parent, _ in joins:
            if parent not in baseline:
                raise ValueError(f"link {name}: unknown or later seed parent {parent}")
            reverse = end == "from"
            work = course[::-1] if reverse else course
            original = work[-1]
            try:
                work = complete_join(land, baseline[parent]["course"], work)
            except ValueError as error:
                raise ValueError(f"link {name}: {error}") from error
            if work[-1] != original:
                completions.append({"link": name, "from": original, "added": work[-1]})
            course = work[::-1] if reverse else work
            points[0 if reverse else -1] = work[-1]
            if len(course) == 1 and original != work[-1]:
                points[0] = points[-1] = work[-1]
        if not course or any(
            (abs(b[0] - a[0]), abs(b[1] - a[1])) not in _DISTANCE for a, b in pairwise(course)
        ):
            raise ValueError(f"link {name}: invalid approved course geometry")
        baseline[name] = {
            "course": course,
            "points": points,
            "joins": [
                {"end": end, "parent": parent, "cell": points[0 if end == "from" else -1]}
                for end, parent, _ in joins
            ],
            "record": "approved as drawn (r20 and r21)",
        }
    return baseline, completions


def seed_points(
    hand_links: list[dict[str, Any]],
    resolved: list[dict[str, Any]],
    seed_links: dict[str, dict[str, Any]],
) -> dict[str, list[Cell]]:
    """Keep the places and pins the approved seed was drawn through, excluding later pins."""
    result = {}
    for hand, route in zip(hand_links, resolved, strict=True):
        name = hand["id"]
        if route["id"] != name:
            raise ValueError("hand list and resolved links differ in order")
        approved = {tuple(cell) for cell in seed_links[name].get("pins", [])}
        points: list[Cell] = route["points"]
        selected = [points[0]]
        for item, cell in zip(hand.get("via", []), points[1:-1], strict=True):
            if isinstance(item, str) or cell in approved:
                selected.append(cell)
        result[name] = [*selected, points[-1]]
    return result


class RiverIndex:
    """Spatial index of projected river segments and interpolated widths."""

    def __init__(self, stretches: list[dict[str, Any]], origin: Cell) -> None:
        self.segments: list[tuple[Any, ...]] = []
        self.bins: dict[Cell, list[int]] = {}
        for stretch in stretches:
            points = [project_point(lat, lon, origin) for lat, lon in stretch["points"]]
            lengths = [
                math.isqrt((b[0] - a[0]) ** 2 + (b[1] - a[1]) ** 2) for a, b in pairwise(points)
            ]
            total = sum(lengths)
            before = 0
            for (a, b), length in zip(pairwise(points), lengths, strict=True):
                if length:
                    index = len(self.segments)
                    self.segments.append(
                        (
                            a,
                            b,
                            stretch["river"],
                            before,
                            length,
                            total,
                            Fraction(str(stretch["width_m"][0])),
                            Fraction(str(stretch["width_m"][1])),
                            stretch.get("id", stretch["river"]),
                        )
                    )
                    x0, x1 = sorted((a[0] // 1_000_000, b[0] // 1_000_000))
                    y0, y1 = sorted((a[1] // 1_000_000, b[1] // 1_000_000))
                    for x in range(x0, x1 + 1):
                        for y in range(y0, y1 + 1):
                            self.bins.setdefault((x, y), []).append(index)
                before += length

    def crossings(self, start: Cell, end: Cell) -> list[tuple[str, Fraction, Fraction]]:
        """Find distinct intersections in order along a road step."""
        return sorted(self.scan(start, end), key=lambda item: (item[1], item[0], item[2]))

    def scan(
        self, start: Cell, end: Cell
    ) -> dict[tuple[str, Fraction, Fraction], tuple[str, Fraction]]:
        """Each distinct intersection with the surveyed stretch and position it was met at."""
        a = (start[0] * 1_000_000 + 500_000, start[1] * 1_000_000 + 500_000)
        b = (end[0] * 1_000_000 + 500_000, end[1] * 1_000_000 + 500_000)
        road = (b[0] - a[0], b[1] - a[1])

        def cross(left: Cell, right: Cell) -> int:
            return left[0] * right[1] - left[1] * right[0]

        indices: set[int] = set()
        for x in range(min(start[0], end[0]), max(start[0], end[0]) + 1):
            for y in range(min(start[1], end[1]), max(start[1], end[1]) + 1):
                indices.update(self.bins.get((x, y), ()))
        found: dict[tuple[str, Fraction, Fraction], tuple[str, Fraction]] = {}
        for index in indices:
            p, q, river, before, length, total, w0, w1, stretch = self.segments[index]
            direction = (q[0] - p[0], q[1] - p[1])
            offset = (p[0] - a[0], p[1] - a[1])
            divisor = cross(road, direction)
            if not divisor:
                continue
            t = Fraction(cross(offset, direction), divisor)
            u = Fraction(cross(offset, road), divisor)
            if 0 <= t <= 1 and 0 <= u <= 1:
                width = w0 + (w1 - w0) * (before + u * length) / total
                place = (stretch, before + u * length)
                key = (river, t, width)
                if key not in found or place < found[key]:
                    found[key] = place
        return found
