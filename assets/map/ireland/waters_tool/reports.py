"""Water build orchestration, duplicate-course detection, reports, and proposal generation."""

from __future__ import annotations

import collections
import math
import re
from collections.abc import Callable, Iterable, Sequence
from dataclasses import replace
from itertools import pairwise

from .drainage import (
    BuildResult,
    Drainage,
    MapGrid,
    Surveys,
    _plan_for,
    apply_plan,
    drained_areas,
    water_rows,
)
from .features import Contest, Network, Outline, Seg
from .model import (
    GROUND_M_PER_DEGREE,
    LAKE,
    LOUGH_MIN_KM2,
    NAMES,
    PROPOSE_LENGTH_M,
    PROPOSE_ORDER,
    SEA,
    TIER1_KM2,
    TIER2_KM2,
    Cell,
    LatLon,
    Terrain,
    WatersError,
    cover_cells,
    ground_m,
)
from .network import Graph, _cleaned, build_network, prepare_graph
from .output import (
    WaterPlan,
    decide_water,
    format_problems,
    rivers_toml,
    stretch_widths,
    write_loughs_without_lake_as_rivers,
)
from .schema import RiverDef, Settings, Waters, toml_text


def build_waters(  # noqa: PLR0913 -- the list, the surveys, the map and the optional inputs of one build
    waters: Waters,
    surveys: Surveys,
    grid: MapGrid,
    locations: dict[str, LatLon] | None = None,
    waters_sha: str = "",
    area_source: Callable[[Graph, Network], Drainage] | None = None,
) -> BuildResult:
    """`build`: the cells, the network, the widths and the report, from plain values. The same inputs give the same text."""
    plan = _plan_for(waters, surveys, grid, locations or {})
    final = Terrain(grid.crop, apply_plan(grid.terrain, plan))
    reservoir_lakes = frozenset(r.source for r in waters.reservoirs)
    graph = prepare_graph(surveys.rivers, final, waters.corrections)
    network = build_network(
        surveys.rivers,
        waters.rivers,
        final,
        waters.settings,
        waters.corrections,
        reservoir_lakes,
        graph=graph,
    )
    write_loughs_without_lake_as_rivers(network, final, waters, surveys.lakes)
    drainage = (
        area_source(graph, network)
        if area_source
        else drained_areas(graph, network, grid.elevation, final.rows, grid.crop)
    )
    areas = drainage.areas
    widths = stretch_widths(network, areas, waters.settings, surveys.tidal, waters.corrections)
    problems = format_problems(waters, network, widths, final)
    if problems:
        message = (
            "the network breaks the river format (CK-347 rules 2 and 3), nothing written: "
            + "; ".join(problems)
        )
        raise WatersError(message)
    text = rivers_toml(waters, network, widths, waters_sha)
    report = waters_report(
        waters, surveys, grid, plan, network, areas, widths, locations or {}, waters_sha, drainage
    )
    return BuildResult(text, water_rows(grid.terrain, plan), report, network, plan, drainage)


def _cells(cells: Iterable[Cell], terrain: dict[Cell, int] | None = None) -> str:
    """Cells as `column,row` (from the crop's top-left corner), in row then column order; with `terrain`, `column,row=terrain`."""
    ordered = sorted(cells, key=lambda c: (c[1], c[0]))
    if terrain is None:
        return " ".join(f"{c},{r}" for c, r in ordered)
    return " ".join(f"{c},{r}={NAMES[terrain[(c, r)]]}" for c, r in ordered)


def _by_terrain(cells: Iterable[int]) -> str:
    counts = collections.Counter(cells)
    return ", ".join(f"{counts[i]} {NAMES[i]}" for i in range(len(NAMES)) if counts[i]) or "none"


def _sea_entries_report(waters: Waters, grid: MapGrid, plan: WaterPlan) -> list[str]:
    """Rule 13: each `[[sea]]` entry's cells that become sea (by the terrain they were), its cells that are not joined, its kept cells,
    and whether it changes nothing."""
    out: list[str] = []
    for entry in waters.seas:
        cells = plan.sea_entries.get(entry.name, frozenset())
        became = {c for c in cells if c in plan.sea_new}
        unjoined = {c for c in cells if c in plan.tidal_unjoined}
        kept = {c for c in cells if c in plan.kept and grid.terrain[c[1]][c[0]] not in (SEA, LAKE)}
        how = f"outline {entry.source}" if entry.source else f"{len(entry.points)} points"
        out.append(f"- {entry.name} ({how}): {len(cells)} cells: {entry.reason}")
        out.append(
            f"  - become sea: {len(became)} cells ({_by_terrain(plan.sea_new_from[c] for c in became)})"
        )
        if became:
            out.append(f"  - cells and the terrain they were: {_cells(became, plan.sea_new_from)}")
        out.append(f"  - not joined to the sea: {len(unjoined)} cells")
        if unjoined:
            out.append(f"  - not joined: {_cells(unjoined)}")
        out.append(f"  - kept (a location or a [[keep]] holds them): {len(kept)} cells")
        if kept:
            out.append(f"  - kept cells: {_cells(kept)}")
        if not became:
            out.append("  - this entry changes nothing")
    return out


def _contests_report(network: Network) -> list[str]:
    """Rule 7: for each river, the lines it lists (by its water body, or by its name) that another river has, with their length."""
    out: list[str] = []
    by_other: dict[str, list[Contest]] = collections.defaultdict(list)
    for contest in network.contests:
        by_other[contest.other].append(contest)
    for other, contests in sorted(by_other.items()):
        total = sum(c.seg.length_m for c in contests) / 1000.0
        out.append(f"- river {other}: {len(contests)} lines, {total:.2f} km, are another river's")
        out += [
            f"  - {c.seg.label()}: {c.seg.length_m / 1000.0:.2f} km, river {c.river} has it by its {c.how}"
            for c in sorted(contests, key=lambda c: (c.river, c.seg.code))
        ]
    return out


TWICE_APART_M = 25.0

TWICE_LENGTH_M = 300.0

TWICE_BIN_DEGREES = 0.002  # the grid the candidate segments are found in; its padding exceeds 25 m at every latitude of the island

TWICE_PAD_DEGREES = 0.0005

Flat = tuple[float, float]


def _within(start: float, slope: float, low: float, high: float) -> tuple[float, float] | None:
    """The parameters t at which `low <= start + slope * t <= high`, as an interval, or None."""
    if abs(slope) < 1e-12:  # noqa: PLR2004 -- a line parallel to the bound
        return (-math.inf, math.inf) if low <= start <= high else None
    first, second = (low - start) / slope, (high - start) / slope
    return (min(first, second), max(first, second))


def _meet(
    a: tuple[float, float] | None, b: tuple[float, float] | None
) -> tuple[float, float] | None:
    if a is None or b is None:
        return None
    low, high = max(a[0], b[0]), min(a[1], b[1])
    return (low, high) if low <= high else None


def _near_interval(
    start: Flat, finish: Flat, b_start: Flat, b_finish: Flat
) -> tuple[float, float] | None:
    """The part of a line segment (parameters 0 to 1) that lies within 25 m of another segment, exactly: the segment's intersection with
    the capsule round the other (a strip along it and a disc at each end), which is one interval because the capsule is convex."""
    d_x, d_y = finish[0] - start[0], finish[1] - start[1]
    parts: list[tuple[float, float]] = []
    for centre in (b_start, b_finish):
        o_x, o_y = start[0] - centre[0], start[1] - centre[1]
        a = d_x * d_x + d_y * d_y
        b = 2 * (o_x * d_x + o_y * d_y)
        c = o_x * o_x + o_y * o_y - TWICE_APART_M**2
        if a > 0 and (disc := b * b - 4 * a * c) >= 0:
            root = math.sqrt(disc)
            parts.append(((-b - root) / (2 * a), (-b + root) / (2 * a)))
    length = math.hypot(b_finish[0] - b_start[0], b_finish[1] - b_start[1])
    if length > 0:
        e_x, e_y = (b_finish[0] - b_start[0]) / length, (b_finish[1] - b_start[1]) / length
        o_x, o_y = start[0] - b_start[0], start[1] - b_start[1]
        along = _within(o_x * e_x + o_y * e_y, d_x * e_x + d_y * e_y, 0.0, length)
        across = _within(
            o_y * e_x - o_x * e_y, d_y * e_x - d_x * e_y, -TWICE_APART_M, TWICE_APART_M
        )
        if (strip := _meet(along, across)) is not None:
            parts.append(strip)
    if not parts:
        return None
    return _meet((min(p[0] for p in parts), max(p[1] for p in parts)), (0.0, 1.0))


def _ground_from(origin: LatLon, scale: float, point: LatLon) -> Flat:
    """A point in ground metres from `origin` on the local scale (the mean latitude of the segment, as `ground_m` measures)."""
    return ((point[1] - origin[1]) * scale, (point[0] - origin[0]) * GROUND_M_PER_DEGREE)


def _bin_cells(a: LatLon, b: LatLon, pad: float) -> Iterable[tuple[int, int]]:
    """The grid cells a segment's box, padded by `pad` degrees, touches."""
    low_row = math.floor((min(a[0], b[0]) - pad) / TWICE_BIN_DEGREES)
    high_row = math.floor((max(a[0], b[0]) + pad) / TWICE_BIN_DEGREES)
    low_column = math.floor((min(a[1], b[1]) - pad) / TWICE_BIN_DEGREES)
    high_column = math.floor((max(a[1], b[1]) + pad) / TWICE_BIN_DEGREES)
    return (
        (column, row)
        for row in range(low_row, high_row + 1)
        for column in range(low_column, high_column + 1)
    )


def _union_length(intervals: Iterable[tuple[float, float]]) -> float:
    """The total length of a union of intervals."""
    covered, reach = 0.0, -math.inf
    for low, high in sorted(intervals):
        if high > max(low, reach):
            covered += high - max(low, reach)
        reach = max(reach, high)
    return covered


def _beside_totals(network: Network) -> dict[tuple[int, int], float]:
    """For each (stretch, other stretch), the metres of the stretch's own line that lie within 25 m of the other's line."""
    bins: dict[tuple[int, int], list[tuple[int, LatLon, LatLon]]] = collections.defaultdict(list)
    for index, stretch in enumerate(network.stretches):
        for first, last in pairwise(stretch.points):
            for key in _bin_cells(first, last, 0.0):
                bins[key].append((index, first, last))
    totals: dict[tuple[int, int], float] = collections.defaultdict(float)
    for index, stretch in enumerate(network.stretches):
        for first, last in pairwise(stretch.points):
            scale = math.cos(math.radians((first[0] + last[0]) / 2)) * GROUND_M_PER_DEGREE
            start, finish = _ground_from(first, scale, first), _ground_from(first, scale, last)
            found: dict[int, list[tuple[float, float]]] = collections.defaultdict(list)
            seen: set[tuple[int, LatLon, LatLon]] = set()
            for key in _bin_cells(first, last, TWICE_PAD_DEGREES):
                for candidate in bins.get(key, ()):
                    if candidate[0] == index or candidate in seen:
                        continue
                    seen.add(candidate)
                    other, b_first, b_last = candidate
                    if (
                        near := _near_interval(
                            start,
                            finish,
                            _ground_from(first, scale, b_first),
                            _ground_from(first, scale, b_last),
                        )
                    ) is not None:
                        found[other].append(near)
            share = ground_m(first, last)
            for other, intervals in found.items():
                totals[(index, other)] += _union_length(intervals) * share
    return totals


def courses_built_twice(network: Network) -> list[tuple[str, str, float]]:
    """Rule 9: every pair of stretches that run within 25 m of each other for 300 m or more, with that length, longest first. Distance is
    local ground distance (each segment measured on the scale of its own latitude, as `ground_m` does). For each segment of a stretch
    the part within 25 m of each other stretch is found exactly, where the segment enters and leaves the band round that stretch's line
    segments, and the lengths are summed: so a course's vertices do not change what it is credited. The length for a pair is the
    lesser of what each stretch runs beside the other."""
    beside = _beside_totals(network)
    pairs = []
    for (first, second), length_first in beside.items():
        if first < second:
            length = min(length_first, beside.get((second, first), 0.0))
            if length >= TWICE_LENGTH_M:
                pairs.append((network.stretches[first].id, network.stretches[second].id, length))
    return sorted(pairs, key=lambda item: (-item[2], item[0], item[1]))


def _twice_report(network: Network) -> list[str]:
    """Rule 9: the section "Courses built twice": information, not a refusal."""
    found = courses_built_twice(network)
    out = [f"- {a} and {b}: about {length:.0f} m side by side" for a, b, length in found] or [
        "- none"
    ]
    out.append(
        f"- total: {len(found)} pairs, about {sum(length for _, _, length in found) / 1000.0:.2f} km"
    )
    return out


def waters_report(  # noqa: PLR0912, PLR0913, PLR0915 -- one section after another, from one build
    waters: Waters,
    surveys: Surveys,
    grid: MapGrid,
    plan: WaterPlan,
    network: Network,
    areas: dict[str, tuple[float, float]],
    widths: dict[str, tuple[float, float]],
    locations: dict[str, LatLon],
    waters_sha: str,
    drainage: Drainage | None = None,
) -> str:
    """`waters-report.md`: what slice 4 puts before the owner."""
    out = [
        "# Waters report",
        "",
        f"Built from waters.toml (sha256 {waters_sha or 'not given'}). Nothing in Ireland's committed map data has changed.",
        "A cell is written `column,row` from the crop's top-left corner (the pixel of `water.png`); `column,row=terrain` is the terrain it takes or had.",
        "",
    ]
    out += ["## Surveys used", ""]
    out += [
        f"- {layer['title']}: {layer['features']} features, read {layer['day']}, sha256 {layer['sha256']}, {layer['licence']}"
        for layer in surveys.layers
    ] or ["- (none recorded)"]
    out += ["", "## Rivers", ""]
    by_river = collections.defaultdict(list)
    for stretch in network.stretches:
        by_river[stretch.river].append(stretch)
    for river in waters.rivers:
        stretches = by_river.get(river.id, [])
        if not stretches:
            continue
        mouth = max(stretches, key=lambda s: areas[s.id][1])
        length = sum(s.length_m for s in stretches) / 1000.0
        out.append(
            f"- **{river.name}** ({river.id}): tier {river.tier}, {len(stretches)} stretches, {length:.1f} km, drains {areas[mouth.id][1]:.0f} km2, {widths[mouth.id][1]:.1f} m wide at its mouth"
        )
        for correction in waters.corrections:
            if correction.river == river.id:
                out.append(f"  - correction {correction.describe()}")
    if drainage is not None and drainage.ground:
        out += [
            "",
            "## Drained area",
            "",
            f"- ground that is not sea: {drainage.ground:.0f} km2, of which {drainage.collected:.0f} km2 reaches a surveyed line, "
            f"{drainage.to_sea:.0f} km2 goes straight to the sea and {drainage.off_edge:.0f} km2 leaves the crop's edge over land",
        ]
    out += ["", "## Sea", ""]
    estuaries = collections.defaultdict(list)
    for cell, name in plan.sea_new.items():
        estuaries[name].append(cell)
    for name, cells in sorted(estuaries.items()):
        out.append(
            f"- {name}: {len(cells)} cells ({_by_terrain(plan.sea_new_from[c] for c in cells)})"
        )
        out.append(f"  - cells and the terrain they were: {_cells(cells, plan.sea_new_from)}")
    if not estuaries:
        out.append("- no cell becomes sea")
    out.append(
        f"- tidal cells left as river because they are not joined to the sea: {len(plan.tidal_unjoined)}"
    )
    unjoined = collections.defaultdict(list)
    for cell, name in plan.tidal_unjoined.items():
        unjoined[name].append(cell)
    out += [f"  - {name}: {_cells(cells)}" for name, cells in sorted(unjoined.items())]
    out.append(
        f"- sea cells already in the map that are cut off from the open sea: {len(plan.sea_cut_off)}"
    )
    if plan.sea_cut_off:
        out.append(f"  - cells: {_cells(plan.sea_cut_off)}")
    out += ["", "## Sea added by the owner", ""]
    out += _sea_entries_report(waters, grid, plan) or ["- no [[sea]] entry"]
    out += ["", "## Lines two rivers' entries both reach", ""]
    out += _contests_report(network) or ["- none"]
    out += ["", "## Courses built twice", ""]
    out += _twice_report(network)
    out += ["", "## Loughs", ""]
    for lough in waters.loughs:
        out.append(
            f"- {lough.name} ({lough.mode}): {plan.lough_cells[lough.name]} cells in the survey, {len(plan.lough_new[lough.name])} become lough"
        )
        if plan.lough_new[lough.name]:
            out.append(f"  - cells that become lough: {_cells(plan.lough_new[lough.name])}")
        returned = plan.returned_by[lough.name]
        if lough.mode == "redrawn":
            out.append(
                f"  - returned to land: {len(returned)} cells ({_by_terrain(plan.returned[c] for c in returned)})"
            )
            if returned:
                out.append(
                    f"  - returned cells and the land each takes: {_cells(returned, plan.returned)}"
                )
        kept = plan.kept_by[lough.name]
        if lough.keep_existing:
            out.append(f"  - kept by keep_existing: {len(kept)} cells: {lough.reason}")
            if kept:
                out.append(f"  - kept cells: {_cells(kept)}")
    for cell, why in sorted(plan.kept.items(), key=lambda item: (item[0][1], item[0][0])):
        changes = [
            words
            for words, cells in (
                ("become sea", plan.would_sea),
                ("become lough", plan.would_lough),
                ("been returned to land", plan.would_return),
            )
            if cell in cells
        ]
        if changes or why.startswith(
            "keep "
        ):  # a location is listed only where something would have changed
            out.append(
                f"- kept cell {cell}: {why}"
                + (f" (would have {' and '.join(changes)})" if changes else "")
            )
    out += ["", "## Reservoirs left out", ""]
    out += [f"- {r.name} ({r.source}): {r.reason}" for r in waters.reservoirs] or ["- none"]
    out += ["", "## Lough lines written as rivers (the map has no lough under them)", ""]
    out += [f"- {i}: {why}" for i, why in sorted(network.lough_as_river.items())] or ["- none"]
    out += ["", "## Added by the tool", ""]
    out += [f"- straight lough stretch: {i}" for i in network.straight_lough] or [
        "- no straight lough stretch"
    ]
    out += [
        f"- run to the open sea through sea cells: {i}, {length / 1000.0:.2f} km"
        for i, length in sorted(network.sea_runs.items())
    ] or ["- no run to the open sea"]
    if network.sea_runs:
        out.append(
            f"- {len(network.sea_runs)} runs added, the longest {max(network.sea_runs.values()) / 1000.0:.2f} km"
        )
    if locations:
        out += ["", "## Locations", ""]
        for name, point in sorted(locations.items()):
            cell = grid.crop.cell_containing(point)
            if cell is None:
                continue
            # only a cell the location itself keeps: where a [[keep]] holds the cell, removing the location changes nothing
            location_keeps = plan.kept.get(cell, "").startswith("location ")
            if location_keeps and (cell in plan.would_sea or cell in plan.would_lough):
                out.append(f"- {name} stands on a cell that would have become water, kept as it is")
            elif any(
                (cell[0] + d_c, cell[1] + d_r) in plan.change
                and plan.change[(cell[0] + d_c, cell[1] + d_r)] in (SEA, LAKE)
                for d_r in (-1, 0, 1)
                for d_c in (-1, 0, 1)
            ):
                out.append(f"- {name} stands beside a cell that becomes water")
    out += ["", "## What Northern Ireland lacks", ""]
    out += [f"- {line}" for line in surveys.missing] or ["- nothing recorded"]
    return "\n".join(out) + "\n"


RESERVOIR_WORDS = ("reservoir", " dam", "hmwb")

RESERVOIR_NAMES = (
    "poulaphouca",
    "pollaphuca",
    "inniscarra",
    "carrigadrohid",
    "carrigdrohid",
    "assaroe",
    "parteen",
    "leixlip",
    "golden falls",
)

OWNER_KEEPS = (
    (
        "island-iniscealtra",
        "Inis Cealtra, Lough Derg: the owner's edit island-iniscealtra makes the monastery's cell land",
        (52.91422, -8.44964),
    ),
    (
        "island-inisfallen",
        "Inisfallen, Lough Leane: the owner's edit island-inisfallen makes the monastery's cell land",
        (52.04671, -9.53495),
    ),
)

NEAGH_REASON = "the owner's edits lough-neagh-higher and lough-neagh-margin set the lough's higher level by hand"


def slug(name: str) -> str:
    """A river id from a survey name."""
    text = re.sub(r"[^a-z0-9]+", "-", name.casefold()).strip("-")
    return text[:40].strip("-") or "river"


def is_reservoir(name: str) -> bool:
    """Whether an outline's name says reservoir or dam, or is one design 4.7 names."""
    lowered = f" {name.casefold()}"
    return any(w in lowered for w in RESERVOIR_WORDS) or any(n in lowered for n in RESERVOIR_NAMES)


def tier_of(area_km2: float) -> int:
    """Tier 1 from 1,200 km2, tier 2 from 300 km2, otherwise tier 3."""
    return 1 if area_km2 >= TIER1_KM2 else 2 if area_km2 >= TIER2_KM2 else 3


def unique_id(base: str, used: set[str]) -> str:
    """A river id not yet used: the base, or the base with a number."""
    identifier, number = base, 1
    while identifier in used:
        number += 1
        identifier = f"{base[:36]}-{number}"
    return identifier


def candidate_rivers(segments: Sequence[Seg]) -> list[RiverDef]:
    """Rivers of the Irish survey with 15 km or more at order 5 and above, and Northern Ireland's water bodies with a line of
    order 5 or above (each a river with an empty name). `segments` are the lines of rule 7 (`pair_surveys`): a line of both surveys
    counts for the river of its Irish name where that river is proposed, and otherwise for its water body; a water body left with
    no line of its own is not proposed."""
    length: collections.Counter[str] = collections.Counter()
    for seg in segments:
        if seg.name and seg.irish and seg.epa_order >= PROPOSE_ORDER:
            length[seg.name] += round(seg.length_m)
    rivers: list[RiverDef] = []
    for name in sorted(n for n, m in length.items() if m >= PROPOSE_LENGTH_M):
        rivers.append(
            RiverDef(unique_id(slug(name), {r.id for r in rivers}), name, 3, epa_names=(name,))
        )
    proposed = {r.name for r in rivers}
    bodies = sorted(
        {
            s.water_body
            for s in segments
            if s.source in ("ni", "both")
            and s.water_body
            and s.ni_order >= PROPOSE_ORDER
            and s.name not in proposed
        }
    )
    for code in bodies:
        identifier = unique_id(f"ni-{slug(code)[-30:]}", {r.id for r in rivers})
        rivers.append(RiverDef(identifier, "", 3, rwb_codes=(code,)))
    return rivers


def propose_waters(  # noqa: PLR0912, PLR0915 -- one rule from the surveys to the text of the list
    surveys: Surveys,
    grid: MapGrid,
    settings: Settings | None = None,
    area_source: Callable[[Graph, Network], Drainage] | None = None,
) -> str:
    """`propose`: a first `waters.toml` by the rule the mock-ups used, for the owner to cut and add to."""
    settings = settings or Settings()
    tidal: dict[Cell, str] = {}
    for outline in sorted(surveys.tidal, key=lambda o: (o.name, o.code)):
        for cell in sorted(cover_cells(outline.polygons, grid.crop)):
            tidal.setdefault(cell, outline.name)
    plan = decide_water(grid.terrain, tidal, [], {})
    final = Terrain(grid.crop, apply_plan(grid.terrain, plan))
    paired = _cleaned(surveys.rivers)
    candidates = candidate_rivers(paired)
    graph = prepare_graph(surveys.rivers, final)
    added: dict[str, str] = {}
    segments_added: dict[str, list[str]] = {}
    tried: set[tuple[str, str]] = set()
    while True:
        network = build_network(
            surveys.rivers, candidates, final, settings, (), frozenset(), tolerant=True, graph=graph
        )
        listed = {value for river in candidates for value in (*river.epa_names, *river.rwb_codes)}
        wanted: dict[tuple[str, str], str] = {}
        for river, found in sorted(network.blockers.items()):
            for (
                blocker
            ) in found:  # every river that ends at a line is weighed, whatever else it ends at
                if blocker not in tried and (blocker[0] == "segments" or blocker[1] not in listed):
                    wanted.setdefault(
                        blocker, river
                    )  # two rivers at one line: the first by id has it
        if not wanted:
            break
        tried.update(wanted)
        for (kind, value), river in sorted(wanted.items()):
            if kind == "segments":
                # rule 14: a line with neither a name nor a water body is listed in the segments of the river that ends at it
                position = next(i for i, r in enumerate(candidates) if r.id == river)
                candidates[position] = replace(
                    candidates[position], segments=(*candidates[position].segments, value)
                )
                segments_added.setdefault(river, []).append(value)
                continue
            used = {r.id for r in candidates}
            base = slug(value) if kind == "epa_names" else f"ni-{slug(value)[-30:]}"
            identifier = unique_id(base, used)
            candidates.append(
                RiverDef(
                    identifier,
                    value if kind == "epa_names" else "",
                    3,
                    epa_names=(value,) if kind == "epa_names" else (),
                    rwb_codes=(value,) if kind == "rwb_codes" else (),
                )
            )
            added[identifier] = f"added so that {river} reaches the sea"
    areas = (
        area_source(graph, network)
        if area_source
        else drained_areas(graph, network, grid.elevation, final.rows, grid.crop)
    ).areas
    tiers = {
        r.id: tier_of(
            max((areas[s.id][1] for s in network.stretches if s.river == r.id), default=0.0)
        )
        for r in candidates
    }
    chosen = {
        value
        for river in candidates
        for value in (*river.epa_names, *river.rwb_codes, *river.segments)
    }
    near: set[Cell] = set()
    for seg in paired:
        if (
            (seg.name in chosen)
            or (seg.water_body in chosen)
            or any(c in chosen for c in seg.codes)
        ):
            for point in seg.points:
                cell = grid.crop.cell_containing(point)
                if cell is not None:
                    near.update(
                        (cell[0] + d_c, cell[1] + d_r) for d_r in (-1, 0, 1) for d_c in (-1, 0, 1)
                    )
    lakes_today = {
        (c, r) for r, row in enumerate(grid.terrain) for c, value in enumerate(row) if value == LAKE
    }
    lines = [
        "# waters.toml: the hand-kept list of Ireland's rivers and loughs, proposed by `import_waters.py propose`.",
        "# The owner cuts and adds to it (slice 4). Northern Ireland's rivers have no names in the survey: fill each `name` in before building.",
        "",
        "[settings]",
        f"a = {settings.a}",
        f"b = {settings.b}",
        f"simplify_m = {settings.simplify_m}",
        f"tier_steps = [{', '.join(str(s) for s in settings.tier_steps)}]",
    ]
    for river in candidates:
        if river.id in added:
            lines += ["", f"# {added[river.id]}"]
        if river.id in segments_added:
            count = len(segments_added[river.id])
            lines += [
                "",
                f"# {count} segment{'s' if count != 1 else ''} with no name and no water body added so that it reaches the sea",
            ]
        lines += [
            "",
            f"# drains about {max((areas[s.id][1] for s in network.stretches if s.river == river.id), default=0.0):.0f} km2"
            if river.id not in network.failed
            else f"# not built: {network.failed[river.id]}",
        ]
        lines += [
            "[[river]]",
            f"id = {toml_text(river.id)}",
            f"name = {toml_text(river.name)}",
            f"tier = {tiers[river.id]}",
        ]
        parts = [
            f"{key} = [{', '.join(toml_text(v) for v in values)}]"
            for key, values in (
                ("epa_names", river.epa_names),
                ("rwb_codes", river.rwb_codes),
                ("segments", river.segments),
            )
            if values
        ]
        lines.append(f"source = {{ {', '.join(parts)} }}")
    loughs: list[tuple[Outline, str, bool]] = []
    reservoirs = []
    lake_cells = {o.code: cover_cells(o.polygons, grid.crop) for o in surveys.lakes}
    for outline in sorted(surveys.lakes, key=lambda o: (o.name, o.code)):
        cells = lake_cells[outline.code]
        if not cells:
            continue
        if is_reservoir(outline.name):
            reservoirs.append(outline)
        elif cells & lakes_today:  # rule 5: a lough that overlaps lake cells the map has is redrawn
            loughs.append((outline, "redrawn", "neagh" in outline.name.casefold()))
        elif outline.area_km2 >= LOUGH_MIN_KM2 and cells & near:
            loughs.append((outline, "added", False))
    loughs.sort(key=lambda item: (item[0].name, item[0].code))
    for outline, mode, neagh in loughs:
        lines += [
            "",
            "[[lough]]",
            f"name = {toml_text(outline.name)}",
            f"source = {toml_text(outline.code)}",
            f"mode = {toml_text(mode)}",
        ]
        if neagh:
            lines += ["keep_existing = true", f"reason = {toml_text(NEAGH_REASON)}"]
    for keep_id, reason, point in OWNER_KEEPS:
        lines += [
            "",
            "[[keep]]",
            f"id = {toml_text(keep_id)}",
            f"reason = {toml_text(reason)}",
            f"point = [{point[0]}, {point[1]}]",
        ]
    for outline in reservoirs:
        lines += [
            "",
            "[[reservoir]]",
            f"name = {toml_text(outline.name)}",
            f"source = {toml_text(outline.code)}",
            'reason = "to be checked"',
        ]
    return "\n".join(lines) + "\n"
