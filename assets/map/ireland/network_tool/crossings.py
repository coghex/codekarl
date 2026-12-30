"""River hit grouping, crossing matching, and stretch cutting."""

import math
from collections.abc import Callable
from fractions import Fraction
from functools import lru_cache
from itertools import pairwise
from typing import Any

from .geometry import _MIN_RIVER_WIDTH_M, Cell, ground_length, next_counter
from .graph import RiverIndex

_ROADS_FORMAT = 4

_CUT_FORMATS = (2, 3, 4)

_HIT_GROUP_DISTANCE_M = 500

_CROSSING_MATCH_CELLS = 3


def group_river_hits(
    cells: list[Cell], index: RiverIndex, origin: Cell
) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    """Group distinct hits per river, preserving their step and distance along the line."""
    hits: dict[tuple[str, Fraction], dict[str, Any]] = {}
    before = 0
    for step, (start, end) in enumerate(pairwise(cells)):
        length = ground_length([start, end], origin)
        for river, t, width in index.crossings(start, end):
            distance = Fraction(before) + t * length
            key = (river, distance)
            if key in hits:
                hits[key]["width"] = max(hits[key]["width"], width)
            else:
                hits[key] = {
                    "river": river,
                    "distance": distance,
                    "width": width,
                    "step": max(0, step - 1) if t == 0 else step,
                    "t": t,
                    "point": (
                        Fraction(start[0]) + t * (end[0] - start[0]),
                        Fraction(start[1]) + t * (end[1] - start[1]),
                    ),
                }
        before += length
    by_river: dict[str, list[dict[str, Any]]] = {}
    for hit in hits.values():
        by_river.setdefault(hit["river"], []).append(hit)
    crossings, touches = [], []
    for hits_for_river in by_river.values():
        river_hits = hits_for_river.copy()
        river_hits.sort(key=lambda hit: hit["distance"])
        while river_hits:
            first = river_hits[0]["distance"]
            count = next(
                (
                    i
                    for i, hit in enumerate(river_hits)
                    if hit["distance"] - first >= _HIT_GROUP_DISTANCE_M
                ),
                len(river_hits),
            )
            group, river_hits = river_hits[:count], river_hits[count:]
            item = {
                "river": group[0]["river"],
                "distance": first,
                "width": max(hit["width"] for hit in group),
                "first_step": group[0]["step"],
                "last_step": group[-1]["step"],
                "t": group[0]["t"],
                "point": group[0]["point"],
                "members": group,
            }
            (crossings if count % 2 else touches).append(item)

    def key(hit: dict[str, Any]) -> tuple[Any, Any]:
        return hit["distance"], hit["river"]

    return sorted(crossings, key=key), sorted(touches, key=key)


def match_crossings(
    crossings: list[dict[str, Any]], entries: list[dict[str, Any]], rivers: set[str]
) -> list[str]:
    """Require a unique, reciprocal hand-list match for every wide crossing."""
    matches: list[list[int]] = []
    for number, entry in enumerate(entries):
        if entry["river"] not in rivers:
            raise ValueError(f"crossing entry {number}: unknown river {entry['river']}")
        if entry["kind"] not in {"ford", "none"}:
            raise ValueError(f"crossing entry {number}: invalid kind {entry['kind']}")
        at = entry["at"]
        found = [
            i
            for i, hit in enumerate(crossings)
            if hit["river"] == entry["river"]
            and max(abs(at[0] - hit["cell"][0]), abs(at[1] - hit["cell"][1]))
            <= _CROSSING_MATCH_CELLS
        ]
        if not found:
            raise ValueError(f"crossing entry {number}: no wide crossing: {entry}")
        if len(found) > 1:
            raise ValueError(
                f"crossing entry {number}: two crossings: {[crossings[i] for i in found]}"
            )
        matches.append(found)
    result = []
    for i, hit in enumerate(crossings):
        found = [j for j, match in enumerate(matches) if i in match]
        if not found:
            raise ValueError(f"wide crossing has no entry: {hit}")
        if len(found) > 1:
            raise ValueError(f"wide crossing has two entries: {[entries[j] for j in found]}")
        result.append(entries[found[0]]["kind"])
    return result


def uncut_previous(previous: dict[str, Any]) -> dict[str, Any]:
    """Recover course stretches from a format-two graph before assigning course IDs."""
    graph = {**previous, "stretch": [dict(s) for s in previous.get("stretch", [])]}
    banks = {node["id"] for node in previous.get("node", []) if node["kind"] == "bank"}
    graph["node"] = [node for node in previous.get("node", []) if node["id"] not in banks]
    for bank in sorted(banks):
        before = [s for s in graph["stretch"] if s["to"] == bank]
        after = [s for s in graph["stretch"] if s["from"] == bank]
        if len(before) != 1 or len(after) != 1:
            raise ValueError(f"bank {bank}: cannot recover course stretch")
        left, right = before[0], after[0]
        combined = {
            **left,
            "to": right["to"],
            "cells": left["cells"] + right["cells"][1:],
            "length_m": left["length_m"] + right["length_m"],
        }
        combined.pop("crossings", None)
        combined.pop("wades", None)
        graph["stretch"].remove(left)
        graph["stretch"].remove(right)
        graph["stretch"].append(combined)
    return graph


def apply_crossings(  # noqa: PLR0912, PLR0913, PLR0915  # Graph cutting handles all crossing boundaries together.
    graph: dict[str, Any],
    index: RiverIndex,
    entries: list[dict[str, Any]],
    origin: Cell,
    rivers: set[str],
    *,
    previous: dict[str, Any] | None = None,
) -> dict[int, list[dict[str, Any]]]:
    """Cut spans and return their assigned hits for the report."""
    nodes = {tuple(node["cell"]): node for node in graph["node"] if node["kind"] != "bank"}
    previous = previous or {}
    old_banks = {
        tuple(node["cell"]): node["id"]
        for node in previous.get("node", [])
        if node["kind"] == "bank"
    }
    old_pieces = {
        tuple(tuple(cell) for cell in stretch["cells"]): stretch["id"]
        for stretch in previous.get("stretch", [])
        if not stretch["tidal"]
    }
    stretches = graph["stretch"]
    wide: list[dict[str, Any]] = []
    per_stretch: dict[int, list[dict[str, Any]]] = {}
    for stretch in stretches:
        if stretch["tidal"]:
            continue
        cells = [tuple(cell) for cell in stretch["cells"]]
        for start, end in pairwise(cells):
            for river, t, width in index.crossings(start, end):
                cell = start if t == 0 else end if t == 1 else None
                if cell in nodes:
                    node = nodes[cell]
                    incident = [s["id"] for s in stretches if node["id"] in (s["from"], s["to"])]
                    raise ValueError(
                        f"river {river} width {float(width):.1f} at node {node['id']} cell {cell}, stretches {incident}"
                    )
        crossings, _touches = group_river_hits(cells, index, origin)
        per_stretch[stretch["id"]] = crossings
        for crossing in crossings:
            if crossing["width"] >= _MIN_RIVER_WIDTH_M:
                x, y = crossing["point"]
                crossing.update(
                    stretch=stretch["id"],
                    cell=(math.floor(x + Fraction(1, 2)), math.floor(y + Fraction(1, 2))),
                )
                wide.append(crossing)
    for crossing, kind in zip(wide, match_crossings(wide, entries, rivers), strict=True):
        crossing["kind"] = kind
    replacements: dict[int, list[int]] = {}
    output = []
    report_hits: dict[int, list[dict[str, Any]]] = {}
    for stretch in stretches:
        crossings = per_stretch.get(stretch["id"], [])
        spans: list[tuple[int, int, list[dict[str, Any]]]] = []
        for hit in (hit for hit in crossings if "kind" in hit):
            start, end = hit["first_step"], hit["last_step"] + 1
            if spans and start < spans[-1][1]:
                old_start, old_end, members = spans[-1]
                spans[-1] = (old_start, max(old_end, end), [*members, hit])
            else:
                spans.append((start, end, [hit]))
        cells = stretch["cells"]

        def wades(
            start: int,
            end: int,
            cells: list[list[int]] = cells,
            crossings: list[dict[str, Any]] = crossings,
        ) -> list[dict[str, Any]]:
            result = []
            for hit in crossings:
                step = hit["first_step"]
                if "kind" in hit or not start <= step < end:
                    continue
                a, b = tuple(cells[step]), tuple(cells[step + 1])
                axis = 0 if a[0] != b[0] else 1
                fraction = (hit["point"][axis] - a[axis]) / (b[axis] - a[axis])
                before = ground_length([tuple(c) for c in cells[start : step + 1]], origin)
                distance = round(before + fraction * ground_length([a, b], origin))
                length = ground_length([tuple(c) for c in cells[start : end + 1]], origin)
                result.append(
                    {
                        "river": hit["river"],
                        "width_tenths_m": min(199, round(hit["width"] * 10)),
                        "along_m": min(distance, length),
                    }
                )
            return result

        if not spans:
            stretch["wades"] = wades(0, len(cells) - 1)
            output.append(stretch)
            replacements[stretch["id"]] = [stretch["id"]]
            continue
        boundaries = sorted(
            {0, len(cells) - 1, *(n for start, end, _ in spans for n in (start, end))}
        )
        pieces = []
        for start, end in pairwise(boundaries):

            def node_at(
                offset: int, cells: list[list[int]] = cells, stretch: dict[str, Any] = stretch
            ) -> int:
                if offset == 0:
                    return stretch["from"]
                if offset == len(cells) - 1:
                    return stretch["to"]
                cell = tuple(cells[offset])
                if cell not in nodes:
                    node_id = old_banks.get(cell)
                    if node_id is None:
                        node_id = graph["next_node_id"]
                        graph["next_node_id"] = next_counter("next_node_id", node_id)
                    node = {"id": node_id, "kind": "bank", "cell": list(cell)}
                    graph["node"].append(node)
                    nodes[cell] = node
                return nodes[cell]["id"]

            sid = (
                stretch["id"]
                if start == 0
                else old_pieces.get(tuple(tuple(cell) for cell in cells[start : end + 1]))
            )
            if sid is None:
                sid = graph["next_stretch_id"]
                graph["next_stretch_id"] = next_counter("next_stretch_id", sid)
            part = {
                **stretch,
                "id": sid,
                "from": node_at(start),
                "to": node_at(end),
                "cells": cells[start : end + 1],
                "length_m": ground_length([tuple(c) for c in cells[start : end + 1]], origin),
            }
            part["wades"] = wades(start, end)
            for a, b, members in spans:
                if (start, end) == (a, b):
                    report_hits[sid] = members
                    for member in members:
                        member["span_start"] = start
                    part["crossings"] = [
                        {
                            "river": h["river"],
                            "width_tenths_m": round(h["width"] * 10),
                            "kind": h["kind"],
                        }
                        for h in members
                    ]
            output.append(part)
            pieces.append(sid)
        replacements[stretch["id"]] = pieces
    graph["stretch"] = output
    for link in graph["link"]:
        link["stretches"] = [
            [sid, direction]
            for old, direction in link["stretches"]
            for sid in (
                replacements[old] if direction == "forward" else reversed(replacements[old])
            )
        ]
    stretches_by_id = {stretch["id"]: stretch for stretch in output}
    links_by_id = {link["id"]: link for link in graph["link"]}
    for join in graph.get("join", []):
        parent = links_by_id[join["parent"]]
        current = parent["from_node"]
        distance = 0
        for sid, direction in parent["stretches"]:
            if current == join["node"]:
                break
            stretch = stretches_by_id[sid]
            distance += stretch["length_m"]
            current = stretch["to"] if direction == "forward" else stretch["from"]
        join["along_m"] = distance

    return report_hits


def crossing_cost(index: RiverIndex, base: str, per_m: str) -> Callable[[Cell, Cell], int]:
    """Make the fixed-point mock-up charge for the widest river on a step."""
    fixed = Fraction(base)
    width_cost = Fraction(per_m)
    if fixed < 0 or width_cost < 0:
        raise ValueError("river costs must be nonnegative")

    @lru_cache(maxsize=200_000)
    def cost(start: Cell, end: Cell) -> int:
        crossings = index.crossings(start, end)
        if not crossings:
            return 0
        width = max(item[2] for item in crossings)
        amount = (fixed + width_cost * width) * 2_000_000_000_000
        return (amount.numerator * 2 + amount.denominator) // (2 * amount.denominator)

    return cost


def nonconnecting_crossings(
    stretches: list[dict[str, Any]],
) -> list[tuple[int, int, Fraction, Fraction]]:
    """Find proper crossings between different lines that share no cell at the crossing."""
    bins: dict[Cell, list[int]] = {}
    segments: list[tuple[int, Cell, Cell]] = []
    result: set[tuple[int, int, Fraction, Fraction]] = set()

    def cross(a: Cell, b: Cell) -> int:
        return a[0] * b[1] - a[1] * b[0]

    for stretch in stretches:
        if stretch["tidal"]:
            continue
        sid = stretch["id"]
        for first, second in pairwise(stretch["cells"]):
            a, b = tuple(first), tuple(second)
            candidates: set[int] = set()
            for x in range(min(a[0], b[0]), max(a[0], b[0]) + 1):
                for y in range(min(a[1], b[1]), max(a[1], b[1]) + 1):
                    candidates.update(bins.get((x, y), ()))
            road = (b[0] - a[0], b[1] - a[1])
            for index in candidates:
                other, p, q = segments[index]
                if sid == other or {a, b} & {p, q}:
                    continue
                direction = (q[0] - p[0], q[1] - p[1])
                offset = (p[0] - a[0], p[1] - a[1])
                denominator = cross(road, direction)
                if not denominator:
                    continue
                t, u = (
                    Fraction(cross(offset, direction), denominator),
                    Fraction(cross(offset, road), denominator),
                )
                if 0 <= t <= 1 and 0 <= u <= 1:
                    result.add(
                        (min(sid, other), max(sid, other), a[0] + t * road[0], a[1] + t * road[1])
                    )
            index = len(segments)
            segments.append((sid, a, b))
            for x in range(min(a[0], b[0]), max(a[0], b[0]) + 1):
                for y in range(min(a[1], b[1]), max(a[1], b[1]) + 1):
                    bins.setdefault((x, y), []).append(index)
    return sorted(result)
