"""Elevation-filled drainage areas, survey containers, and map grid plans."""

from __future__ import annotations

import collections
import heapq
import math
from collections.abc import Sequence
from dataclasses import dataclass, field
from itertools import pairwise
from typing import Any

from .features import Edge, Network, Outline, Seg, Stretch
from .model import (
    CELL_M,
    HEADWATER_FLOOR_KM2,
    SEA,
    UNCHANGED,
    Cell,
    Crop,
    LatLon,
    WatersError,
    cover_cells,
)
from .network import Graph
from .output import LoughCells, WaterPlan, decide_water
from .schema import SeaDef, Waters

NEIGHBOURS8 = ((-1, -1), (-1, 0), (-1, 1), (0, -1), (0, 1), (1, -1), (1, 0), (1, 1))

FILL_STEP_M = 0.001


def _filled_levels(
    elevation: Sequence[Sequence[float]], terrain: Sequence[Sequence[int]], crop: Crop
) -> tuple[list[float], list[bool]]:
    """Each cell's level once depressions are filled from the sea and the crop's edge (so water passes through loughs and ends only at the
    sea or at the edge), and which cells are sea (design 4.5)."""
    height, width = crop.height, crop.width
    count = height * width
    sea = [terrain[i // width][i % width] == SEA for i in range(count)]
    level = [math.inf] * count
    seen = bytearray(count)
    queue: list[tuple[float, int]] = []
    for index in range(count):
        row, column = divmod(index, width)
        if sea[index] or row in (0, height - 1) or column in (0, width - 1):
            level[index] = -1e9 if sea[index] else elevation[row][column]
            seen[index] = 1
            queue.append((level[index], index))
    heapq.heapify(queue)
    while queue:
        here, index = heapq.heappop(queue)
        row, column = divmod(index, width)
        for d_r, d_c in NEIGHBOURS8:
            r, c = row + d_r, column + d_c
            if 0 <= r < height and 0 <= c < width and not seen[r * width + c]:
                seen[r * width + c] = 1
                level[r * width + c] = max(elevation[r][c], here + FILL_STEP_M)
                heapq.heappush(queue, (level[r * width + c], r * width + c))
    return level, sea


def line_cell_indices(points: Sequence[LatLon], crop: Crop) -> set[int]:
    """The cells (as row * width + column) a line passes through, exactly: every cell the line has a piece of positive length in, and the
    cell of each end point (a point on a cell's boundary belongs to the cell to its east or south, as the loader's projection has it).
    Cells outside the crop are left out."""
    cells: set[int] = set()
    scaled = [crop.cell_of(*p) for p in points]

    def add(column: float, row: float) -> None:
        c, r = math.floor(column), math.floor(row)
        if 0 <= c < crop.width and 0 <= r < crop.height:
            cells.add(r * crop.width + c)

    add(*scaled[0])
    for (x_0, y_0), (x_1, y_1) in pairwise(scaled):
        d_x, d_y = x_1 - x_0, y_1 - y_0
        crossings = {0.0, 1.0}
        for start, delta in ((x_0, d_x), (y_0, d_y)):
            if delta:
                low, high = sorted((start, start + delta))
                crossings.update(
                    t
                    for k in range(math.ceil(low), math.floor(high) + 1)
                    if 0.0 < (t := (k - start) / delta) < 1.0
                )
        ordered = sorted(crossings)
        for first, second in pairwise(ordered):
            middle = (first + second) / 2
            add(x_0 + d_x * middle, y_0 + d_y * middle)
        add(x_1, y_1)
    return cells


@dataclass
class Drainage:
    """The drained areas of a build (CK-355): what each stretch drains at its two points, what each surveyed line has at its lower end, and
    how the ground that is not sea adds up (km2): to lines, straight to the sea, and off the crop's edge over land."""

    areas: dict[str, tuple[float, float]] = field(default_factory=dict)
    lines: dict[str, float] = field(default_factory=dict)
    ground: float = 0.0
    collected: float = 0.0
    to_sea: float = 0.0
    off_edge: float = 0.0


def _successors(graph: Graph, network: Network) -> dict[str, str | None]:
    """Where each surveyed line sends its area (rule 1): a written line into the next line of its stretch, at the end of its stretch into
    the first line of the stretch it ends at (or to the sea); a line in no written stretch into one line leaving its lower end, a written
    line before an unwritten one, then the nearer a mouth, then the first by segment code."""
    written: dict[str, tuple[Stretch, int]] = {}
    for stretch in network.stretches:
        for index, edge in enumerate(stretch.edges):
            written[edge.seg.code] = (stretch, index)
    first_line = {s.id: s.edges[0].seg.code for s in network.stretches if s.edges}
    leaving: dict[LatLon, list[Edge]] = collections.defaultdict(list)
    for edge in graph.edges:
        leaving[edge.start].append(edge)
    result: dict[str, str | None] = {}
    for edge in graph.edges:
        code = edge.seg.code
        if code in written:
            stretch, index = written[code]
            if index + 1 < len(stretch.edges):
                result[code] = stretch.edges[index + 1].seg.code
            else:
                result[code] = first_line.get(stretch.ends)
            continue
        options = [e for e in leaving.get(edge.end, ()) if e.seg.code != code]
        if not options:
            result[code] = None
            continue
        best = min(
            options,
            key=lambda e: (
                e.seg.code not in written,
                graph.distance.get(e.end, math.inf),
                e.seg.code,
            ),
        )
        result[code] = best.seg.code
    return result


def _collect_into_lines(  # noqa: PLR0913 -- the graph, the three grids, the totals and the written geometry are separate inputs
    graph: Graph,
    elevation: Sequence[Sequence[float]],
    terrain: Sequence[Sequence[int]],
    crop: Crop,
    result: Drainage,
    written: dict[str, Sequence[LatLon]] | None = None,
) -> dict[str, float]:
    """Rule 1, the cells: each cell that is not sea sends its own area down the slopes until it comes to a cell that holds a line of the
    graph (the line of the highest stream order, then the first by segment code, where several share a cell) or to the sea; what leaves the
    crop's edge over land belongs to nothing. A written line is read as the builder wrote it (`written`: its points after the cut at the
    first open sea), so ground beyond a sea end is not its own. Fills `result`'s ground, collected, to_sea and off_edge, and returns each
    line's own cells."""
    height, width = crop.height, crop.width
    level, sea = _filled_levels(elevation, terrain, crop)
    holder: dict[int, tuple[int, str]] = {}
    for edge in graph.edges:
        key = (-max(edge.seg.order, edge.seg.twin_order), edge.seg.code)
        for cell in line_cell_indices((written or {}).get(edge.seg.code, edge.points), crop):
            if cell not in holder or key < holder[cell]:
                holder[cell] = key
    cell_km2 = [
        (CELL_M * math.cos(math.radians(crop.row_latitude(r))) / 1000.0) ** 2 for r in range(height)
    ]
    flow = [0.0 if sea[i] else cell_km2[i // width] for i in range(height * width)]
    result.ground = sum(flow)
    collected: dict[str, float] = collections.defaultdict(float)
    for index in sorted(range(height * width), key=lambda i: (-level[i], i)):
        if sea[index]:
            continue
        if index in holder:
            collected[holder[index][1]] += flow[index]
            result.collected += flow[index]
            continue
        row, column = divmod(index, width)
        best, steepest = -1, 0.0
        for d_r, d_c in NEIGHBOURS8:
            r, c = row + d_r, column + d_c
            if 0 <= r < height and 0 <= c < width:
                drop = (level[index] - level[r * width + c]) / math.hypot(d_r, d_c)
                if drop > steepest:
                    best, steepest = r * width + c, drop
        if best >= 0:
            flow[best] += flow[index]
        else:
            result.off_edge += flow[index]
    result.to_sea = sum(flow[i] for i in range(height * width) if sea[i])
    return collected


def _along_the_survey(
    successors: dict[str, str | None], own: dict[str, float]
) -> tuple[dict[str, float], dict[str, float]]:
    """Rule 1, the lines: each line has its own cells plus what the lines whose successor it is send into its upper end. Returns the area at
    each line's lower end and what was sent into each line's upper end. Lines are taken sources first; a loop of lines that pass on to one
    another (the survey's mazes) is cut at the first line by segment code."""
    successors = dict(successors)
    waiting = collections.Counter(t for t in successors.values() if t is not None)
    lower = dict(own)
    sent_in: dict[str, float] = collections.defaultdict(float)
    ready = sorted(code for code in successors if waiting[code] == 0)
    done: set[str] = set()
    while len(done) < len(successors):
        while ready:
            code = ready.pop(0)
            done.add(code)
            lower[code] += sent_in.get(code, 0.0)
            target = successors[code]
            if target is not None:
                sent_in[target] += lower[code]
                waiting[target] -= 1
                if waiting[target] == 0:
                    ready.append(target)
                    ready.sort()
        if len(done) < len(successors):
            successors[min(c for c in successors if c not in done)] = None
            waiting = collections.Counter(
                t for c, t in successors.items() if t is not None and c not in done
            )
            ready = sorted(c for c in successors if c not in done and waiting[c] == 0)
    return lower, dict(sent_in)


def drained_areas(
    graph: Graph,
    network: Network,
    elevation: Sequence[Sequence[float]],
    terrain: Sequence[Sequence[int]],
    crop: Crop,
) -> Drainage:
    """CK-355 rules 1 and 2: the ground that reaches the lower end of each surveyed line, and so the area at each stretch's two points.

    Every cell that is not sea counts with its own area; it goes down the slopes to the first line of the graph or the sea
    (`_collect_into_lines`), and along the survey from line to line as the builder wrote the rivers (`_successors`,
    `_along_the_survey`). A stretch has, at its last point, the area at the lower end of its last line and, at its first, what is sent
    into the upper end of its first line; a headwater's first point is at most its own area and at least 1 km2. No stretch is changed.
    """
    result = Drainage()
    written = {e.seg.code: e.points for stretch in network.stretches for e in stretch.edges}
    own = _collect_into_lines(graph, elevation, terrain, crop, result, written)
    successors = _successors(graph, network)
    lower, sent_in = _along_the_survey(
        successors, {code: own.get(code, 0.0) for code in successors}
    )
    result.lines = lower
    arriving = {edge.end for edge in graph.edges}
    for stretch in network.stretches:
        first_code, last_code = stretch.edges[0].seg.code, stretch.edges[-1].seg.code
        last = lower[last_code]
        sent = sent_in.get(first_code, 0.0)
        first = sent if stretch.start in arriving else min(last, max(HEADWATER_FLOOR_KM2, sent))
        result.areas[stretch.id] = (first, last)
    return result


@dataclass
class Surveys:
    """The surveys as plain values: river segments of stream order 4 and above, tidal and lake outlines, and what is missing."""

    rivers: list[Seg] = field(default_factory=list)
    tidal: list[Outline] = field(default_factory=list)
    lakes: list[Outline] = field(default_factory=list)
    coastal: list[Outline] = field(default_factory=list)
    layers: list[dict[str, Any]] = field(default_factory=list)
    missing: list[str] = field(default_factory=list)


@dataclass
class MapGrid:
    """The map's terrain classes and elevations (metres) by row, with its crop."""

    crop: Crop
    terrain: list[list[int]]
    elevation: list[list[float]]


@dataclass
class BuildResult:
    """What `build` writes, and what produced it."""

    rivers_toml: str
    water: list[list[int]]
    report: str
    network: Network
    plan: WaterPlan
    drainage: Drainage = field(default_factory=lambda: Drainage())


def _outline_by_code(
    outlines_: Sequence[Outline], code: str, label: str, survey: str = "lake"
) -> Outline:
    for outline in outlines_:
        if outline.code == code:
            return outline
    noun = "lake" if survey == "lake" else "outline"
    message = f"{label}: the {survey} survey has no {noun} with the code {code!r}"
    raise WatersError(message)


def sea_entry_cells(entry: SeaDef, coastal: Sequence[Outline], crop: Crop) -> frozenset[Cell]:
    """Rule 10: the cells of a `[[sea]]` entry: those more than half inside a coastal outline of the survey, or the cells that hold
    its points."""
    label = f"[[sea]] {entry.name}"
    if entry.source is not None:
        outline = _outline_by_code(coastal, entry.source, label, "coastal")
        return frozenset(cover_cells(outline.polygons, crop))
    cells = set()
    for point in entry.points:
        cell = crop.cell_containing(point)
        if cell is None:
            message = f"{label}: the point {point[0]}, {point[1]} is outside the crop"
            raise WatersError(message)
        cells.add(cell)
    return frozenset(cells)


def _plan_for(
    waters: Waters, surveys: Surveys, grid: MapGrid, locations: dict[str, LatLon]
) -> WaterPlan:
    crop = grid.crop
    tidal: dict[Cell, str] = {}
    for outline in sorted(surveys.tidal, key=lambda o: (o.name, o.code)):
        for cell in sorted(cover_cells(outline.polygons, crop)):
            tidal.setdefault(cell, outline.name)
    sea_entries = {
        entry.name: sea_entry_cells(entry, surveys.coastal, crop) for entry in waters.seas
    }
    for (
        name,
        cells,
    ) in sea_entries.items():  # rule 11: the cells join the tidal cells and are decided with them
        for cell in sorted(cells):
            tidal.setdefault(cell, name)
    loughs = []
    for entry in waters.loughs:
        outline = _outline_by_code(surveys.lakes, entry.source, f"[[lough]] {entry.name}")
        loughs.append(
            LoughCells(
                entry.name,
                entry.mode,
                entry.keep_existing,
                frozenset(cover_cells(outline.polygons, crop)),
            )
        )
    for reservoir in waters.reservoirs:
        _outline_by_code(surveys.lakes, reservoir.source, f"[[reservoir]] {reservoir.name}")
        if any(lough.source == reservoir.source for lough in waters.loughs):
            message = f"[[reservoir]] {reservoir.name}: the same lake is also a [[lough]]"
            raise WatersError(message)
    kept: dict[Cell, str] = {}
    for keep in waters.keeps:
        cell = crop.cell_containing(keep.point)
        if cell is None:
            message = f"[[keep]] {keep.id}: the point is outside the crop"
            raise WatersError(message)
        kept.setdefault(cell, f"keep {keep.id}")
    for name, point in sorted(locations.items()):
        cell = crop.cell_containing(point)
        if cell is not None:
            kept.setdefault(cell, f"location {name}")
    plan = decide_water(grid.terrain, tidal, loughs, kept)
    plan.sea_entries = sea_entries
    return plan


def apply_plan(terrain: Sequence[Sequence[int]], plan: WaterPlan) -> list[list[int]]:
    """The terrain after the plan."""
    rows = [list(row) for row in terrain]
    for (column, row), terrain_class in plan.change.items():
        rows[row][column] = terrain_class
    return rows


def water_rows(terrain: Sequence[Sequence[int]], plan: WaterPlan) -> list[list[int]]:
    """The mask: the new terrain class where a cell changes, UNCHANGED everywhere else."""
    rows = [[UNCHANGED] * len(row) for row in terrain]
    for (column, row), terrain_class in plan.change.items():
        rows[row][column] = terrain_class
    return rows
