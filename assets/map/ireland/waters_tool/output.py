"""River widths, rivers.toml formatting, water cell decisions, and mask rendering."""

from __future__ import annotations

import math
from collections.abc import Sequence
from dataclasses import dataclass, field
from itertools import pairwise

from .features import Network, Outline, Stretch
from .model import (
    BLACK,
    FIXED_UNITS_PER_CELL,
    GROUND_M_PER_DEGREE,
    LAKE,
    MAX_ID_LENGTH,
    MAX_TIDAL_WIDTH_M,
    MAX_WIDTH_M,
    MIN_WIDTH_M,
    RGB,
    SEA,
    STRETCH_ID,
    Cell,
    LatLon,
    Polygon,
    Terrain,
    WatersError,
    cover_cells,
    fixed_point,
    flood,
)
from .schema import Correction, Settings, Waters, toml_text


def width_of(area_km2: float, a: float, b: float) -> float:
    """Design 4.5: a x area^b metres."""
    return a * area_km2**b


def final_width(width: float) -> float:
    """A width to a tenth of a metre, never below 0.5 m (so it is above zero, format rule 2)."""
    return max(MIN_WIDTH_M, round(width, 1))


def polygon_mean_width_m(polygon: Polygon) -> float:
    """A tidal outline's mean width: twice its area over its perimeter, shell and holes, in metres."""
    mean = math.radians(
        sum(p[0] for ring in polygon for p in ring) / max(1, sum(len(r) for r in polygon))
    )
    area = perimeter = 0.0
    for index, ring in enumerate(polygon):
        flat = [
            (p[1] * math.cos(mean) * GROUND_M_PER_DEGREE, p[0] * GROUND_M_PER_DEGREE) for p in ring
        ]
        shoelace = (
            abs(
                sum(
                    a[0] * b[1] - b[0] * a[1]
                    for a, b in zip(flat, [*flat[1:], flat[0]], strict=True)
                )
            )
            / 2
        )
        area += shoelace if index == 0 else -shoelace
        perimeter += sum(math.dist(a, b) for a, b in zip(flat, [*flat[1:], flat[0]], strict=True))
    return 2 * area / perimeter if perimeter else 0.0


def point_in_polygon(point: LatLon, polygon: Polygon) -> bool:
    """Even-odd containment over every ring."""
    inside = False
    for ring in polygon:
        for (lat_0, lon_0), (lat_1, lon_1) in zip(ring, [*ring[1:], ring[0]], strict=True):
            if (lat_0 > point[0]) != (lat_1 > point[0]) and point[1] < lon_0 + (
                point[0] - lat_0
            ) * (lon_1 - lon_0) / (lat_1 - lat_0):
                inside = not inside
    return inside


def tidal_width(stretch: Stretch, tidal: Sequence[Outline]) -> float:
    """The width of the surveyed tidal outline round the stretch's middle point, at most 800 m; 0 where there is none."""
    middle = stretch.points[len(stretch.points) // 2]
    for outline in tidal:
        for polygon in outline.polygons:
            if point_in_polygon(middle, polygon):
                return min(MAX_TIDAL_WIDTH_M, polygon_mean_width_m(polygon))
    return 0.0


def stretch_widths(
    network: Network,
    areas: dict[str, tuple[float, float]],
    settings: Settings,
    tidal: Sequence[Outline],
    corrections: Sequence[Correction],
) -> dict[str, tuple[float, float]]:
    """Rule 8: each stretch's two widths, a tidal stretch at least as wide as its outline, then the corrections."""
    widths: dict[str, tuple[float, float]] = {}
    for stretch in network.stretches:
        first, last = (width_of(a, settings.a, settings.b) for a in areas[stretch.id])
        if stretch.kind == "tidal":
            floor = tidal_width(stretch, tidal)
            first, last = max(first, floor), max(last, floor)
        for correction in corrections:
            if correction.river != stretch.river or correction.stretch not in (None, stretch.id):
                continue
            if correction.width_m is not None:
                first, last = correction.width_m
            elif correction.width_factor is not None:
                first, last = first * correction.width_factor, last * correction.width_factor
        widths[stretch.id] = (final_width(first), final_width(last))
    return widths


def rivers_toml(
    waters: Waters, network: Network, widths: dict[str, tuple[float, float]], waters_sha: str
) -> str:
    """The network in the new format: fixed order, five decimals for points, one for widths."""
    steps = ", ".join(str(s) for s in waters.settings.tier_steps)
    lines = [
        "# Built by assets/map/ireland/import_waters.py from waters.toml; do not edit it, change waters.toml and build again.",
        f"# waters.toml sha256 {waters_sha}",
        "format = 2",
        "",
        "[tiers]",
        f"show_from_step = [{steps}]",
    ]
    by_id = {r.id: r for r in waters.rivers}
    for identifier in network.rivers:
        river = by_id[identifier]
        lines += [
            "",
            "[[river]]",
            f"id = {toml_text(river.id)}",
            f"name = {toml_text(river.name)}",
            f"tier = {river.tier}",
        ]
    for stretch in network.stretches:
        first, last = widths[stretch.id]
        lines += [
            "",
            "[[stretch]]",
            f"id = {toml_text(stretch.id)}",
            f"river = {toml_text(stretch.river)}",
            f"kind = {toml_text(stretch.kind)}",
        ]
        lines += [f"width_m = [{first:.1f}, {last:.1f}]", f"ends = {toml_text(stretch.ends)}"]
        if stretch.note:
            lines.append(f"note = {toml_text(stretch.note)}")
        lines.append("points = [")
        lines += [f"  [{lat:.5f}, {lon:.5f}]," for lat, lon in stretch.points]
        lines.append("]")
    return "\n".join(lines) + "\n"


def lough_has_lake(points: Sequence[LatLon], terrain: Terrain) -> bool:
    """Format rule 3, as the loader does it on the written points: each end projected to fixed point first, the midpoint the
    integer mean of the two (rounded down), and its cell a lake cell."""
    origin = terrain.crop.origin
    for first, second in pairwise(points):
        (x_0, y_0), (x_1, y_1) = fixed_point(first), fixed_point(second)
        mid_x, mid_y = (x_0 + x_1) // 2, (y_0 + y_1) // 2
        if terrain.is_lake(
            (mid_x // FIXED_UNITS_PER_CELL - origin[0], mid_y // FIXED_UNITS_PER_CELL - origin[1])
        ):
            return True
    return False


def _lough_line_reason(
    code: str, outline: Outline | None, listed: set[str], terrain: Terrain
) -> str:
    """Why one survey lake code of a lough line has no lough under the line (rule 11, r4), with its name and detail."""
    if outline is None:
        return f"the survey gives the line no lake outline (lake code {code})"
    label = f"{outline.name} ({outline.code})"
    if outline.code not in listed:
        return (
            f"its lake has an outline that is not in the list: {label}, {outline.area_km2:.2f} km2"
        )
    cells = cover_cells(outline.polygons, terrain.crop)
    if any(terrain.is_lake(c) for c in cells):
        return f"its lough is in the list and on the map, but no written segment midpoint of this stretch is in a lake cell: {label}"
    return f"its lough is in the list, but no cell of it is lake on the map: {label}, its outline covers {len(cells)} cells"


def write_loughs_without_lake_as_rivers(
    network: Network, terrain: Terrain, waters: Waters, lakes: Sequence[Outline]
) -> None:
    """Rule 7 (r4): a stretch is a lough only where the map has the lough under it. A stretch the survey marks as a lough line,
    with no segment midpoint in a lake cell of the terrain the mask will make, is written as a river (ends, id and neighbours
    unchanged) and `network.lough_as_river` gives its reason: no survey outline; an outline not in the list; or the lough is on
    the map and no written segment midpoint of the stretch is in a lake cell."""
    by_code = {o.code: o for o in lakes}
    listed = {lough.source for lough in waters.loughs}
    for stretch in network.stretches:
        if stretch.kind != "lough" or lough_has_lake(stretch.points, terrain):
            continue
        codes = sorted({e.seg.lake_code for e in stretch.edges if e.seg.lake_code})
        parts = [_lough_line_reason(code, by_code.get(code), listed, terrain) for code in codes]
        if not codes:
            parts = ["the survey gives the line no lake outline (it has no lake code)"]
        elif any(not e.seg.lake_code for e in stretch.edges):
            parts.append("some of its segments carry no lake code")
        reason = "; ".join(parts)
        stretch.kind = "river"
        stretch.note = "the survey marks this line as a lough, but the map has no lough under it: written as a river"
        network.lough_as_river[stretch.id] = f"river {stretch.river}: {reason}"


def format_problems(  # noqa: PLR0912 -- one check after another, each naming the river and stretch
    waters: Waters,
    network: Network,
    widths: dict[str, tuple[float, float]],
    terrain: Terrain,
) -> list[str]:
    """What is wrong with a built network under CK-347's format rules 2 and 3, on the final terrain and as it will be written
    (thinned, rounded, corrected): one message per problem, each naming the river and the stretch. Empty when it is valid."""
    problems: list[str] = []
    by_id = {s.id: s for s in network.stretches}
    for river in waters.rivers:
        if not any(s.river == river.id for s in network.stretches):
            problems.append(f"river {river.id}: it has no stretch (a river with none is refused)")
    for stretch in network.stretches:
        where = f"river {stretch.river}, stretch {stretch.id}"
        if not STRETCH_ID.fullmatch(stretch.id):
            problems.append(f"{where}: the id is not 1 to {MAX_ID_LENGTH} of a-z, 0-9 and -")
        for width in widths[stretch.id]:
            if not 0 < width <= MAX_WIDTH_M:
                problems.append(
                    f"{where}: width {width:.1f} m is not above 0 and at most {MAX_WIDTH_M:g} m"
                )
                break
        points = stretch.points
        if len(points) < 2:  # noqa: PLR2004
            problems.append(f"{where}: it has fewer than two points")
            continue
        if any(terrain.crop.cell_containing(p) is None for p in points):
            problems.append(f"{where}: a point lies outside the crop")
        if any(fixed_point(a) == fixed_point(b) for a, b in pairwise(points)):
            problems.append(f"{where}: two consecutive points are the same fixed point")
        if stretch.kind == "lough" and not lough_has_lake(points, terrain):
            problems.append(
                f"{where}: it is a lough stretch but no segment midpoint lies in a lake cell of the final terrain "
                f"(survey lake {', '.join(sorted({e.seg.lake_code for e in stretch.edges if e.seg.lake_code})) or 'none'})"
            )
        if stretch.ends == "sea":
            if not terrain.open_sea(points[-1]):
                problems.append(f"{where}: its sea end is not in open sea")
        elif stretch.ends not in by_id or stretch.ends == stretch.id:
            problems.append(f"{where}: it ends at {stretch.ends!r}, which is not another stretch")
        elif fixed_point(points[-1]) != fixed_point(by_id[stretch.ends].points[0]):
            problems.append(f"{where}: its last point is not the first point of {stretch.ends}")
    for stretch in network.stretches:
        seen: set[str] = set()
        here = stretch
        while here.ends != "sea" and here.ends in by_id and here.id not in seen:
            seen.add(here.id)
            here = by_id[here.ends]
        if here.ends != "sea" and here.ends in by_id:
            problems.append(
                f"river {stretch.river}, stretch {stretch.id}: following its ends goes in a circle"
            )
    return problems


@dataclass(frozen=True)
class LoughCells:
    """A listed lough with the cells its survey outline covers."""

    name: str
    mode: str
    keep_existing: bool
    cells: frozenset[Cell]


@dataclass
class WaterPlan:
    """What rule 9 decided: the cells that change, and what the report says about them."""

    change: dict[Cell, int] = field(default_factory=dict)
    sea_new: dict[Cell, str] = field(default_factory=dict)
    sea_new_from: dict[Cell, int] = field(default_factory=dict)
    tidal_unjoined: dict[Cell, str] = field(default_factory=dict)
    sea_cut_off: set[Cell] = field(default_factory=set)
    lough_new: dict[str, set[Cell]] = field(default_factory=dict)
    lough_cells: dict[str, int] = field(default_factory=dict)
    returned: dict[Cell, int] = field(default_factory=dict)
    returned_by: dict[str, set[Cell]] = field(default_factory=dict)
    kept: dict[Cell, str] = field(default_factory=dict)
    kept_by: dict[str, set[Cell]] = field(default_factory=dict)
    would_sea: set[Cell] = field(default_factory=set)
    would_lough: set[Cell] = field(default_factory=set)
    would_return: set[Cell] = field(default_factory=set)
    sea_entries: dict[str, frozenset[Cell]] = field(
        default_factory=dict
    )  # each [[sea]] entry's cells (CK-354 rule 10)


def _nearest_land(terrain: Sequence[Sequence[int]], cell: Cell) -> int:
    """The terrain of the nearest cell that is land today, by the larger of the row and column distances; among cells equally
    near the first in row order, then in column order."""
    height, width = len(terrain), len(terrain[0])
    for radius in range(1, max(height, width)):
        for row in range(cell[1] - radius, cell[1] + radius + 1):
            for column in range(cell[0] - radius, cell[0] + radius + 1):
                if (
                    max(abs(row - cell[1]), abs(column - cell[0])) == radius
                    and 0 <= row < height
                    and 0 <= column < width
                    and terrain[row][column] not in (SEA, LAKE)
                ):
                    return terrain[row][column]
    message = f"no land anywhere to give cell {cell} back to"
    raise WatersError(message)


def decide_water(  # noqa: PLR0915 -- the sets of rule 9, then each cell decided once and what the report says about it
    terrain: Sequence[Sequence[int]],
    tidal: dict[Cell, str],
    loughs: Sequence[LoughCells],
    kept: dict[Cell, str] | None = None,
) -> WaterPlan:
    """Rule 9: the sea and the loughs, each cell decided once from every outline and every exception together."""
    kept = kept or {}
    height, width = len(terrain), len(terrain[0])

    def class_at(cell: Cell) -> int:
        return terrain[cell[1]][cell[0]]

    def inside(cell: Cell) -> bool:
        return 0 <= cell[0] < width and 0 <= cell[1] < height

    plan = WaterPlan()
    plan.kept = {c: why for c, why in kept.items() if inside(c)}
    old_sea = {(c, r) for r in range(height) for c in range(width) if terrain[r][c] == SEA}
    old_lake = {(c, r) for r in range(height) for c in range(width) if terrain[r][c] == LAKE}

    def reached_from_edge(candidates: set[Cell]) -> set[Cell]:
        border = {c for c in old_sea if c[0] in (0, width - 1) or c[1] in (0, height - 1)}
        return flood(border, lambda c: c in old_sea or c in candidates)

    land_tidal = {c for c in tidal if inside(c) and class_at(c) not in (SEA, LAKE)}
    candidates = land_tidal - set(plan.kept)
    reached = reached_from_edge(candidates)
    sea_new = candidates & reached
    plan.tidal_unjoined = {c: tidal[c] for c in sorted(candidates - reached)}
    plan.sea_cut_off = old_sea - reached
    plan.sea_new = {c: tidal[c] for c in sorted(sea_new)}
    plan.sea_new_from = {c: class_at(c) for c in sorted(sea_new)}
    surveyed_all: set[Cell] = set().union(*(lough.cells for lough in loughs)) if loughs else set()
    surveyed_redrawn: set[Cell] = (
        set().union(*(lough.cells for lough in loughs if lough.mode == "redrawn"))
        if loughs
        else set()
    )
    surveyed_kept: set[Cell] = (
        set().union(*(lough.cells for lough in loughs if lough.keep_existing)) if loughs else set()
    )
    patch_of: dict[Cell, int] = {}
    patches: list[set[Cell]] = []
    for cell in sorted(old_lake, key=lambda c: (c[1], c[0])):
        if cell not in patch_of:
            patch = flood({cell}, lambda c: c in old_lake)
            patches.append(patch)
            patch_of.update({c: len(patches) - 1 for c in patch})
    redrawn_patches = {i for i, p in enumerate(patches) if p & surveyed_redrawn}
    kept_patches = {i for i in redrawn_patches if patches[i] & surveyed_kept}
    giving_back: set[Cell] = set()
    for index in sorted(redrawn_patches - kept_patches):
        giving_back |= {c for c in patches[index] if c not in surveyed_all}
    returning = giving_back - set(plan.kept)
    plan.would_return = giving_back & set(plan.kept)
    water = {
        c
        for c in surveyed_all
        if inside(c) and class_at(c) not in (SEA, LAKE) and c not in sea_new and c not in plan.kept
    }
    for cell in sorted(sea_new):
        plan.change[cell] = SEA
    for cell in sorted(water):
        plan.change[cell] = LAKE
    for cell in sorted(returning):
        plan.returned[cell] = _nearest_land(terrain, cell)
        plan.change[cell] = plan.returned[cell]
    for lough in loughs:
        plan.lough_cells[lough.name] = len(lough.cells)
        plan.lough_new[lough.name] = {c for c in lough.cells if c in water}
        touched = {
            i for i in redrawn_patches if lough.mode == "redrawn" and patches[i] & lough.cells
        }
        plan.returned_by[lough.name] = {
            c for i in touched for c in patches[i] if c in plan.returned
        }
        plan.kept_by[lough.name] = {
            c for i in touched if lough.keep_existing for c in patches[i] if c not in surveyed_all
        }
    # what a kept cell would have become with its exception lifted: sea only where the tidal cell is joined to the open sea
    # (the kept cells counted as candidates), then lough where it is surveyed water and not sea
    kept_tidal = set(plan.kept) & land_tidal
    explicit = {c for c, why in plan.kept.items() if why.startswith("keep ")}
    if kept_tidal:
        # a [[keep]] cell lifted alone, and a location lifted with every [[keep]] still in force
        with_explicit_in_force = reached_from_edge(land_tidal - explicit)
        all_lifted = reached_from_edge(land_tidal)
        plan.would_sea = (kept_tidal & explicit & all_lifted) | (
            (kept_tidal - explicit) & with_explicit_in_force
        )
    else:
        plan.would_sea = set()
    plan.would_lough = {
        c
        for c in plan.kept
        if c in surveyed_all and class_at(c) not in (SEA, LAKE) and c not in plan.would_sea
    }
    return plan


def mask_cells(
    pixels: Sequence[Sequence[RGB]],
    keys: dict[str, RGB],
    paint: str,
    size: tuple[int, int] | None = None,
) -> list[list[bool]]:
    """The cells of a `water.png` mask that an edit painting `paint` covers: those whose pixel is that terrain's key colour.

    The image must be `size` (width, height) when it is given, and no colour may be anything but black and the terrain keys."""
    if BLACK in keys.values():
        message = "a terrain key is black, which the mask uses for 'no change'"
        raise WatersError(message)
    if paint not in keys:
        message = f"mask: paint {paint!r} is not a terrain with a key"
        raise WatersError(message)
    if size is not None and (len(pixels), len(pixels[0]) if pixels else 0) != (size[1], size[0]):
        message = f"mask is {len(pixels[0]) if pixels else 0} x {len(pixels)} pixels, the crop is {size[0]} x {size[1]}"
        raise WatersError(message)
    allowed = {BLACK, *keys.values()}
    for row in pixels:
        for pixel in row:
            if tuple(pixel) not in allowed:
                message = (
                    f"mask has the colour {tuple(pixel)}, which is neither black nor a terrain key"
                )
                raise WatersError(message)
    return [[tuple(pixel) == keys[paint] for pixel in row] for row in pixels]
