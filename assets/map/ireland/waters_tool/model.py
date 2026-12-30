"""Grid projection, terrain classes, sea runs, and cell coverage for water import."""

from __future__ import annotations

import collections
import math
import re
from collections.abc import Callable, Iterable, Sequence
from dataclasses import dataclass
from itertools import pairwise
from pathlib import Path

HERE = Path(__file__).resolve().parents[1]

EARTH_RADIUS_M = 6_378_137.0

HALF_WORLD_M = math.pi * EARTH_RADIUS_M

CELL_M = 839.0

GROUND_M_PER_DEGREE = 111_319.49

NAMES = ("sea", "lake", "pasture", "forest", "bog", "marsh", "mountain")

SEA, LAKE, PASTURE, FOREST, BOG, MARSH, MOUNTAIN = range(len(NAMES))

BLACK = (0, 0, 0)

UNCHANGED = -1

SUPERSAMPLE = 4

MOUTH_REACH_CELLS = 30

FIRST_STEP_CELLS = 3

SNAP_UNITS = 1

OPEN_SEA_REACH = 2

MIN_ORDER = 4

POINT_DECIMALS = 5

MIN_WIDTH_M = 0.5

MAX_TIDAL_WIDTH_M = 800.0

MAX_WIDTH_M = 10_000.0

HEADWATER_FLOOR_KM2 = 1.0

TIER1_KM2 = 1200.0

TIER2_KM2 = 300.0

LOUGH_MIN_KM2 = 1.0

FIXED_UNITS_PER_CELL = 32_768

MAX_ID_LENGTH = 48

PROPOSE_LENGTH_M = 15_000.0

PROPOSE_ORDER = 5

SNAP_LIMIT_M = 400.0

RIVER_ID = re.compile(r"[a-z0-9-]{1,40}")  # a river id leaves room for the stretch suffix

STRETCH_ID = re.compile(r"[a-z0-9-]{1,48}")  # the format's own bound for a stretch id

LatLon = tuple[float, float]

Cell = tuple[int, int]  # (column, row)

RGB = tuple[int, int, int]


class WatersError(ValueError):
    """A refusal that names the entry or file at fault."""


def project(latitude: float, longitude: float) -> tuple[float, float]:
    """Projected metres east of the antimeridian and south of the top of the projection (`ireland_grid.project`)."""
    x_m = EARTH_RADIUS_M * math.radians(longitude) + HALF_WORLD_M
    y_m = HALF_WORLD_M - EARTH_RADIUS_M * math.log(
        math.tan(math.pi / 4 + math.radians(latitude) / 2)
    )
    return x_m, y_m


def unproject(x_m: float, y_m: float) -> LatLon:
    """The latitude and longitude of a projected point."""
    latitude = math.degrees(
        2 * math.atan(math.exp((HALF_WORLD_M - y_m) / EARTH_RADIUS_M)) - math.pi / 2
    )
    return latitude, math.degrees((x_m - HALF_WORLD_M) / EARTH_RADIUS_M)


def fixed_point(point: LatLon) -> tuple[int, int]:
    """A point in the map's fixed-point units (32,768 a cell), exactly as the loader's `ck_map::project` makes it: the longitude
    is wrapped as it does, the projected metres are scaled by 32,768 / 839 and floored (a cell boundary belongs to the east or
    south cell). Format rules 2 and 3 compare these integers."""
    latitude, longitude = point
    longitude = (longitude + 180.0) % 360.0 - 180.0
    x_m, y_m = project(latitude, longitude)
    scale = FIXED_UNITS_PER_CELL / CELL_M
    return math.floor(x_m * scale), math.floor(y_m * scale)


@dataclass(frozen=True)
class Crop:
    """The crop in whole cells of the world grid; cells are (column, row) from its top-left corner."""

    origin: tuple[int, int]
    width: int
    height: int

    def cell_of(self, latitude: float, longitude: float) -> tuple[float, float]:
        """A point in cell units from the crop's corner: (column, row), fractions included."""
        x_m, y_m = project(latitude, longitude)
        return x_m / CELL_M - self.origin[0], y_m / CELL_M - self.origin[1]

    def latlon_at(self, column: float, row: float) -> LatLon:
        """The point at a position in cell units (the inverse of `cell_of`)."""
        return unproject((column + self.origin[0]) * CELL_M, (row + self.origin[1]) * CELL_M)

    def cell_containing(self, point: LatLon) -> Cell | None:
        """The cell that holds a point, or None outside the crop."""
        x, y = fixed_point(point)
        cell = (
            x // FIXED_UNITS_PER_CELL - self.origin[0],
            y // FIXED_UNITS_PER_CELL - self.origin[1],
        )
        return cell if self.holds(cell) else None

    def holds(self, cell: Cell) -> bool:
        """Whether a cell lies in the crop."""
        return 0 <= cell[0] < self.width and 0 <= cell[1] < self.height

    def row_latitude(self, row: int) -> float:
        """The latitude of a row's centre line."""
        return self.latlon_at(0, row + 0.5)[0]


def ground_m(a: LatLon, b: LatLon) -> float:
    """The ground distance between two nearby points, in metres (equirectangular)."""
    mean = math.radians((a[0] + b[0]) / 2)
    return math.hypot((b[1] - a[1]) * math.cos(mean), b[0] - a[0]) * GROUND_M_PER_DEGREE


def path_length_m(points: Sequence[LatLon]) -> float:
    """The ground length of a line."""
    return sum(ground_m(a, b) for a, b in pairwise(points))


def round_point(point: LatLon) -> LatLon:
    """A point at the written precision, so that a join is the same numbers on both sides."""
    return (round(point[0], POINT_DECIMALS), round(point[1], POINT_DECIMALS))


def clean_line(points: Iterable[LatLon]) -> list[LatLon]:
    """A line at the written precision without consecutive repeats."""
    line: list[LatLon] = []
    for point in points:
        rounded = round_point(point)
        if not line or line[-1] != rounded:
            line.append(rounded)
    return line


@dataclass(frozen=True)
class SeaRun:
    """The run a stretch is given to open sea (CK-354 rule 4): the points added after its last survey point, and its length in cells."""

    first_step: bool  # the stretch's last point is not in a sea cell: the first point added is reached by a step that may cross land
    points: tuple[LatLon, ...]
    cells: int


class Terrain:
    """Terrain classes by row and column, with the questions the network asks of the sea and the loughs."""

    def __init__(self, crop: Crop, rows: Sequence[Sequence[int]]) -> None:
        self.crop = crop
        self.rows = rows
        self._patches: dict[Cell, int] | None = None
        self._ways: dict[Cell, list[Cell] | None] = {}

    def is_sea(self, cell: Cell) -> bool:
        """Whether a cell is in the crop and sea."""
        return self.crop.holds(cell) and self.rows[cell[1]][cell[0]] == SEA

    def is_lake(self, cell: Cell) -> bool:
        """Whether a cell is in the crop and lake."""
        return self.crop.holds(cell) and self.rows[cell[1]][cell[0]] == LAKE

    def sea_distance(self, point: LatLon, limit: int = MOUTH_REACH_CELLS) -> int | None:
        """How many cells from the point's cell to the nearest sea cell (larger of the row and column distances), within `limit`."""
        cell = self.crop.cell_containing(point)
        if cell is None:
            return None
        for radius in range(limit + 1):
            for d_r in range(-radius, radius + 1):
                step = 1 if abs(d_r) == radius else 2 * radius
                for d_c in range(-radius, radius + 1, step or 1):
                    if self.is_sea((cell[0] + d_c, cell[1] + d_r)):
                        return radius
        return None

    def open_cell(self, cell: Cell) -> bool:
        """Format rule 3 for a cell: it is sea and so is every cell of the 5 x 5 box round it that lies in the crop."""
        if not self.crop.holds(cell):
            return False
        for d_r in range(-OPEN_SEA_REACH, OPEN_SEA_REACH + 1):
            for d_c in range(-OPEN_SEA_REACH, OPEN_SEA_REACH + 1):
                other = (cell[0] + d_c, cell[1] + d_r)
                if self.crop.holds(other) and not self.is_sea(other):
                    return False
        return self.is_sea(cell)

    def open_sea(self, point: LatLon) -> bool:
        """Format rule 3: the point's cell is sea and so is every cell of the 5 x 5 box round it that lies in the crop."""
        cell = self.crop.cell_containing(point)
        return cell is not None and self.open_cell(cell)

    def nearest_sea_cell(self, cell: Cell, reach: int = FIRST_STEP_CELLS) -> Cell | None:
        """The nearest sea cell within `reach` cells (the larger of the row and column distances; ties by row, then column)."""
        for radius in range(reach + 1):
            found = [
                (cell[1] + d_r, cell[0] + d_c)
                for d_r in range(-radius, radius + 1)
                for d_c in range(-radius, radius + 1)
                if max(abs(d_r), abs(d_c)) == radius and self.is_sea((cell[0] + d_c, cell[1] + d_r))
            ]
            if found:
                row, column = min(found)
                return (column, row)
        return None

    def _way_through_sea(self, start: Cell) -> list[Cell] | None:
        """The shortest way from a sea cell to the nearest open-sea cell through four-connected sea cells, as the cells walked
        from `start` to the open one; among equal ways, the first by the fixed order of `neighbours4` (cached by start)."""
        if start in self._ways:
            return self._ways[start]
        parents: dict[Cell, Cell | None] = {start: None}
        queue = collections.deque([start])
        way: list[Cell] | None = None
        while queue and way is None:
            cell = queue.popleft()
            if self.open_cell(cell):
                way = []
                walk: Cell | None = cell
                while walk is not None:
                    way.append(walk)
                    walk = parents[walk]
                way.reverse()
                break
            for other in neighbours4(cell):
                if other not in parents and self.is_sea(other):
                    parents[other] = cell
                    queue.append(other)
        self._ways[start] = way
        return way

    def sea_run(self, point: LatLon) -> SeaRun | None:
        """CK-354 rule 4: what a stretch that ends at `point`, short of open sea and with nothing onward, is given. A first step to the
        centre of the nearest sea cell, when the point's own cell is not sea (at most `FIRST_STEP_CELLS` cells away); then the
        shortest way through four-connected sea cells to the nearest open-sea cell, written as the centres of the cells where it
        turns and of its last cell. None where there is no such way."""
        cell = self.crop.cell_containing(point)
        if cell is None:
            return None
        first: Cell | None = None
        start = cell
        if not self.is_sea(cell):
            first = self.nearest_sea_cell(cell)
            if first is None:
                return None
            start = first
        way = self._way_through_sea(start)
        if way is None:
            return None
        turns = [
            way[i]
            for i in range(1, len(way) - 1)
            if (way[i][0] - way[i - 1][0], way[i][1] - way[i - 1][1])
            != (way[i + 1][0] - way[i][0], way[i + 1][1] - way[i][1])
        ]
        written = (
            ([start, *turns, way[-1]] if len(way) > 1 else [start])
            if first is not None
            else [*turns, way[-1]]
        )
        centres = [round_point(self.crop.latlon_at(c + 0.5, r + 0.5)) for c, r in written]
        steps = (
            (max(abs(first[0] - cell[0]), abs(first[1] - cell[1])) if first else 0) + len(way) - 1
        )
        return SeaRun(first is not None, tuple(clean_line([point, *centres])[1:]), steps)

    def patch_near(self, point: LatLon) -> int | None:
        """The label of a lough (four-connected patch of lake cells) in or beside the point's cell, if any."""
        if self._patches is None:
            self._patches = {}
            label = 0
            for row in range(self.crop.height):
                for column in range(self.crop.width):
                    if self.rows[row][column] == LAKE and (column, row) not in self._patches:
                        label += 1
                        for cell in flood({(column, row)}, self.is_lake):
                            self._patches[cell] = label
        cell = self.crop.cell_containing(point)
        if cell is None:
            return None
        labels = [
            self._patches[other]
            for other in (
                (cell[0] + d_c, cell[1] + d_r) for d_r in (-1, 0, 1) for d_c in (-1, 0, 1)
            )
            if other in self._patches
        ]
        return min(labels) if labels else None


def neighbours4(cell: Cell) -> list[Cell]:
    """The four cells that share an edge with a cell."""
    return [
        (cell[0] - 1, cell[1]),
        (cell[0] + 1, cell[1]),
        (cell[0], cell[1] - 1),
        (cell[0], cell[1] + 1),
    ]


def flood(seeds: Iterable[Cell], allowed: Callable[[Cell], bool]) -> set[Cell]:
    """The cells reached from the seeds through four-neighbours that `allowed` accepts."""
    reached = {cell for cell in seeds if allowed(cell)}
    queue = collections.deque(sorted(reached))
    while queue:
        for other in neighbours4(queue.popleft()):
            if other not in reached and allowed(other):
                reached.add(other)
                queue.append(other)
    return reached


Ring = list[LatLon]

Polygon = list[Ring]


def cover_cells(polygons: Sequence[Polygon], crop: Crop) -> set[Cell]:
    """The cells of the crop more than half inside the polygons (each ring list is a shell and its holes, even-odd).

    A cell is sampled at 4 x 4 points; more than half is more than eight of them, so exactly half is not covered.
    """
    counts: collections.Counter[Cell] = collections.Counter()
    for rings in polygons:
        edges: dict[int, list[tuple[float, float, float, float]]] = collections.defaultdict(list)
        for ring in rings:
            scaled = [
                (c * SUPERSAMPLE, r * SUPERSAMPLE) for c, r in (crop.cell_of(*p) for p in ring)
            ]
            for (x_0, y_0), (x_1, y_1) in zip(scaled, [*scaled[1:], scaled[0]], strict=True):
                if y_0 == y_1:
                    continue
                first = max(math.ceil(min(y_0, y_1) - 0.5), 0)
                last = min(math.ceil(max(y_0, y_1) - 0.5) - 1, crop.height * SUPERSAMPLE - 1)
                for sub_row in range(first, last + 1):
                    edges[sub_row].append((x_0, y_0, x_1, y_1))
        for sub_row, crossing in edges.items():
            height = sub_row + 0.5
            xs = sorted(
                x_0 + (height - y_0) * (x_1 - x_0) / (y_1 - y_0) for x_0, y_0, x_1, y_1 in crossing
            )
            for x_a, x_b in zip(xs[0::2], xs[1::2], strict=False):
                sample = max(math.ceil(x_a - 0.5), 0)
                end = min(math.ceil(x_b - 0.5) - 1, crop.width * SUPERSAMPLE - 1)
                while sample <= end:
                    column = sample // SUPERSAMPLE
                    stop = min(end, (column + 1) * SUPERSAMPLE - 1)
                    counts[(column, sub_row // SUPERSAMPLE)] += stop - sample + 1
                    sample = stop + 1
    return {cell for cell, count in counts.items() if count * 2 > SUPERSAMPLE * SUPERSAMPLE}
