"""Water body landings, crossing contacts, straits, and water graph storage."""

import hashlib
from fractions import Fraction
from itertools import pairwise
from typing import Any

from .crossings import _ROADS_FORMAT
from .geometry import Cell, Land, allocate_ids
from .graph import RiverIndex
from .water_geometry import (
    _ACCESS_STEPS,
    _DEFAULT_WATER,
    _MICRO,
    _OPEN_KINDS,
    _PLACE_STEPS,
    _SEA_LAYER,
    _SIDE_BELOW,
    Position,
    RiverLine,
    WaterLine,
    build_river_graph,
    cell_side_um,
    class_cells,
    sea_distance_layer,
    sea_distance_png,
    water_bodies,
)


def _side(
    direction: tuple[Fraction, Fraction],
    origin: tuple[Fraction, Fraction],
    point: tuple[Fraction, Fraction],
) -> str:
    """Which bank of a line facing downstream a point is on; left where it is on the line."""
    cross = direction[0] * (point[1] - origin[1]) - direction[1] * (point[0] - origin[0])
    return "right" if cross > 0 else "left"


def _opposite(side: str) -> str:
    return "left" if side == "right" else "right"


def _nearest_point_on_run(wl: WaterLine, index: int, centre: tuple[Fraction, Fraction]) -> Position:
    """The position on a run of the point nearest a cell's centre, the first when tied."""
    _, start, end = wl.runs[index]
    line = wl.line
    spots = [start]
    spots.extend(position for position in [*line.before, line.total] if start < position < end)
    spots.append(end)
    best: tuple[Fraction, Position] | None = None
    for a, b in pairwise(spots):
        pa, pb = line.point_at(a), line.point_at(b)
        dx, dy = pb[0] - pa[0], pb[1] - pa[1]
        length2 = dx * dx + dy * dy
        t = Fraction(0)
        if length2:
            t = ((centre[0] - pa[0]) * dx + (centre[1] - pa[1]) * dy) / length2
            t = min(Fraction(1), max(Fraction(0), t))
        position = a + (b - a) * t
        px, py = line.point_at(position)
        distance = (px - centre[0]) ** 2 + (py - centre[1]) ** 2
        if best is None or distance < best[0]:
            best = (distance, position)
    assert best is not None
    return best[1]


def run_bank(wl: WaterLine, index: int, shore: Cell) -> str:
    """The bank of a run: the side of the line its shore cell's centre is on, nearest the run."""
    centre = (Fraction(shore[0]) + Fraction(1, 2), Fraction(shore[1]) + Fraction(1, 2))
    position = _nearest_point_on_run(wl, index, centre)
    segment = wl.line.segment_at(position)
    a, b = wl.line.points[segment], wl.line.points[segment + 1]
    return _side((b[0] - a[0], b[1] - a[1]), wl.line.point_at(position), centre)


def land_steps(land: Land, start: Cell, steps: int) -> dict[Cell, int]:
    """Land cells reached from a cell in no more than so many steps over shared edges."""
    found = {start: 0}
    frontier = [start]
    for depth in range(1, steps + 1):
        following = []
        for x, y in frontier:
            for dx, dy in ((0, -1), (-1, 0), (1, 0), (0, 1)):
                cell = (x + dx, y + dy)
                if (
                    cell not in found
                    and 0 <= cell[1] < len(land)
                    and 0 <= cell[0] < len(land[0])
                    and land[cell[1]][cell[0]]
                ):
                    found[cell] = depth
                    following.append(cell)
        frontier = following
    return found


def water_settings(hand: dict[str, Any]) -> dict[str, Any]:
    """The hand list's water: classes, the narrowest river, shore height, strait length, marks."""
    water = {**_DEFAULT_WATER, **hand.get("water", {})}
    return {
        "river_width": Fraction(str(water["river_width_m"])),
        "shore_height": Fraction(str(water["shore_height_m"])),
        "strait_m": water["strait_m"],
        "classes": [dict(item) for item in hand.get("water_class", [])],
        "breaks": [dict(item) for item in hand.get("river_break", [])],
        "marks": {item["place"] for item in hand.get("mark", [])},
    }


def landing_key(entry: dict[str, Any]) -> tuple[Any, ...]:
    """What a landing keeps its id by: never a joint's number, and for a crossing end only its stretch and which end."""
    if "crossing" in entry:
        return ("crossing", entry["crossing"], entry["end"])
    base = (entry["node"], entry.get("bank", ""))
    if "survey" in entry:
        return (*base, "river", entry["survey"], tuple(entry["shore"]), entry["run"])
    return (*base, "open", entry["cell"][0], entry["cell"][1])


def _node_search(node: dict[str, Any], accesses: set[str]) -> tuple[int, bool]:
    """How many steps a node's search takes, and whether it takes any shore."""
    if node["kind"] == "place":
        return (_ACCESS_STEPS if node["place"] in accesses else _PLACE_STEPS), True
    if node["kind"] == "landing":
        return _ACCESS_STEPS, True
    return 0, False


def _reach_at(river: dict[str, Any], stretch: str, position: Position) -> dict[str, Any] | None:
    """The usable reach of a stretch that holds a position, if any."""
    for reach in river["reaches"]:
        if (
            reach["stretch"] == stretch
            and reach["usable"]
            and reach["start"] <= position <= reach["end"]
        ):
            return reach
    return None


def _centre(cell: Cell) -> tuple[Fraction, Fraction]:
    return Fraction(cell[0]) + Fraction(1, 2), Fraction(cell[1]) + Fraction(1, 2)


def _crossing_contact(  # Reads one crossing end's point, joint and bank together.
    stretch: dict[str, Any],
    members: list[dict[str, Any]],
    end: str,
    index: RiverIndex,
    lines: dict[str, WaterLine],
) -> tuple[str, Position, str]:
    """The surveyed stretch, position and bank of a crossing end, from slice 3a's own scan."""
    raw = [hit for item in members for hit in item["members"]]
    pick = min if end == "from" else max
    hit = pick(raw, key=lambda h: (h["distance"], h["river"]))
    cells = [tuple(c) for c in stretch["cells"]]
    offset = members[0]["span_start"]
    local = hit["step"] - offset
    found: tuple[str, Position] | None = None
    step = local
    for candidate in (local, local + 1):
        if not 0 <= candidate < len(cells) - 1:
            continue
        a, b = cells[candidate], cells[candidate + 1]
        for (river, t, _width), place in sorted(index.scan(a, b).items(), key=lambda i: i[1]):
            spot = (a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1]))
            if river == hit["river"] and spot == hit["point"] and found is None:
                found, step = place, candidate
    if found is None:
        raise ValueError(f"crossing stretch {stretch['id']}: no surveyed point for its {end} end")
    name, position = found
    wl = lines[name]
    segment = wl.line.segment_at(position)
    a, b = wl.line.points[segment], wl.line.points[segment + 1]
    direction = (b[0] - a[0], b[1] - a[1])
    here = (hit["point"][0] + Fraction(1, 2), hit["point"][1] + Fraction(1, 2))

    def cross(cell: Cell) -> Fraction:
        spot = _centre(cell)
        return direction[0] * (spot[1] - here[1]) - direction[1] * (spot[0] - here[0])

    before = cells[step::-1] if end == "from" else cells[step + 1 :]
    after = cells[step + 1 :] if end == "from" else cells[step::-1]
    for cell in before:
        if cross(cell):
            return name, position, _side(direction, here, _centre(cell))
    for cell in after:
        if cross(cell):
            return name, position, _opposite(_side(direction, here, _centre(cell)))
    return name, position, "left"


def _roadside(
    graph: dict[str, Any],
    context: dict[str, Any],
    runs_at: dict[Cell, list[tuple[str, int, Position]]],
    usable: list[set[Cell]],
) -> list[dict[str, Any]]:
    """Each road stretch with a cell away from any node that is beside usable water at an allowed shore.

    The cell is a shore as a node's own cell is (rules 11 and 13): not marsh, with an open cell that some class can use sharing
    an edge with it that is not too far below it, or with a run of a river's usable part in it. Nothing can embark there.
    """
    layers = context["layers"]
    kinds, terrain, elevation = layers["kind"], layers["terrain"], layers["elevation"]
    height, width = len(kinds), len(kinds[0])
    limit = water_settings(context["hand"])["shore_height"]
    node_cells = {(item["cell"][0], item["cell"][1]) for item in graph["node"]}

    def embarks(cell: Cell) -> bool:
        if terrain[cell[1]][cell[0]] == "marsh":
            return False
        if runs_at.get(cell):
            return True
        for dx, dy in ((0, -1), (-1, 0), (1, 0), (0, 1)):
            spot = (cell[0] + dx, cell[1] + dy)
            if not (
                0 <= spot[0] < width
                and 0 <= spot[1] < height
                and kinds[spot[1]][spot[0]] in _OPEN_KINDS
                and any(spot in cells for cells in usable)
            ):
                continue
            water = elevation[spot[1]][spot[0]] if kinds[spot[1]][spot[0]] == "lake" else 0
            if elevation[cell[1]][cell[0]] - water <= limit:
                return True
        return False

    beside: list[dict[str, Any]] = []
    for stretch in sorted(graph["stretch"], key=lambda s: s["id"]):
        if stretch["tidal"]:
            continue
        for item in stretch["cells"]:
            cell = (item[0], item[1])
            if cell not in node_cells and embarks(cell):
                beside.append({"stretch": stretch["id"], "cell": cell})
                break
    return beside


def plan_water(  # noqa: PLR0912, PLR0915  # One pass turns the hand list's water into tables.
    graph: dict[str, Any],
    context: dict[str, Any],
    crossing_hits: dict[int, list[dict[str, Any]]],
    previous: dict[str, Any] | None,
) -> dict[str, Any]:
    """Work the water of a network once: the layer, bodies, landings, crossing ends and straits."""
    layers = context["layers"]
    origin, kinds, land = layers["origin"], layers["kind"], layers["land"]
    height, width = len(kinds), len(kinds[0])
    settings = water_settings(context["hand"])
    classes: list[dict[str, Any]] = settings["classes"]
    names = [item["id"] for item in classes]
    layer = sea_distance_layer(kinds, origin)
    png = sea_distance_png(layer)
    usable = class_cells(kinds, layer, classes)
    survey = {r["id"]: r for r in context["rivers"]}
    breaks_by: dict[str, list[dict[str, Any]]] = {}
    for entry in settings["breaks"]:
        if entry["stretch"] not in survey:
            raise ValueError(f"break {entry['name']}: unknown stretch {entry['stretch']}")
        breaks_by.setdefault(entry["stretch"], []).append(entry)
    lines = {
        name: WaterLine(RiverLine(item, origin), settings["river_width"], breaks_by.get(name, []))
        for name, item in survey.items()
    }
    base = build_river_graph(lines, kinds, origin, set())
    first = water_bodies(base, usable, width, height)
    by_stretch: dict[str, list[dict[str, Any]]] = {}
    for reach in base["reaches"]:
        if reach["usable"]:
            by_stretch.setdefault(reach["stretch"], []).append(reach)

    def river_body(stretch: str, position: Position, number: int, side: int = 0) -> int | None:
        for reach in by_stretch.get(stretch, []):
            if reach["start"] <= position <= reach["finish"] and not (
                side == _SIDE_BELOW and reach["finish"] == position
            ):
                return first[number]["joints"].get(reach["from"])
        return None

    runs_at: dict[Cell, list[tuple[str, int, Position]]] = {}
    for name in sorted(lines):
        for number in range(len(lines[name].runs)):
            part = lines[name].run_usable(number)
            if part is not None:
                runs_at.setdefault(lines[name].runs[number][0], []).append((name, number, part[0]))
    nodes = {item["id"]: item for item in graph["node"]}
    accesses = {item["place"]: item for item in graph.get("access", [])}
    marked = settings["marks"]

    def passes(item: dict[str, Any], number: int) -> bool:
        return item["place"] not in marked or classes[number]["sea_going"]

    landings: list[dict[str, Any]] = []
    refused: list[dict[str, Any]] = []
    seen_keys: set[tuple[Any, ...]] = set()

    def add(entry: dict[str, Any], bodies: list[int | None]) -> None:
        key = landing_key(entry)
        if key not in seen_keys:
            seen_keys.add(key)
            landings.append({**entry, "bodies": bodies})

    for node_id in sorted(nodes):
        node = nodes[node_id]
        steps, anywhere = _node_search(node, set(accesses))
        cell = (node["cell"][0], node["cell"][1])
        side_um = cell_side_um(cell[1], origin)
        contacts: list[dict[str, Any]] = []
        for shore, depth in sorted(
            land_steps(land, cell, steps).items(), key=lambda i: (i[1], i[0][1], i[0][0])
        ):
            approach = (depth * side_um + _MICRO // 2) // _MICRO
            reasons: set[str] = set()
            for dx, dy in ((0, -1), (-1, 0), (1, 0), (0, 1)):
                spot = (shore[0] + dx, shore[1] + dy)
                if (
                    0 <= spot[0] < width
                    and 0 <= spot[1] < height
                    and kinds[spot[1]][spot[0]] in _OPEN_KINDS
                    and any(spot in cells for cells in usable)
                ):
                    refusal = None
                    if not anywhere:
                        if layers["terrain"][shore[1]][shore[0]] == "marsh":
                            refusal = "marsh"
                        else:
                            water = (
                                layers["elevation"][spot[1]][spot[0]]
                                if kinds[spot[1]][spot[0]] == "lake"
                                else 0
                            )
                            rise = layers["elevation"][shore[1]][shore[0]] - water
                            if rise > settings["shore_height"]:
                                refusal = f"{rise} m above the water"
                    if refusal:
                        reasons.add(refusal)
                    else:
                        contacts.append(
                            {"type": "open", "cell": spot, "shore": shore, "approach": approach}
                        )
            for name, number, position in runs_at.get(shore, []):
                if not anywhere and layers["terrain"][shore[1]][shore[0]] == "marsh":
                    reasons.add("marsh")
                    continue
                contacts.append(
                    {
                        "type": "river",
                        "stretch": name,
                        "run": number,
                        "position": position,
                        "shore": shore,
                        "approach": approach,
                    }
                )
            refused.extend(
                {"node": node_id, "shore": list(shore), "reason": reason}
                for reason in sorted(reasons)
            )
        place_item = {"place": node.get("place")}
        for number in range(len(classes)):
            if node.get("place") and not passes(place_item, number):
                continue
            best: dict[int, tuple[Any, dict[str, Any]]] = {}
            for contact in contacts:
                if contact["type"] == "open":
                    body = first[number]["cells"].get(contact["cell"])
                    rank = (
                        contact["approach"],
                        0,
                        contact["shore"][1],
                        contact["shore"][0],
                        contact["cell"][1],
                        contact["cell"][0],
                        "",
                        Fraction(0),
                    )
                else:
                    body = river_body(
                        contact["stretch"],
                        contact["position"],
                        number,
                        lines[contact["stretch"]].side_of(contact["run"], contact["position"]),
                    )
                    rank = (
                        contact["approach"],
                        1,
                        contact["shore"][1],
                        contact["shore"][0],
                        0,
                        0,
                        contact["stretch"],
                        contact["position"],
                    )
                if body is not None and (body not in best or rank < best[body][0]):
                    best[body] = (rank, contact)
            for _, contact in best.values():
                entry: dict[str, Any] = {
                    "node": node_id,
                    "shore": list(contact["shore"]),
                    "approach_m": contact["approach"],
                }
                if contact["type"] == "open":
                    entry["cell"] = list(contact["cell"])
                    bodies = [
                        first[n]["cells"].get(contact["cell"])
                        if passes(place_item, n) or not node.get("place")
                        else None
                        for n in range(len(classes))
                    ]
                else:
                    wl = lines[contact["stretch"]]
                    entry["bank"] = run_bank(wl, contact["run"], contact["shore"])
                    entry["survey"] = contact["stretch"]
                    entry["run"] = wl.run_index[contact["run"]]
                    entry["_position"] = contact["position"]
                    entry["_side"] = wl.side_of(contact["run"], contact["position"])
                    bodies = [
                        river_body(contact["stretch"], contact["position"], n, entry["_side"])
                        if passes(place_item, n) or not node.get("place")
                        else None
                        for n in range(len(classes))
                    ]
                add(entry, bodies)
    ends: dict[tuple[int, str], dict[str, Any] | None] = {}
    for stretch in graph["stretch"]:
        if not stretch.get("crossings"):
            continue
        for end in ("from", "to"):
            name, position, bank = _crossing_contact(
                stretch, crossing_hits[stretch["id"]], end, context["index"], lines
            )
            node = nodes[stretch[end]]
            wl = lines[name]
            cell = (node["cell"][0], node["cell"][1])
            reason = None
            if not wl.is_usable_at(position):
                reason = "the river is not usable at the point"
            elif position in wl.break_positions:
                reason = "the point is a break"
            if reason:
                ends[stretch["id"], end] = None
                refused.append(
                    {
                        "node": node["id"],
                        "shore": list(cell),
                        "reason": reason,
                        "crossing": stretch["id"],
                        "end": end,
                    }
                )
                continue
            entry = {
                "node": node["id"],
                "shore": list(cell),
                "approach_m": 0,
                "bank": bank,
                "crossing": stretch["id"],
                "end": end,
                "_survey": name,
                "_position": position,
                "_side": 0,
            }
            bodies = [river_body(name, position, n) for n in range(len(classes))]
            add(entry, bodies)
            ends[stretch["id"], end] = entry
    extras = {
        (entry.get("survey", entry.get("_survey")), entry["_position"], entry["_side"])
        for entry in landings
        if "_position" in entry
    }
    river = build_river_graph(lines, kinds, origin, extras)
    final = water_bodies(river, usable, width, height)
    for entry in landings:
        if "_position" in entry:
            entry["joint"] = river["index"][
                (entry.get("survey", entry.get("_survey")), entry["_position"], entry["_side"])
            ]
    return {
        "layer": png,
        "layer_values": layer,
        "settings": settings,
        "usable": usable,
        "river": river,
        "bodies": final,
        "landings": landings,
        "refused": refused,
        "roadside": _roadside(graph, context, runs_at, usable),
        "ends": ends,
        "lines": lines,
        "classes": classes,
        "names": names,
        "previous": previous,
    }


def _same_land(land: Land, start: Cell, goal: Cell) -> bool:
    """Whether two land cells are joined through land cells sharing edges."""
    seen = {start}
    stack = [start]
    while stack:
        x, y = stack.pop()
        if (x, y) == goal:
            return True
        for dx, dy in ((0, -1), (-1, 0), (1, 0), (0, 1)):
            cell = (x + dx, y + dy)
            if (
                cell not in seen
                and 0 <= cell[1] < len(land)
                and 0 <= cell[0] < len(land[0])
                and land[cell[1]][cell[0]]
            ):
                seen.add(cell)
                stack.append(cell)
    return False


def store_water(
    graph: dict[str, Any], plan: dict[str, Any], context: dict[str, Any], hashes: dict[str, str]
) -> None:
    """Put the water into the graph's tables, ready to be stored."""
    layers = context["layers"]
    land = layers["land"]
    settings, classes, river = plan["settings"], plan["classes"], plan["river"]
    names, bodies = plan["names"], plan["bodies"]
    nodes = {item["id"]: item for item in graph["node"]}
    previous = plan["previous"] or {}
    keyed = [landing_key(entry) for entry in plan["landings"]]
    old = {landing_key(entry): entry["id"] for entry in previous.get("landing", [])}
    ids, following = allocate_ids(keyed, old, previous.get("next_landing_id", 1), "next_landing_id")
    stored = []
    for entry, key in zip(plan["landings"], keyed, strict=True):
        item = {k: v for k, v in entry.items() if not k.startswith("_")}
        item["id"] = ids[key]
        item["bodies"] = [-1 if body is None else body for body in entry["bodies"]]
        stored.append(item)
    by_end = {(item["crossing"], item["end"]): item["id"] for item in stored if "crossing" in item}
    for stretch in graph["stretch"]:
        if stretch.get("crossings"):
            for end in ("from", "to"):
                if (stretch["id"], end) in by_end:
                    stretch[f"landing_{end}"] = by_end[stretch["id"], end]
    marked = settings["marks"]
    straits = []
    for access in sorted(graph.get("access", []), key=lambda item: item["place"]):
        place_node = next(
            n for n in graph["node"] if n["kind"] == "place" and n.get("place") == access["place"]
        )
        landing_node = nodes[access["landing"]]
        if _same_land(land, tuple(place_node["cell"]), tuple(landing_node["cell"])):
            straits.append(
                {
                    "place": access["place"],
                    "from": place_node["id"],
                    "to": landing_node["id"],
                    "length_m": settings["strait_m"],
                    "classes": [
                        item["id"]
                        for item in classes
                        if access["place"] not in marked or item["sea_going"]
                    ],
                }
            )
    joins = []
    for join in river["joins"]:
        entry = dict(join)
        if "to_reach" in join:
            entry["classes"] = list(names)
        else:
            entry["classes"] = [
                item["id"]
                for item, cells in zip(classes, plan["usable"], strict=True)
                if tuple(join["cell"]) in cells
            ]
        joins.append(entry)
    graph.update(
        {
            "format": _ROADS_FORMAT,
            "river_width_mm": round(settings["river_width"] * 1000),
            "terrain_sha256": hashes["terrain"],
            "rivers_sha256": hashes["rivers"],
            "sea_distance": _SEA_LAYER,
            "sea_distance_sha256": hashlib.sha256(plan["layer"]).hexdigest(),
            "next_landing_id": following,
            "water_class": [
                {**item, "bodies": body["count"]}
                for item, body in zip(classes, bodies, strict=True)
            ],
            "river_break": river["breaks"],
            "mark": [{"place": place} for place in sorted(marked)],
            "joint": [
                {"id": j["id"], "stretch": j["stretch"], "cell": j["cell"]} for j in river["joints"]
            ],
            "reach": [
                {k: v for k, v in r.items() if k not in {"start", "finish"}}
                for r in river["reaches"]
            ],
            "water_join": joins,
            "landing": stored,
            "strait": straits,
        }
    )
