"""Markdown reports for the travel network and its water graph."""

import json
import math
from fractions import Fraction
from itertools import pairwise
from typing import Any

from .crossings import _CROSSING_MATCH_CELLS, group_river_hits, nonconnecting_crossings
from .geometry import Cell, ground_length
from .graph import RiverIndex
from .water_geometry import _Sets


def network_report(  # noqa: PLR0913, PLR0915, PLR0912  # A report brings together graph and crossing evidence.
    graph: dict[str, Any],
    links: list[dict[str, Any]],
    completions: list[dict[str, Any]],
    river_index: RiverIndex,
    origin: Cell,
    *,
    proposed: bool = False,
    course_graph: dict[str, Any] | None = None,
    crossing_entries: list[dict[str, Any]] | None = None,
    crossing_hits: dict[int, list[dict[str, Any]]] | None = None,
    water: dict[str, Any] | None = None,
) -> str:
    """Report pieces, joins, shared state, geometry and river crossings of a graph."""
    nodes = {node["id"]: node for node in graph["node"]}
    accesses = {item["place"]: item for item in graph.get("access", [])}
    adjacency: dict[int, set[int]] = {i: set() for i in nodes}
    for stretch in graph["stretch"]:
        if not stretch["tidal"] and all(c["kind"] == "ford" for c in stretch.get("crossings", [])):
            adjacency[stretch["from"]].add(stretch["to"])
            adjacency[stretch["to"]].add(stretch["from"])
    eligible = {
        i
        for i, node in nodes.items()
        if node["kind"] != "place" or node.get("place") not in accesses
    }
    lines = ["# " + ("Proposed travel network" if proposed else "Travel network"), "", "## Places"]
    for node in sorted(
        (n for n in nodes.values() if n["kind"] == "place"), key=lambda n: n["place"]
    ):
        name = node["place"]
        suffix = (
            f"; {accesses[name]['quality']}, landing {accesses[name]['landing']}"
            if name in accesses
            else ""
        )
        lines.append(f"- {name}: node {node['id']}{suffix}")
    lines.extend(("", "## Pieces of land"))
    pending = set(eligible)
    components = []
    while pending:
        start = min(pending)
        component = {start}
        stack = [start]
        pending.remove(start)
        while stack:
            for other in sorted(adjacency[stack.pop()] & pending):
                pending.remove(other)
                component.add(other)
                stack.append(other)
        components.append(component)
        names = sorted(nodes[i]["place"] for i in component if "place" in nodes[i])
        lines.append(f"- {len(component)} nodes: {', '.join(names) if names else '(no places)'}")
    largest = max(components, key=len, default=set())
    unreachable = sorted(
        nodes[i]["place"] for i in eligible - largest if nodes[i]["kind"] == "place"
    )
    lines.extend(
        ("", "## Places outside the largest land piece", *(f"- {name}" for name in unreachable))
    )
    if not unreachable:
        lines.append("- none")
    lines.extend(("", "## Joins"))
    for join in sorted(graph.get("join", []), key=lambda j: (j["link"], j["end"])):
        lines.append(
            f"- {join['link']} {join['end']} on {join['parent']}: node {join['node']}, {join['along_m']} m"
        )
    lines.extend(("", "## Seed completions"))
    try:
        metadata = [json.loads(link["record"]) for link in graph["link"]]
        if all("starting_state" in item for item in metadata):
            completions = sorted(
                (item["seed_completion"] for item in metadata if "seed_completion" in item),
                key=lambda item: item["link"],
            )
    except (json.JSONDecodeError, TypeError):
        pass
    for completion in completions:
        suffix = " (superseded join)" if completion.get("superseded") else ""
        lines.append(
            f"- {completion['link']}: {completion['from']} to {completion['added']}{suffix}"
        )
    lines.extend(
        (
            "",
            "## Totals",
            f"- {len(graph['link'])} links, {len(graph['stretch'])} stretches, {len(nodes)} nodes",
        )
    )
    totals: dict[tuple[str, int], int] = {}
    for stretch in graph["stretch"]:
        key = (stretch["category"], stretch["level"])
        totals[key] = totals.get(key, 0) + stretch["length_m"]
    for (kind, level), metres in sorted(totals.items()):
        lines.append(f"- {kind} level {level}: {metres / 1000:.3f} km")
    states = {link["id"]: (link["category"], link["level"]) for link in links}
    for link in graph["link"]:
        try:
            state = json.loads(link["record"]).get("starting_state")
        except (json.JSONDecodeError, AttributeError):
            state = None
        if state is not None:
            states[link["id"]] = tuple(state)
    used: dict[int, set[tuple[str, int]]] = {}
    for link in graph["link"]:
        for sid, _direction in link["stretches"]:
            used.setdefault(sid, set()).add(states[link["id"]])
    conflicts = sorted(sid for sid, values in used.items() if len(values) > 1)
    lines.append(f"- Starting-state disagreements: {', '.join(map(str, conflicts)) or 'none'}")
    lines.extend(("", "## Lines crossing without a shared cell"))
    crossings = nonconnecting_crossings(graph["stretch"])
    for a, b, x, y in crossings:
        lines.append(f"- stretches {a} and {b}: ({float(x):.3f}, {float(y):.3f})")
    lines.extend(("", "## Wide crossings"))
    for stretch in sorted(graph["stretch"], key=lambda item: item["id"]):
        if not stretch.get("crossings"):
            continue
        hits = (crossing_hits or {})[stretch["id"]]
        for crossing, hit in zip(stretch["crossings"], hits, strict=True):
            x, y = hit["point"]
            cell = (math.floor(x + Fraction(1, 2)), math.floor(y + Fraction(1, 2)))
            entry = next(
                entry
                for entry in crossing_entries or []
                if entry["river"] == crossing["river"]
                and max(abs(entry["at"][0] - cell[0]), abs(entry["at"][1] - cell[1]))
                <= _CROSSING_MATCH_CELLS
            )
            lines.append(
                f"- stretch {stretch['id']}: {crossing['river']}, {crossing['width_tenths_m'] / 10:.1f} m, {crossing['kind']}; {entry['note']}"
            )
    lines.extend(("", "## Touches"))
    for stretch in (course_graph or graph)["stretch"]:
        if stretch["tidal"]:
            continue
        cells = [tuple(c) for c in stretch["cells"]]
        _, touches = group_river_hits(cells, river_index, origin)
        for hit in touches:
            step = cells[hit["first_step"] : hit["first_step"] + 2]
            containing = next(
                (
                    item
                    for item in graph["stretch"]
                    if any([tuple(a), tuple(b)] == step for a, b in pairwise(item["cells"]))
                ),
                stretch,
            )
            offset = cells.index(tuple(containing["cells"][0]))
            before = sum(ground_length([a, b], origin) for a, b in pairwise(cells[: offset + 1]))
            lines.append(
                f"- stretch {containing['id']}, {round(hit['distance'] - before)} m: {hit['river']}, {float(hit['width']):.1f} m"
            )
    lines.extend(("", "## Wades"))
    wade_count = sum(len(stretch.get("wades", [])) for stretch in graph["stretch"])
    lines.append(f"- {wade_count} wades")
    for stretch in graph["stretch"]:
        for hit in stretch.get("wades", []):
            lines.append(
                f"- stretch {stretch['id']}, {hit['along_m']} m: {hit['river']}, {hit['width_tenths_m'] / 10:.1f} m"
            )
    if water is not None:
        lines.extend(water_report(graph, water))
    return "\n".join(lines) + "\n"


def water_report(graph: dict[str, Any], water: dict[str, Any]) -> list[str]:  # noqa: PLR0912, PLR0915
    """The report's water: bodies, landings, crossings by boat, straits, marks and gaps."""
    nodes = {item["id"]: item for item in graph["node"]}
    classes, names = water["classes"], water["names"]
    stored = {item["id"]: item for item in graph["landing"]}

    def label(node_id: int) -> str:
        node = nodes[node_id]
        return f"{node.get('place', '')} {node['kind']} node {node_id}".strip()

    lines = ["", "## Water classes"]
    for item, body in zip(classes, water["bodies"], strict=True):
        lines.append(
            f"- {item['id']}: reach {item['reach_m']} m, "
            f"{'sea-going' if item['sea_going'] else 'not sea-going'}, {body['count']} bodies"
        )
    if not classes:
        lines.append("- none")
    lines.extend(("", "## Bodies of water"))
    for item, body in zip(classes, water["bodies"], strict=True):
        for number, (cells, joints) in enumerate(body["sizes"]):
            lines.append(f"- {item['id']} body {number}: {cells} cells, {joints} joints")
    lines.extend(("", "## Landings"))
    by_node: dict[int, list[dict[str, Any]]] = {}
    for entry in sorted(graph["landing"], key=lambda e: e["id"]):
        by_node.setdefault(entry["node"], []).append(entry)
    for node_id in sorted(by_node):
        for entry in by_node[node_id]:
            if "crossing" in entry:
                contact = (
                    f"crossing stretch {entry['crossing']} {entry['end']} end, {entry['bank']} bank"
                )
            elif "survey" in entry:
                contact = f"river {entry['survey']} run {entry['run']}, {entry['bank']} bank"
            else:
                contact = f"open cell {tuple(entry['cell'])}"
            bodies = ", ".join(
                f"{n} {'none' if b < 0 else b}" for n, b in zip(names, entry["bodies"], strict=True)
            )
            lines.append(
                f"- {label(node_id)}: landing {entry['id']}, {contact}, shore {tuple(entry['shore'])}, "
                f"approach {entry['approach_m']} m; {bodies}"
            )
    lines.extend(("", "## Places without a landing"))
    strait_places = {item["place"] for item in graph["strait"]}
    missing = []
    for node in sorted(nodes.values(), key=lambda n: (n["kind"], n.get("place", ""), n["id"])):
        if node["kind"] == "place" and node["id"] not in by_node:
            missing.append(node)
    for node in missing:
        why = "a strait only" if node["place"] in strait_places else "no usable water reached"
        lines.append(f"- {node['place']}: {why}")
    if not missing:
        lines.append("- none")
    lines.extend(("", "## Shores refused"))
    for item in sorted(water["refused"], key=lambda r: (r["node"], r["shore"], r["reason"])):
        lines.append(f"- {label(item['node'])}: shore {tuple(item['shore'])}, {item['reason']}")
    if not water["refused"]:
        lines.append("- none")
    lines.extend(("", "## Crossing stretches by boat"))
    for stretch in sorted(graph["stretch"], key=lambda s: s["id"]):
        if not stretch.get("crossings"):
            continue
        ends = [stretch.get("landing_from"), stretch.get("landing_to")]
        verdicts = []
        for number, name in enumerate(names):
            bodies = [stored[e]["bodies"][number] if e is not None else -1 for e in ends]
            ok = bodies[0] >= 0 and bodies[0] == bodies[1]
            verdicts.append(f"{name} {'crosses' if ok else 'cannot cross'}")
        shown = ", ".join("none" if e is None else str(e) for e in ends)
        lines.append(f"- stretch {stretch['id']}: landings {shown}; {'; '.join(verdicts)}")
    lines.extend(("", "## Straits"))
    for item in graph["strait"]:
        lines.append(
            f"- {item['place']}: {item['length_m']} m, {label(item['from'])} to {label(item['to'])}; "
            f"{', '.join(item['classes']) or 'no class'}"
        )
    if not graph["strait"]:
        lines.append("- none")
    lines.extend(("", "## Sea-going marks"))
    lines.extend([f"- {item['place']}" for item in graph["mark"]] or ["- none"])
    lines.extend(("", "## Roads beside usable water with no node"))
    lines.extend(
        [f"- stretch {item['stretch']}: cell {item['cell']}" for item in water["roadside"]]
        or ["- none"]
    )
    lines.extend(("", "## Places joined by land and water"))
    lines.extend(joined_places(graph, water, nodes))
    return lines


def joined_places(graph: dict[str, Any], water: dict[str, Any], nodes: dict[int, Any]) -> list[str]:
    """For each class, the place nodes that land and water together join to the largest land piece."""
    # The sets are indexed by the node's place in the order of the stable ids, not by the id: a legal id may be as large as
    # the loader's u64 allows, and the connectivity here is bounded by the number of nodes.
    order = {node_id: number for number, node_id in enumerate(sorted(nodes))}
    sets = _Sets(len(order))
    land = _Sets(len(order))
    for stretch in graph["stretch"]:
        if all(c["kind"] == "ford" for c in stretch.get("crossings", [])):
            sets.union(order[stretch["from"]], order[stretch["to"]])
            land.union(order[stretch["from"]], order[stretch["to"]])
    accesses = {item["place"] for item in graph.get("access", [])}
    eligible = [
        i for i, n in nodes.items() if n["kind"] != "place" or n.get("place") not in accesses
    ]
    sizes: dict[int, int] = {}
    for i in eligible:
        sizes[land.find(order[i])] = sizes.get(land.find(order[i]), 0) + 1
    largest = max(sizes, key=lambda r: (sizes[r], -r), default=None)
    result = []
    for number, name in enumerate(water["names"]):
        joined = _Sets(len(sets.parent))
        joined.parent = list(sets.parent)
        members: dict[int, int] = {}
        for entry in graph["landing"]:
            body = entry["bodies"][number]
            if body < 0:
                continue
            if body in members:
                joined.union(order[members[body]], order[entry["node"]])
            else:
                members[body] = entry["node"]
        for strait in graph["strait"]:
            if name in strait["classes"]:
                joined.union(order[strait["from"]], order[strait["to"]])
        root = None if largest is None else joined.find(largest)
        places = sorted(n["place"] for n in nodes.values() if n["kind"] == "place")
        inside = [
            n["place"]
            for n in nodes.values()
            if n["kind"] == "place" and joined.find(order[n["id"]]) == root
        ]
        result.append(f"- {name}: {len(inside)} of {len(places)} places")
        result.append(f"  - joined: {', '.join(sorted(inside)) or 'none'}")
        outside = sorted(set(places) - set(inside))
        result.append(f"  - not joined: {', '.join(outside) or 'none'}")
    return result or ["- none"]
