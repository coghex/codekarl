"""Shared loader and world fixtures for the Ireland water-import contract tests."""

import importlib
import importlib.util
import math
import sys
import tomllib
import types
import unittest
from collections.abc import Callable, Iterable, Sequence
from pathlib import Path
from typing import Any

MODULE_PATH = Path(__file__).resolve().parents[1] / "assets/map/ireland/import_waters.py"


RIVER_GML = """<?xml version="1.0" encoding="UTF-8"?>
<gml:FeatureCollection xmlns:gml="http://www.opengis.net/gml" xmlns:fme="http://www.safe.com/gml/fme">
<gml:featureMember><fme:ehsgis_EHS_RiverSegment gml:id="a"><fme:OBJECTID>1</fme:OBJECTID><fme:RWB_CD>UKGBNI1NW393901002</fme:RWB_CD>
<fme:STRAHLER>4</fme:STRAHLER><gml:curveProperty><gml:LineString srsName="EPSG:29902" srsDimension="2"><gml:posList>189381.6903 400454.2952 189400.0 400500.0</gml:posList></gml:LineString></gml:curveProperty>
</fme:ehsgis_EHS_RiverSegment></gml:featureMember>
<gml:featureMember><fme:ehsgis_EHS_RiverSegment gml:id="b"><fme:OBJECTID>2</fme:OBJECTID><fme:RWB_CD>UKGBNI1NW393901003</fme:RWB_CD>
<fme:STRAHLER>2</fme:STRAHLER><gml:curveProperty><gml:LineString srsName="EPSG:29902" srsDimension="2"><gml:posList>189500.0 400500.0 189600.0 400600.0</gml:posList></gml:LineString></gml:curveProperty>
</fme:ehsgis_EHS_RiverSegment></gml:featureMember>
</gml:FeatureCollection>"""
WATER_GML = """<?xml version="1.0" encoding="utf-8" ?>
<ogr:FeatureCollection xmlns:ogr="http://ogr.maptools.org/" xmlns:gml="http://www.opengis.net/gml">
<gml:featureMember><ogr:TransitionalWaterBodies fid="a"><ogr:geometryProperty><gml:MultiPolygon srsName="EPSG:29902"><gml:polygonMember><gml:Polygon>
<gml:outerBoundaryIs><gml:LinearRing><gml:coordinates>189000,400000 190000,400000 190000,401000 189000,400000</gml:coordinates></gml:LinearRing></gml:outerBoundaryIs>
<gml:innerBoundaryIs><gml:LinearRing><gml:coordinates>189300,400200 189400,400200 189300,400300 189300,400200</gml:coordinates></gml:LinearRing></gml:innerBoundaryIs>
</gml:Polygon></gml:polygonMember></gml:MultiPolygon></ogr:geometryProperty><ogr:EU_CD>UKGBNI5NB010010</ogr:EU_CD><ogr:NAME>Bann Estuary</ogr:NAME><ogr:Shape_Area>500000</ogr:Shape_Area></ogr:TransitionalWaterBodies></gml:featureMember>
</ogr:FeatureCollection>"""


def load_module() -> types.ModuleType:
    spec = importlib.util.spec_from_file_location("import_waters", MODULE_PATH)
    assert spec is not None
    assert spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules["import_waters"] = module
    spec.loader.exec_module(module)
    return module


W = load_module()
CROP = W.Crop((22436, 14979), 64, 32)
SEA_FROM = (
    48  # columns from here are sea; a cell is open sea from column 50 (the 5 x 5 box must be sea)
)
TERRAIN = W.Terrain(
    CROP, [[W.SEA if c >= SEA_FROM else W.PASTURE for c in range(64)] for r in range(32)]
)
CellList = Iterable[tuple[int, int]]
# The tool is loaded from its path, so what it returns is dynamically typed in these tests.
Dyn = Any


def flat_areas(value: float) -> Callable[[Dyn, Dyn], Dyn]:
    """An injected drained-area calculation: every stretch drains `value` km2 at both points."""

    def source(graph: Dyn, network: Dyn) -> Dyn:
        return W.Drainage(areas={s.id: (value, value) for s in network.stretches})

    return source


def centre(column: int, row: int) -> tuple[float, float]:
    point: tuple[float, float] = W.round_point(CROP.latlon_at(column + 0.5, row + 0.5))
    return point


def terrain_rows(
    sea: Callable[[int, int], bool] = lambda c, r: c >= SEA_FROM,
    lakes: CellList = (),
    width: int = 64,
    height: int = 32,
) -> list[list[int]]:
    rows = [[W.SEA if sea(c, r) else W.PASTURE for c in range(width)] for r in range(height)]
    for column, row in lakes:
        rows[row][column] = W.LAKE
    return rows


def segment(  # noqa: PLR0913  # the fields of a survey line, each optional
    code: str,
    cells: Sequence[tuple[int, int]],
    name: str | None = None,
    order: int = 5,
    continua: str | None = None,
    lake: str | None = None,
    source: str = "epa",
    body: str | None = None,
) -> Dyn:
    return W.Seg(
        code, source, order, tuple(centre(c, r) for c, r in cells), name, body, continua, lake
    )


def river(identifier: str, *names: str, tier: int = 3) -> Dyn:
    return W.RiverDef(identifier, identifier.title(), tier, epa_names=tuple(names))


def build(
    segments: Sequence[Dyn],
    rivers: Sequence[Dyn],
    rows: list[list[int]] | None = None,
    **options: Dyn,
) -> Dyn:
    return W.build_network(segments, rivers, W.Terrain(CROP, rows or terrain_rows()), **options)


def signature(network: Dyn) -> list[tuple[Any, ...]]:
    return [(s.id, s.river, s.kind, s.ends, tuple(s.points)) for s in network.stretches]


def check_network(case: unittest.TestCase, network: Dyn, terrain: Dyn | None = None) -> None:
    """Format rule 3: every `ends` names a stretch whose first point is this last point, and every stretch reaches the sea."""
    terrain = terrain or W.Terrain(CROP, terrain_rows())
    by_id = {s.id: s for s in network.stretches}
    for stretch in by_id.values():
        if stretch.ends == "sea":
            case.assertTrue(terrain.open_sea(stretch.points[-1]), stretch.id)
        else:
            case.assertIn(stretch.ends, by_id)
            case.assertEqual(stretch.points[-1], by_id[stretch.ends].points[0], stretch.id)
        seen: set[str] = set()
        here = stretch
        while here.ends != "sea":
            case.assertNotIn(here.id, seen)
            seen.add(here.id)
            here = by_id[here.ends]


# The river used by most network tests: a main river of two surveyed pieces, its tidal end and a tributary.
MAIN_1 = segment("m1", [(2, 10), (25, 10)], "Main")
MAIN_2 = segment("m2", [(25, 10), (46, 10)], "Main")
TIDAL = segment("t1", [(46, 10), (48, 10), (50, 10), (55, 10)], None, continua="T")
TRIB = segment("b1", [(25, 3), (25, 6), (25, 10)], "Trib")
MAIN = (MAIN_1, MAIN_2, TIDAL)


# ---- CK-354: the sea end and the two surveys -------------------------------------------------------------------------------


INLET_SEA_FROM = 52  # the inlet's open sea starts here: a cell is open from column 54
FAR_SEA_FROM = 60


def inlet_rows() -> list[list[int]]:
    """Land with open sea from column 54 on and a one-cell-wide inlet with two bends: (52, 10) west to (49, 10), south to (49, 12),
    west to (47, 12)."""
    rows = [[W.SEA if c >= INLET_SEA_FROM else W.PASTURE for c in range(64)] for _ in range(32)]
    for column, row in ((51, 10), (50, 10), (49, 10), (49, 11), (49, 12), (48, 12), (47, 12)):
        rows[row][column] = W.SEA
    return rows


def cells_walked(a: tuple[float, float], b: tuple[float, float]) -> list[tuple[int, int]]:
    """The cells a straight leg passes through, in order, sampled finely in cell units."""
    (x_0, y_0), (x_1, y_1) = CROP.cell_of(*a), CROP.cell_of(*b)
    cells: list[tuple[int, int]] = []
    for step in range(401):
        share = step / 400
        cell = (math.floor(x_0 + (x_1 - x_0) * share), math.floor(y_0 + (y_1 - y_0) * share))
        if not cells or cells[-1] != cell:
            cells.append(cell)
    return cells


def written_stretches(network: Dyn, river_def: Dyn) -> list[dict[str, Any]]:
    """The stretches of the built file, parsed back: what is written, after thinning and rounding."""
    text = W.rivers_toml(
        W.Waters(rivers=(river_def,)), network, {s.id: (3.0, 4.0) for s in network.stretches}, "x"
    )
    stretches: list[dict[str, Any]] = tomllib.loads(text)["stretch"]
    return stretches


def at(column: float, row: float) -> tuple[float, float]:
    point: tuple[float, float] = W.round_point(CROP.latlon_at(column, row))
    return point


NI_LINE = [(2, 10), (46, 10)]


# ---- CK-355: the land a river drains --------------------------------------------------------------------------------------


def cell_km2(crop: Dyn, row: int) -> float:
    """The ground area of one cell of a row, as the tool counts it."""
    return float((W.CELL_M * math.cos(math.radians(crop.row_latitude(row))) / 1000.0) ** 2)


SEA_COLUMNS = {4, 5, 6, 7, 8, 11, 12, 13, 14}  # a lake of sea, then land, then sea again
VALLEY_TURNS = 30  # the column where the grid's valley turns from row 13 to row 10
LOUGH_ROW = 3
