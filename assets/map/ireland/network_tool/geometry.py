"""Cell routing, terrain costs, projection, and course proposals for the travel network."""

import hashlib
import heapq
import importlib
import json
import math
import tomllib
from collections.abc import Callable, Hashable
from fractions import Fraction
from itertools import pairwise
from pathlib import Path
from typing import Any, TypeVar

Cell = tuple[int, int]

Grid = list[list[int]]

Land = list[list[bool]]

_TWO = 2

_COST_SCALE = 1_000_000

_MAX_LEVEL = 5

_MAX_LATITUDE = 90

_MAX_LONGITUDE = 180

_MIN_RIVER_WIDTH_M = 20

Key = TypeVar("Key", bound=Hashable)


def legal_course(land: Land, cells: list[Cell]) -> bool:
    """Check the mock-up's sixteen moves without changing the course."""

    def on_land(cell: Cell) -> bool:
        x, y = cell
        return 0 <= y < len(land) and 0 <= x < len(land[y]) and land[y][x]

    if not cells or not all(on_land(cell) for cell in cells):
        return False
    for (x, y), (nx, ny) in pairwise(cells):
        dx, dy = nx - x, ny - y
        if (abs(dx), abs(dy)) not in {(1, 0), (0, 1), (1, 1), (2, 1), (1, 2)}:
            return False
        middle: tuple[Cell, ...]
        if abs(dx) == _TWO:
            middle = ((x + dx // 2, y), (x + dx // 2, ny))
        elif abs(dy) == _TWO:
            middle = ((x, y + dy // 2), (nx, y + dy // 2))
        elif dx and dy:
            middle = ((nx, y), (x, ny))
        else:
            middle = ()
        if not all(on_land(cell) for cell in middle):
            return False
    return True


_MOVES = tuple(
    (dx, dy)
    for dx in range(-2, 3)
    for dy in range(-2, 3)
    if (abs(dx), abs(dy)) in {(1, 0), (0, 1), (1, 1), (2, 1), (1, 2)}
)

_DISTANCE = {(1, 0): 1000000, (0, 1): 1000000, (1, 1): 1414214, (2, 1): 2236068, (1, 2): 2236068}


def route(  # noqa: PLR0913, PLR0912, PLR0915  # Route options are independent and search handles all move cases.
    land: Land,
    costs: Grid,
    waypoints: list[Cell],
    *,
    earlier: set[Cell] | frozenset[Cell] = frozenset(),
    reuse: int = _COST_SCALE,
    elevation: Grid | None = None,
    slope: int = 0,
    crossings: dict[tuple[Cell, Cell], int] | None = None,
    crossing_fn: Callable[[Cell, Cell], int] | None = None,
) -> list[Cell]:
    """Find a deterministic minimum integer-cost course through ordered cells."""
    crossings = crossings or {}
    if slope < 0:
        raise ValueError("slope must be nonnegative")
    if not 0 < reuse <= _COST_SCALE:
        raise ValueError("reuse must be between 1 and 1000000")
    if not waypoints or not all(legal_course(land, [p]) for p in waypoints):
        raise ValueError("no course: waypoint is not on land")
    if any(value < 0 for value in crossings.values()):
        raise ValueError("crossing costs must be nonnegative")
    minimum = min(
        costs[y][x] for y, row in enumerate(land) for x, is_land in enumerate(row) if is_land
    )
    if minimum <= 0:
        raise ValueError("ground costs must be positive")
    lower_bound = max(0, 2 * minimum * reuse // _COST_SCALE - 1)
    result = [waypoints[0]]
    for start, goal in pairwise(waypoints):

        def estimate(cell: Cell, target: Cell = goal) -> int:
            dx, dy = target[0] - cell[0], target[1] - cell[1]
            return math.isqrt((dx * dx + dy * dy) * 1_000_000_000_000) * lower_bound

        best = {start: 0}
        parent = {}
        queue = [(estimate(start), 0, start)]
        while queue:
            _, cost, current = heapq.heappop(queue)
            if cost != best[current]:
                continue
            if current == goal:
                break
            x, y = current
            for dx, dy in _MOVES:
                nxt = (x + dx, y + dy)
                if not legal_course(land, [current, nxt]):
                    continue
                nx, ny = nxt
                step = _DISTANCE[abs(dx), abs(dy)] * (costs[y][x] + costs[ny][nx])
                if elevation is not None:
                    climb = abs(int(elevation[ny][nx]) - int(elevation[y][x]))
                    step += (
                        (costs[y][x] + costs[ny][nx])
                        * climb
                        * slope
                        * _COST_SCALE
                        // (500 * _COST_SCALE)
                    )
                edge = (current, nxt) if current < nxt else (nxt, current)
                extra = crossings.get(edge, 0) + (crossing_fn(*edge) if crossing_fn else 0)
                if extra < 0:
                    raise ValueError("crossing costs must be nonnegative")
                step += extra
                if current in earlier and nxt in earlier:
                    step = step * reuse // _COST_SCALE
                if step <= 0:
                    raise ValueError("ground costs must be positive")
                candidate = cost + step
                if nxt not in best or candidate < best[nxt]:
                    best[nxt] = candidate
                    parent[nxt] = current
                    heapq.heappush(queue, (candidate + estimate(nxt), candidate, nxt))
        if goal not in best:
            raise ValueError(f"no course from {start} to {goal}")
        section = []
        cursor = goal
        while cursor != start:
            section.append(cursor)
            cursor = parent[cursor]
        result.extend(reversed(section))
    return result


def complete_join(land: Land, parent: list[Cell], child: list[Cell]) -> list[Cell]:
    """Complete a seed ending on the mock-up's marked ground beside a parent."""
    if not parent or not child:
        raise ValueError("empty seed course")
    endpoint = child[-1]
    if endpoint in parent:
        return list(child)
    for start, end in pairwise(parent):
        marked = ((start[0] + end[0]) // 2, (start[1] + end[1]) // 2)
        if endpoint != marked:
            continue
        for candidate in (start, end):
            if legal_course(land, [endpoint, candidate]):
                return [candidate] if len(child) == 1 else [*child, candidate]
    raise ValueError(f"no legal completion for {endpoint}")


def ground_mark(course: list[Cell], *layers: Grid, crossings: tuple[Any, ...] = ()) -> str:
    """Hash the course, its supporting cells, layer values, and river crossings."""
    support = set(course)
    for (x, y), (nx, ny) in pairwise(course):
        dx, dy = nx - x, ny - y
        if abs(dx) == _TWO:
            support.update(((x + dx // 2, y), (x + dx // 2, ny)))
        elif abs(dy) == _TWO:
            support.update(((x, y + dy // 2), (nx, y + dy // 2)))
        elif dx and dy:
            support.update(((nx, y), (x, ny)))
    values = [[x, y, *[layer[y][x] for layer in layers]] for x, y in sorted(support)]
    payload = [course, values, sorted(crossings)]
    return hashlib.sha256(
        json.dumps(payload, separators=(",", ":"), ensure_ascii=True).encode()
    ).hexdigest()


def terrain_land(rows: list[list[tuple[int, ...]]], rules: list[dict[str, str]]) -> Land:
    """Interpret terrain colours using the game's terrain kinds."""
    kinds = {tuple(bytes.fromhex(rule["key"])): rule["kind"] for rule in rules}
    result = []
    for row in rows:
        output = []
        for colour in row:
            if colour not in kinds:
                raise ValueError(f"unknown terrain colour {colour}")
            output.append(kinds[colour] not in {"sea", "lake"})
        result.append(output)
    return result


def terrain_costs(
    kinds: list[list[str]], fertility: Grid, prices: dict[str, str], discount: str
) -> Grid:
    """Apply the mock-up's fertility formula with fixed-point rational arithmetic."""
    discount_value = Fraction(discount)
    prices_fraction = {name: Fraction(value) for name, value in prices.items()}
    result = []
    cached: dict[tuple[str, int], int] = {}
    for names, values in zip(kinds, fertility, strict=True):
        row = []
        for name, value in zip(names, values, strict=True):
            if name not in prices_fraction:
                row.append(0)
                continue
            key = (name, value)
            if key not in cached:
                factor = prices_fraction[name] * (
                    1 + discount_value / 2 - discount_value * value / 250
                )
                amount = factor * 1_000_000
                cached[key] = (amount.numerator * 2 + amount.denominator) // (
                    2 * amount.denominator
                )
            row.append(cached[key])
        result.append(row)
    return result


def split_courses(  # noqa: PLR0912  # Node and shared-edge cases are resolved together.
    courses: dict[str, list[Cell]], named_nodes: set[Cell]
) -> tuple[list[tuple[Cell, ...]], dict[str, list[tuple[int, str]]]]:
    """Cut courses at nodes and share an identical stretch in either direction."""
    neighbours: dict[Cell, set[Cell]] = {}
    owners: dict[tuple[Cell, Cell], set[str]] = {}
    nodes = set(named_nodes)
    for name, course in courses.items():
        if not course:
            raise ValueError(f"{name}: empty course")
        nodes.update((course[0], course[-1]))
        seen: set[Cell] = set()
        for cell in course:
            if cell in seen:
                nodes.add(cell)
            seen.add(cell)
        for left, right in pairwise(course):
            if left == right:
                raise ValueError(f"{name}: repeated consecutive cell {left}")
            neighbours.setdefault(left, set()).add(right)
            neighbours.setdefault(right, set()).add(left)
            edge = (left, right) if left < right else (right, left)
            owners.setdefault(edge, set()).add(name)
    for cell, adjacent in neighbours.items():
        if len(adjacent) != _TWO:
            nodes.add(cell)
            continue
        a, b = sorted(adjacent)
        first = (a, cell) if a < cell else (cell, a)
        second = (b, cell) if b < cell else (cell, b)
        if owners[first] != owners[second]:
            nodes.add(cell)
    lines: list[tuple[Cell, ...]] = []
    ids: dict[tuple[Cell, ...], int] = {}
    links: dict[str, list[tuple[int, str]]] = {}
    for name, course in courses.items():
        entries: list[tuple[int, str]] = []
        start = 0
        for index in range(1, len(course)):
            if course[index] not in nodes:
                continue
            line = tuple(course[start : index + 1])
            reverse = line[::-1]
            key = min(line, reverse)
            if key not in ids:
                ids[key] = len(lines)
                lines.append(key)
            entries.append((ids[key], "forward" if line == key else "backward"))
            start = index
        links[name] = entries
    return lines, links


def _is_integer(value: object) -> bool:
    """A plain integer: not a float of the same value, and not a boolean."""
    return isinstance(value, int) and not isinstance(value, bool)


_ID_LIMIT = 2**64 - 1


def next_counter(name: str, counter: int) -> int:
    """The counter after handing out its id, refused when the counter would leave the range of the loader's `u64`."""
    if counter + 1 > _ID_LIMIT:
        raise ValueError(
            f"{name} is {counter}: the next id would leave the range of an unsigned 64-bit integer"
        )
    return counter + 1


def allocate_ids(
    keys: list[Key], previous: dict[Key, int], next_id: int, name: str = "id counter"
) -> tuple[dict[Key, int], int]:
    """Preserve existing IDs and allocate new IDs above the historical high water mark, up to the largest the loader reads."""
    if (
        not _is_integer(next_id)
        or any(not _is_integer(value) for value in previous.values())
        or len(set(previous.values())) != len(previous)
        or any(value >= next_id for value in previous.values())
    ):
        raise ValueError("invalid ID counter or duplicate ID")
    if len(set(keys)) != len(keys):
        raise ValueError("duplicate identity")
    result: dict[Key, int] = {}
    for key in keys:
        if key in previous:
            result[key] = previous[key]
        else:
            result[key] = next_id
            next_id = next_counter(name, next_id)
    return result, next_id


def cell_side_lengths_mm(origin_row: int, height: int) -> list[int]:
    """Ground length of each projected cell side at its row's midpoint."""
    radius = 6_378_137.0
    cell_m = 839.0
    return [
        math.floor(
            cell_m
            * 1000
            / math.cosh((math.pi * radius - (origin_row + row + 0.5) * cell_m) / radius)
            + 0.5
        )
        for row in range(height)
    ]


def ground_length(cells: list[Cell], origin: Cell) -> int:
    """Distance between cell centres on the spherical earth, rounded to metres."""
    radius = 6_378_137.0
    cell_m = 839.0
    half_world = math.pi * radius

    def centre(cell: Cell) -> tuple[float, float]:
        column, row = cell
        x = (origin[0] + column + 0.5) * cell_m
        y = (origin[1] + row + 0.5) * cell_m
        lon = (x - half_world) / radius
        lat = 2 * math.atan(math.exp((half_world - y) / radius)) - math.pi / 2
        return lat, lon

    total = 0.0
    for a, b in pairwise(cells):
        lat1, lon1 = centre(a)
        lat2, lon2 = centre(b)
        hav = math.sin((lat2 - lat1) / 2) ** 2 + (
            math.cos(lat1) * math.cos(lat2) * math.sin((lon2 - lon1) / 2) ** 2
        )
        total += 2 * radius * math.asin(min(1, math.sqrt(hav)))
    return math.floor(total + 0.5)


def terrain_names(
    rows: list[list[tuple[int, ...]]], rules: list[dict[str, str]]
) -> list[list[str]]:
    """Read terrain names from the same palette that defines land and water."""
    names = {tuple(bytes.fromhex(rule["key"])): rule["name"] for rule in rules}
    result = []
    for row in rows:
        output = []
        for colour in row:
            if colour not in names:
                raise ValueError(f"unknown terrain colour {colour}")
            output.append(names[colour])
        result.append(output)
    return result


def read_rasters(map_dir: Path) -> dict[str, Any]:
    """Read the game's terrain and numeric layers without consulting water.png."""
    image_module = importlib.import_module("PIL.Image")

    crop = tomllib.loads((map_dir / "map.toml").read_text(encoding="utf-8"))["crop"]
    rules = tomllib.loads((map_dir / "terrain.toml").read_text(encoding="utf-8"))["terrain"]
    width, height = crop["width"], crop["height"]

    def pixels(name: str, mode: str | None = None) -> list[Any]:
        with image_module.open(map_dir / name) as image:
            if image.size != (width, height):
                raise ValueError(f"{name}: size does not match map crop")
            converted = image.convert(mode) if mode is not None else image
            return list(getattr(converted, "get_flattened_data", converted.getdata)())

    colours = pixels("terrain.png", "RGB")
    rows = [colours[row * width : (row + 1) * width] for row in range(height)]
    names = terrain_names(rows, rules)
    land = terrain_land(rows, rules)
    kind_by_colour = {tuple(bytes.fromhex(rule["key"])): rule["kind"] for rule in rules}
    kinds = [[kind_by_colour[colour] for colour in row] for row in rows]
    elevation_values = pixels("elevation.png")
    fertility_values = pixels("fertility.png")
    elevation = [
        [int(elevation_values[y * width + x]) - 11000 for x in range(width)] for y in range(height)
    ]
    fertility = [
        [int(fertility_values[y * width + x]) for x in range(width)] for y in range(height)
    ]
    return {
        "origin": tuple(crop["origin"]),
        "terrain": names,
        "kind": kinds,
        "land": land,
        "elevation": elevation,
        "fertility": fertility,
    }


def river_crossings(
    course: list[Cell], river: list[Cell], widths: tuple[Fraction | int, Fraction | int]
) -> list[tuple[Fraction, Fraction]]:
    """Return crossing position on the course and interpolated river width."""

    def lengths(points: list[Cell]) -> list[int]:
        return [
            math.isqrt(((b[0] - a[0]) ** 2 + (b[1] - a[1]) ** 2) * 10**12)
            for a, b in pairwise(points)
        ]

    def cross(a: Cell, b: Cell) -> int:
        return a[0] * b[1] - a[1] * b[0]

    course_lengths = lengths(course)
    river_lengths = lengths(river)
    course_total, river_total = sum(course_lengths), sum(river_lengths)
    if not course_total or not river_total:
        return []
    found: set[tuple[Fraction, Fraction]] = set()
    course_before = 0
    for (a, b), road_length in zip(pairwise(course), course_lengths, strict=True):
        river_before = 0
        road_delta = (b[0] - a[0], b[1] - a[1])
        for (p, q), river_length in zip(pairwise(river), river_lengths, strict=True):
            river_delta = (q[0] - p[0], q[1] - p[1])
            delta = (p[0] - a[0], p[1] - a[1])
            denominator = cross(road_delta, river_delta)
            if denominator:
                along_road = Fraction(cross(delta, river_delta), denominator)
                along_river = Fraction(cross(delta, road_delta), denominator)
                if 0 <= along_road <= 1 and 0 <= along_river <= 1:
                    road_position = (course_before + along_road * road_length) / course_total
                    river_position = (river_before + along_river * river_length) / river_total
                    width = widths[0] + (widths[1] - widths[0]) * river_position
                    found.add((road_position, width))
            river_before += river_length
        course_before += road_length
    return sorted(found)


def snapshot(files: dict[str, Path]) -> dict[str, str | None]:
    """Bind a proposal to the bytes, or absence, of each named input."""
    return {
        name: hashlib.sha256(path.read_bytes()).hexdigest() if path.exists() else None
        for name, path in sorted(files.items())
    }


def snapshot_matches(files: dict[str, Path], captured: dict[str, str | None]) -> bool:
    """Compare every proposal input, including a previously absent stored network."""
    return snapshot(files) == captured


def starting_state(states: list[tuple[str, int]]) -> tuple[str, int]:
    """Choose the strongest starting state among links using one stretch."""
    if not states or any(
        kind not in {"road", "path"} or not 0 <= level <= _MAX_LEVEL for kind, level in states
    ):
        raise ValueError("invalid starting state")
    return max(states, key=lambda state: (state[0] == "road", state[1]))


def project_cell(lat: float, lon: float, origin: Cell) -> Cell:
    """Project latitude and longitude to the map crop's containing cell."""
    radius = 6_378_137.0
    half_world = math.pi * radius
    if not -_MAX_LATITUDE < lat < _MAX_LATITUDE or not -_MAX_LONGITUDE <= lon <= _MAX_LONGITUDE:
        raise ValueError("latitude or longitude outside the projection")
    x = radius * math.radians(lon) + half_world
    y = half_world - radius * math.log(math.tan(math.pi / 4 + math.radians(lat) / 2))
    return math.floor(x / 839) - origin[0], math.floor(y / 839) - origin[1]


def project_point(lat: float, lon: float, origin: Cell) -> Cell:
    """Project a geographic point to integer millionths of crop cells."""
    radius = 6_378_137.0
    half_world = math.pi * radius
    x = radius * math.radians(lon) + half_world
    y = half_world - radius * math.log(math.tan(math.pi / 4 + math.radians(lat) / 2))
    return (round((x / 839 - origin[0]) * 1_000_000), round((y / 839 - origin[1]) * 1_000_000))


def propose_courses(  # noqa: PLR0913, PLR0912  # Planning needs input layers, baselines and explicit recalculation.
    links: list[dict[str, Any]],
    baseline: dict[str, dict[str, Any]],
    land: Land,
    costs: Grid,
    *,
    ground_marks: dict[str, str] | None = None,
    recalculate: frozenset[str] = frozenset(),
    route_options: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Plan changed courses in parent order, retaining blocked descendants as evidence."""
    ground_marks = ground_marks or {}
    route_options = route_options or {}
    earlier: set[Cell] = set()
    candidates: dict[str, list[Cell]] = {}
    blocked: dict[str, str] = {}
    reasons: dict[str, list[str]] = {}
    effective: dict[str, list[Cell]] = {}
    for link in links:
        name: str = link["id"]
        points: list[Cell] = link["points"]
        for parent, join in link.get("joins", []):
            if parent in blocked:
                blocked[name] = f"waiting for blocked parent {parent}"
                break
            if parent not in effective:
                raise ValueError(f"link {name}: unknown or later parent {parent}")
            if join not in (points[0], points[-1]):
                raise ValueError(f"link {name}: join is not an endpoint")
            if join not in effective[parent]:
                nearest = sorted(
                    set(effective[parent]),
                    key=lambda c: ((c[0] - join[0]) ** 2 + (c[1] - join[1]) ** 2, c),
                )[:3]
                blocked[name] = f"parent {parent} does not reach {join}; nearest {nearest}"
                break
        if name in blocked:
            continue
        old = baseline.get(name)
        why = []
        if old is None:
            why.append("new link")
        else:
            if [tuple(point) for point in old.get("points", [])] != points:
                why.append("ends, through places, pins or join changed")
            if not legal_course(land, [tuple(cell) for cell in old["course"]]):
                why.append("approved course is no longer legal")
            if name in ground_marks and ground_marks[name] != old.get("ground_mark"):
                why.append("ground or river crossings changed")
        if name in recalculate:
            why.append("recalculation requested")
        changed = bool(why)
        if changed:
            try:
                course = route(land, costs, points, earlier=earlier, **route_options)
            except ValueError as error:
                raise ValueError(f"link {name}: {error}") from error
            candidates[name] = course
            reasons[name] = why
        else:
            assert old is not None
            course = [tuple(cell) for cell in old["course"]]
        effective[name] = course
        earlier.update(course)
        earlier.update(((a[0] + b[0]) // 2, (a[1] + b[1]) // 2) for a, b in pairwise(course))
    return {
        "candidates": candidates,
        "blocked": blocked,
        "reasons": reasons,
        "complete": not blocked,
    }
