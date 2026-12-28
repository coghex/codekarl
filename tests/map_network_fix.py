"""Shared loader and water-world fixtures for the map-network contract tests."""

import importlib.util
from collections.abc import Sequence
from pathlib import Path
from typing import Any

_PATH = Path(__file__).resolve().parents[1] / "assets/map/ireland/network.py"
_SPEC = importlib.util.spec_from_file_location("network", _PATH)
assert _SPEC is not None and _SPEC.loader is not None
network = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(network)


def make_network_fixture(root: Path) -> tuple[Path, Path]:
    import json  # noqa: PLC0415  # The disposable command fixture writes its seed.
    import math  # noqa: PLC0415  # The fixture projects cell centres to scenario coordinates.

    from PIL import Image  # noqa: PLC0415  # PNGs are needed only by this command fixture.

    map_dir, scenario = root / "map", root / "scenario"
    map_dir.mkdir()
    scenario.mkdir()
    origin = (22436, 14979)
    (map_dir / "map.toml").write_text("[crop]\norigin = [22436, 14979]\nwidth = 4\nheight = 3\n")
    (map_dir / "terrain.toml").write_text(
        '[[terrain]]\nname = "pasture"\nkind = "land"\nkey = "010203"\n'
    )
    Image.new("RGB", (4, 3), (1, 2, 3)).save(map_dir / "terrain.png")
    Image.new("I;16", (4, 3), 11000).save(map_dir / "elevation.png")
    Image.new("L", (4, 3), 125).save(map_dir / "fertility.png")
    (map_dir / "rivers.toml").write_text("stretch = []\n")
    radius = 6_378_137.0
    half_world = math.pi * radius

    def position(x: int, y: int) -> tuple[float, float]:
        lon = math.degrees(((origin[0] + x + 0.5) * 839 - half_world) / radius)
        lat = math.degrees(
            2 * math.atan(math.exp((half_world - (origin[1] + y + 0.5) * 839) / radius))
            - math.pi / 2
        )
        return lat, lon

    a, b = position(0, 0), position(3, 0)
    (scenario / "locations.toml").write_text(
        f'[[location]]\nid = "a"\nlat = {a[0]}\nlon = {a[1]}\n\n[[location]]\nid = "b"\nlat = {b[0]}\nlon = {b[1]}\n'
    )
    (scenario / "network.toml").write_text(
        '[costs]\nterrain = { pasture = 1.0 }\nslope = 10.0\nfertile = 0.5\ncrossing_base = 2.0\ncrossing_per_m = 0.125\nreuse = 0.6\n\n[[link]]\nid = "road"\nfrom = "a"\nto = "b"\ncategory = "road"\nlevel = 1\n'
    )
    (scenario / "network-seed.json").write_text(
        json.dumps(
            {
                "links": [{"id": "road", "cells": [[0, 0], [1, 0], [2, 0], [3, 0]], "pins": []}],
                "approved_points": {"road": [[0, 0], [3, 0]]},
                "approved_joins": {"road": []},
            }
        )
    )
    return map_dir, scenario


# ---- Water: classes, the river graph, landings (CK-401) ----

_TERRAIN_KEYS = {
    "~": ("sea", "sea"),
    "l": ("lake", "lake"),
    ".": ("pasture", "land"),
    "m": ("marsh", "land"),
    "h": ("pasture", "land"),
}
_BARGE = {"id": "barge", "reach_m": 1000, "sea_going": False}
_CURRACH = {"id": "currach", "reach_m": 5000, "sea_going": True}
_ORIGIN = (22436, 14979)
_LAYER_LAND = 65_535
_BARGE_REACH_M = 1000
_CURRACH_REACH_M = 5000
_STRAIT_M = 500
_WITHIN_CELLS = 6
_Node = int | tuple[str, int]


def _latlon(x: Any, y: Any, origin: tuple[int, int] = _ORIGIN) -> tuple[float, float]:  # noqa: ANN401  # Fractions and floats.
    import math  # noqa: PLC0415  # The inverse of the tool's projection.

    radius = 6_378_137.0
    half = math.pi * radius
    east = (origin[0] + float(x)) * 839.0
    south = (origin[1] + float(y)) * 839.0
    lat = 2 * math.atan(math.exp((half - south) / radius)) - math.pi / 2
    return math.degrees(lat), math.degrees((east - half) / radius)


def survey(
    name: str,
    points: list[tuple[Any, Any]],
    *,
    kind: str = "river",
    width: tuple[float, float] = (30.0, 30.0),
    ends: str = "sea",
) -> dict[str, Any]:
    """A surveyed stretch from points in cell coordinates (a cell is a unit square)."""
    return {
        "id": name,
        "river": name.split("-")[0],
        "kind": kind,
        "width_m": list(width),
        "ends": ends,
        "points": [_latlon(x, y) for x, y in points],
    }


def water_context(
    rows: list[str],
    rivers: list[dict[str, Any]] | None = None,
    *,
    classes: list[dict[str, Any]] | None = None,
    extra: dict[str, Any] | None = None,
    heights: dict[tuple[int, int], int] | None = None,
) -> dict[str, Any]:
    """A small world: rows of '~' sea, 'l' lake, '.' land, 'm' marsh, 'h' high land (50 m)."""
    kinds = [[_TERRAIN_KEYS[c][1] for c in row] for row in rows]
    names = [[_TERRAIN_KEYS[c][0] for c in row] for row in rows]
    elevation = [[50 if c == "h" else 0 for c in row] for row in rows]
    for (x, y), value in (heights or {}).items():
        elevation[y][x] = value
    hand: dict[str, Any] = {"water_class": [dict(c) for c in (classes or [_BARGE, _CURRACH])]}
    hand.update(extra or {})
    layers = {
        "origin": _ORIGIN,
        "kind": kinds,
        "terrain": names,
        "elevation": elevation,
        "land": [[k not in {"sea", "lake"} for k in row] for row in kinds],
    }
    stretches = rivers or []
    return {
        "layers": layers,
        "hand": hand,
        "rivers": stretches,
        "index": network.RiverIndex(stretches, _ORIGIN),
        "hashes": {"terrain": "t" * 64, "rivers": "r" * 64},
    }


def water_graph(
    nodes: Sequence[tuple[int, str, tuple[int, int], str | None]],
    access: Sequence[tuple[str, str, int]] | None = None,
    stretches: list[dict[str, Any]] | None = None,
) -> dict[str, Any]:
    """A graph of nodes (id, kind, cell, place), access entries (place, quality, landing node)."""
    return {
        "node": [
            {"id": i, "kind": k, "cell": list(c), **({"place": p} if p else {})}
            for i, k, c, p in nodes
        ],
        "stretch": stretches or [],
        "link": [],
        "access": [{"place": p, "quality": q, "landing": n} for p, q, n in access or []],
        "next_node_id": 100,
        "next_stretch_id": 100,
    }


def work_water(
    context: dict[str, Any],
    graph: dict[str, Any] | None = None,
    hits: dict[int, list[dict[str, Any]]] | None = None,
    previous: dict[str, Any] | None = None,
) -> tuple[dict[str, Any], dict[str, Any]]:
    graph = graph if graph is not None else water_graph([])
    plan = network.plan_water(graph, context, hits or {}, previous)
    network.store_water(graph, plan, context, context["hashes"])
    return graph, plan


def kinds_of(*rows: str) -> list[list[str]]:
    return [[_TERRAIN_KEYS[c][1] for c in row] for row in rows]


def spans(graph: dict[str, Any], stretch: str) -> list[tuple[int, int, bool]]:
    """A stretch's reaches as beginning, end and whether each is usable."""
    return [(r["begin"], r["end"], r["usable"]) for r in graph["reach"] if r["stretch"] == stretch]


def landings_at(graph: dict[str, Any], node: int) -> list[dict[str, Any]]:
    return [x for x in graph["landing"] if x["node"] == node]


def crossing_world(  # noqa: PLR0913  # The world's parts and, for a rebuild, the stored graph before it.
    rows: list[str],
    rivers: list[dict[str, Any]],
    cells: list[tuple[int, int]],
    entries: list[tuple[str, tuple[int, int], str]],
    *,
    extra: dict[str, Any] | None = None,
    previous: dict[str, Any] | None = None,
) -> tuple[dict[str, Any], dict[str, Any], dict[str, Any]]:
    """One road over rivers, cut by slice 3a's own tool, with its water worked."""
    context = water_context(rows, rivers, extra=extra)
    graph = water_graph(
        [(1, "place", cells[0], "a"), (2, "place", cells[-1], "b")],
        stretches=[
            {
                "id": 3,
                "from": 1,
                "to": 2,
                "cells": [list(c) for c in cells],
                "length_m": 1000 * len(cells),
                "category": "road",
                "level": 1,
                "tidal": False,
            }
        ],
    )
    graph["link"] = [{"id": "x", "stretches": [[3, "forward"]]}]
    hand = [{"river": r, "at": list(c), "kind": k, "note": "test"} for r, c, k in entries]
    hits = network.apply_crossings(
        graph, context["index"], hand, _ORIGIN, {r["river"] for r in rivers}
    )
    graph, plan = work_water(context, graph, hits, previous)
    return context, graph, plan


def crossing_stretches(graph: dict[str, Any]) -> list[dict[str, Any]]:
    return [s for s in graph["stretch"] if s.get("crossings")]


CROSSING_END_ROWS: list[str] = ["......", "......", "......"]
CROSSING_END_ROAD: list[tuple[int, int]] = [(0, 1), (1, 1), (2, 1), (3, 1)]
ORIGIN = _ORIGIN
BARGE = _BARGE
CURRACH = _CURRACH
LAYER_LAND = _LAYER_LAND
BARGE_REACH_M = _BARGE_REACH_M
CURRACH_REACH_M = _CURRACH_REACH_M
STRAIT_M = _STRAIT_M
WITHIN_CELLS = _WITHIN_CELLS
Node = _Node
