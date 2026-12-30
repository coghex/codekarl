"""Sea-distance layers, river polylines, water bodies, and water validation."""

import importlib
import io
import math
from fractions import Fraction
from itertools import pairwise
from typing import Any

from .geometry import _TWO, Cell, project_point

_CELL_M = 839.0

_SEA_CAP = 65_534

_NOT_SEA = 65_535

_MICRO = 1_000_000

_OPEN_KINDS = ("sea", "lake")

_SEA_LAYER = "sea_distance.png"

_DEFAULT_WATER = {"river_width_m": 20, "shore_height_m": 10, "strait_m": 500}

_PLACE_STEPS = 2

_ACCESS_STEPS = 4


def cell_side_um(row: int, origin: Cell) -> int:
    """Ground length of a cell's side at the latitude of a row's centre, in micrometres."""
    radius = 6_378_137.0
    half_world = math.pi * radius
    y = (origin[1] + row + 0.5) * _CELL_M
    lat = 2 * math.atan(math.exp((half_world - y) / radius)) - math.pi / 2
    return round(_CELL_M * _MICRO * math.cos(lat))


def cell_side_m(row: int, origin: Cell) -> int:
    """A cell side's ground length at a row, in whole metres, a half going up."""
    return (cell_side_um(row, origin) + _MICRO // 2) // _MICRO


def _squared_distance_rows(  # noqa: PLR0912  # The two passes of the exact transform share their stacks.
    is_land: list[list[bool]],
) -> list[list[int]]:
    """Exact squared distance, in cells, from each cell to the nearest cell that is not sea."""
    height, width = len(is_land), len(is_land[0]) if is_land else 0
    big = width + height + 2
    column = [[big] * width for _ in range(height)]
    for x in range(width):
        for y in range(height):
            if is_land[y][x]:
                column[y][x] = 0
            elif y:
                column[y][x] = min(column[y][x], column[y - 1][x] + 1)
        for y in range(height - 2, -1, -1):
            column[y][x] = min(column[y][x], column[y + 1][x] + 1)

    def f(x: int, i: int, g: list[int]) -> int:
        return (x - i) ** 2 + g[i] ** 2

    def sep(i: int, u: int, g: list[int]) -> int:
        return (u * u - i * i + g[u] ** 2 - g[i] ** 2) // (2 * (u - i))

    result = []
    for g in column:
        stack_s = [0] * width
        stack_t = [0] * width
        q = 0
        for u in range(1, width):
            while q >= 0 and f(stack_t[q], stack_s[q], g) > f(stack_t[q], u, g):
                q -= 1
            if q < 0:
                q = 0
                stack_s[0] = u
            else:
                w = 1 + sep(stack_s[q], u, g)
                if w < width:
                    q += 1
                    stack_s[q] = u
                    stack_t[q] = w
        row = [0] * width
        for u in range(width - 1, -1, -1):
            row[u] = f(u, stack_s[q], g)
            if u == stack_t[q]:
                q -= 1
        result.append(row)
    return result


def sea_distance_layer(kinds: list[list[str]], origin: Cell) -> list[list[int]]:
    """Each sea cell's distance from land in metres, cut at 65,534; every other cell 65,535."""
    squared = _squared_distance_rows([[kind != "sea" for kind in row] for row in kinds])
    layer = []
    for y, (row, kind_row) in enumerate(zip(squared, kinds, strict=True)):
        side = cell_side_um(y, origin)
        out = []
        for d2, kind in zip(row, kind_row, strict=True):
            if kind != "sea":
                out.append(_NOT_SEA)
                continue
            metres = (math.isqrt(d2 * _MICRO**2) * side + _MICRO**2 // 2) // _MICRO**2
            out.append(min(metres, _SEA_CAP))
        layer.append(out)
    return layer


def sea_distance_png(layer: list[list[int]]) -> bytes:
    """Encode the layer as one channel of 16 bits."""
    image_module = importlib.import_module("PIL.Image")
    height, width = len(layer), len(layer[0]) if layer else 0
    image = image_module.new("I;16", (width, height))
    image.putdata([value for row in layer for value in row])
    stream = io.BytesIO()
    image.save(stream, format="PNG", compress_level=9, optimize=False)
    return stream.getvalue()


def read_sea_distance(data: bytes, width: int, height: int) -> list[list[int]]:
    """Decode a layer, refusing anything but one channel of 16 bits at the map's size."""
    image_module = importlib.import_module("PIL.Image")
    try:
        with image_module.open(io.BytesIO(data)) as image:
            if image.mode != "I;16":
                raise ValueError(f"sea distance layer: sample format {image.mode}, not 16 bits")
            if image.size != (width, height):
                raise ValueError("sea distance layer: size does not match map crop")
            values = list(getattr(image, "get_flattened_data", image.getdata)())
    except OSError as error:
        raise ValueError(f"sea distance layer: malformed: {error}") from error
    return [values[row * width : (row + 1) * width] for row in range(height)]


class RiverLine:
    """One surveyed stretch in cell coordinates, with positions measured as the crossing scan does."""

    def __init__(self, stretch: dict[str, Any], origin: Cell) -> None:
        self.id: str = stretch["id"]
        self.river: str = stretch["river"]
        self.kind: str = stretch["kind"]
        self.ends: str = stretch["ends"]
        self.width = (Fraction(str(stretch["width_m"][0])), Fraction(str(stretch["width_m"][1])))
        raw = [project_point(lat, lon, origin) for lat, lon in stretch["points"]]
        self.points = [(Fraction(x, _MICRO), Fraction(y, _MICRO)) for x, y in raw]
        self.lengths = [
            math.isqrt((b[0] - a[0]) ** 2 + (b[1] - a[1]) ** 2) for a, b in pairwise(raw)
        ]
        self.before: list[int] = []
        running = 0
        for length in self.lengths:
            self.before.append(running)
            running += length
        self.total = running

    def point_at(self, position: Fraction) -> tuple[Fraction, Fraction]:
        """The exact point at a position along the line."""
        for index, length in enumerate(self.lengths):
            if length and position <= self.before[index] + length:
                a, b = self.points[index], self.points[index + 1]
                u = (position - self.before[index]) / length
                return a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u
        return self.points[-1]

    def segment_at(self, position: Fraction) -> int:
        """The index of the line's piece that holds a position."""
        for index, length in enumerate(self.lengths):
            if length and position <= self.before[index] + length:
                return index
        return len(self.lengths) - 1

    def width_at(self, position: Fraction) -> Fraction:
        """The width read along the line between its two end widths."""
        return self.width[0] + (self.width[1] - self.width[0]) * position / self.total

    def usable(self, narrowest: Fraction) -> tuple[Fraction, Fraction] | None:
        """The part of the line that is usable water, or none when it has no length."""
        total = Fraction(self.total)
        if not self.total:
            return None
        if self.kind in {"tidal", "lough"}:
            return Fraction(0), total
        w0, w1 = self.width
        if w0 == w1:
            return (Fraction(0), total) if w0 >= narrowest else None
        reach = total * (narrowest - w0) / (w1 - w0)
        low, high = (
            (max(Fraction(0), reach), total) if w1 > w0 else (Fraction(0), min(total, reach))
        )
        return (low, high) if low < high else None


def line_runs(line: RiverLine) -> list[tuple[Cell, Fraction, Fraction]]:
    """Each run of the line in a cell, in order, as the cell and its start and end positions."""
    runs: list[tuple[Cell, Fraction, Fraction]] = []
    for index, length in enumerate(line.lengths):
        if not length:
            continue
        p, q = line.points[index], line.points[index + 1]
        cuts = {Fraction(0), Fraction(1)}
        for axis in (0, 1):
            low, high = sorted((p[axis], q[axis]))
            if low == high:
                continue
            for k in range(math.floor(low) + 1, math.ceil(high)):
                cuts.add((k - p[axis]) / (q[axis] - p[axis]))
        ordered = sorted(cuts)
        for t0, t1 in pairwise(ordered):
            mid = (t0 + t1) / 2
            x = p[0] + (q[0] - p[0]) * mid
            y = p[1] + (q[1] - p[1]) * mid
            if x.denominator == 1 or y.denominator == 1:
                continue
            cell = (math.floor(x), math.floor(y))
            start = line.before[index] + t0 * length
            end = line.before[index] + t1 * length
            if runs and runs[-1][0] == cell and runs[-1][2] == start:
                runs[-1] = (cell, runs[-1][1], end)
            else:
                runs.append((cell, start, end))
    return runs


Position = Fraction

_SIDE_BELOW = 1


class WaterLine:
    """A surveyed stretch with its usable part, its breaks and its runs in cells."""

    def __init__(self, line: RiverLine, narrowest: Fraction, breaks: list[dict[str, Any]]) -> None:
        self.line = line
        self.usable = line.usable(narrowest)
        runs = line_runs(line)
        self.breaks: list[tuple[Position, str, Cell]] = []
        for entry in breaks:
            cell = (entry["cell"][0], entry["cell"][1])
            index = next((i for i, run in enumerate(runs) if run[0] == cell), None)
            if index is None:
                raise ValueError(f"break {entry['name']}: stretch {line.id} is not in cell {cell}")
            _, start, end = runs[index]
            middle = (start + end) / 2
            runs[index : index + 1] = [(cell, start, middle), (cell, middle, end)]
            self.breaks.append((middle, entry["name"], cell))
        self.breaks.sort()
        self.runs = runs
        seen: dict[Cell, int] = {}
        self.run_index: list[int] = []
        for cell, _, _ in runs:
            self.run_index.append(seen.get(cell, 0))
            seen[cell] = seen.get(cell, 0) + 1
        self.break_positions = {position for position, _, _ in self.breaks}

    def run_usable(self, index: int) -> tuple[Position, Position] | None:
        """The usable part of a run, when it has length."""
        if self.usable is None:
            return None
        _, start, end = self.runs[index]
        low, high = max(start, self.usable[0]), min(end, self.usable[1])
        return (low, high) if low < high else None

    def is_usable_at(self, position: Position) -> bool:
        """Whether a position lies in the usable part, which has length."""
        return self.usable is not None and self.usable[0] <= position <= self.usable[1]

    def side_of(self, index: int, position: Position) -> int:
        """Which side of a break a run's own start lies on: 1 when it starts at one."""
        start = self.runs[index][1]
        return _SIDE_BELOW if position == start and start in self.break_positions else 0

    def cell_at(self, position: Position) -> Cell:
        """The cell that holds a position, an edge going to the cell being entered."""
        for cell, start, end in self.runs:
            if start <= position < end:
                return cell
        for cell, start, end in self.runs:
            if start < position <= end:
                return cell
        x, y = self.line.point_at(position)
        return (math.floor(x), math.floor(y))


def ground_piece_m(
    a: tuple[Fraction, Fraction], b: tuple[Fraction, Fraction], origin: Cell
) -> float:
    """The ground length of a short straight piece between two points in cell coordinates."""
    radius = 6_378_137.0
    half_world = math.pi * radius
    ymid = (float(a[1]) + float(b[1])) / 2
    lat = 2 * math.atan(math.exp((half_world - (origin[1] + ymid) * _CELL_M) / radius))
    lat -= math.pi / 2
    dx, dy = float(b[0] - a[0]), float(b[1] - a[1])
    return math.hypot(dx, dy) * _CELL_M * math.cos(lat)


def reach_length_mm(wl: WaterLine, start: Position, end: Position, origin: Cell) -> int:
    """A reach's ground length in whole millimetres, rounded up; never nothing for two joints."""
    line = wl.line
    points = [line.point_at(start)]
    for position, vertex in zip([*line.before, line.total], line.points, strict=True):
        if start < position < end:
            points.append(vertex)
    points.append(line.point_at(end))
    metres = sum(ground_piece_m(a, b, origin) for a, b in pairwise(points))
    return max(1, math.ceil(metres * 1000 - 1e-6))


def _micro(position: Position, total: int) -> int:
    value = position * _MICRO / total
    return (value.numerator * 2 + value.denominator) // (2 * value.denominator)


def build_river_graph(  # noqa: PLR0912  # One pass makes joints, reaches and joins together.
    lines: dict[str, WaterLine],
    kinds: list[list[str]],
    origin: Cell,
    extras: set[tuple[str, Position, int]],
) -> dict[str, Any]:
    """The river graph: joints, the reaches between them, and what each joint is joined to."""
    joint_keys: list[tuple[str, Position, int]] = []
    for name in sorted(lines):
        wl = lines[name]
        total = Fraction(wl.line.total)
        keys: set[tuple[Position, int]] = {(Fraction(0), 0), (total, 0)}
        if wl.usable is not None:
            keys.update({(wl.usable[0], 0), (wl.usable[1], 0)})
        for position, _, _ in wl.breaks:
            keys.update({(position, 0), (position, _SIDE_BELOW)})
        for index, (cell, _, _) in enumerate(wl.runs):
            part = wl.run_usable(index)
            if part is not None and kinds[cell[1]][cell[0]] in _OPEN_KINDS:
                keys.add((part[0], wl.side_of(index, part[0])))
        keys.update((position, side) for stretch, position, side in extras if stretch == name)
        joint_keys.extend((name, position, side) for position, side in sorted(keys))
    # a joint at a break's position that is not the below side belongs to the part above it
    joints: list[dict[str, Any]] = []
    index_of: dict[tuple[str, Position, int], int] = {}
    for key in joint_keys:
        name, position, side = key
        index_of[key] = len(joints)
        joints.append(
            {
                "id": len(joints),
                "stretch": name,
                "cell": list(lines[name].cell_at(position)),
                "position": position,
                "side": side,
            }
        )
    reaches: list[dict[str, Any]] = []
    first_reach: dict[str, int] = {}
    last_reach: dict[str, int] = {}
    reach_from: dict[int, int] = {}
    for name in sorted(lines):
        wl = lines[name]
        mine = [j for j in joints if j["stretch"] == name]
        for left, right in pairwise(mine):
            if left["position"] == right["position"]:
                continue
            start, end = left["position"], right["position"]
            usable = wl.usable is not None and wl.usable[0] <= start and end <= wl.usable[1]
            total = wl.line.total
            entry = {
                "id": len(reaches),
                "stretch": name,
                "from": left["id"],
                "to": right["id"],
                "usable": usable,
                "length_mm": reach_length_mm(wl, start, end, origin),
                "kind": wl.line.kind,
                "begin": _micro(start, total),
                "end": _micro(end, total),
                "start": start,
                "finish": end,
            }
            first_reach.setdefault(name, entry["id"])
            last_reach[name] = entry["id"]
            reach_from[left["id"]] = entry["id"]
            reaches.append(entry)
    joins: list[dict[str, Any]] = []
    for name in sorted(lines):
        target = lines[name].line.ends
        if target in lines and name in last_reach and target in first_reach:
            last, first = reaches[last_reach[name]], reaches[first_reach[target]]
            if last["usable"] and first["usable"]:
                joins.append({"reach": last["id"], "to_reach": first["id"]})
        wl = lines[name]
        for index, (cell, _, _) in enumerate(wl.runs):
            part = wl.run_usable(index)
            if part is None or kinds[cell[1]][cell[0]] not in _OPEN_KINDS:
                continue
            joint = index_of[(name, part[0], wl.side_of(index, part[0]))]
            joins.append({"reach": reach_from[joint], "cell": list(cell)})
    return {
        "joints": joints,
        "reaches": reaches,
        "joins": joins,
        "index": index_of,
        "breaks": [
            {
                "name": entry_name,
                "stretch": name,
                "cell": list(cell),
                "above": index_of[(name, position, 0)],
                "below": index_of[(name, position, _SIDE_BELOW)],
            }
            for name in sorted(lines)
            for position, entry_name, cell in lines[name].breaks
        ],
    }


class _Sets:
    """A small union-find over integers."""

    def __init__(self, size: int) -> None:
        self.parent = list(range(size))

    def find(self, item: int) -> int:
        while self.parent[item] != item:
            self.parent[item] = self.parent[self.parent[item]]
            item = self.parent[item]
        return item

    def union(self, a: int, b: int) -> None:
        a, b = self.find(a), self.find(b)
        if a != b:
            self.parent[max(a, b)] = min(a, b)


def class_cells(
    kinds: list[list[str]], layer: list[list[int]], classes: list[dict[str, Any]]
) -> list[set[Cell]]:
    """For each class, the open cells it can use: every lake cell, and the sea within its reach."""
    result: list[set[Cell]] = []
    for item in classes:
        cells: set[Cell] = set()
        for y, row in enumerate(kinds):
            for x, kind in enumerate(row):
                if kind == "lake" or (kind == "sea" and layer[y][x] <= item["reach_m"]):
                    cells.add((x, y))
        result.append(cells)
    return result


def water_bodies(  # noqa: PLR0912  # Cells, reaches and joins are joined for each class in turn.
    graph: dict[str, Any], usable: list[set[Cell]], width: int, height: int
) -> list[dict[str, Any]]:
    """The bodies of each class: its usable water joined by the three ways of rule 7."""
    joints, reaches = graph["joints"], graph["reaches"]
    members = {r["from"] for r in reaches if r["usable"]} | {
        r["to"] for r in reaches if r["usable"]
    }
    result = []
    for number, cells in enumerate(usable):
        sets = _Sets(width * height + len(joints))
        for x, y in cells:
            if (x + 1, y) in cells:
                sets.union(y * width + x, y * width + x + 1)
            if (x, y + 1) in cells:
                sets.union(y * width + x, (y + 1) * width + x)
        for reach in reaches:
            if reach["usable"]:
                sets.union(width * height + reach["from"], width * height + reach["to"])
        for join in graph["joins"]:
            if "to_reach" in join:
                a = reaches[join["reach"]]["to"]
                b = reaches[join["to_reach"]]["from"]
                sets.union(width * height + a, width * height + b)
            elif tuple(join["cell"]) in cells:
                joint = reaches[join["reach"]]["from"]
                sets.union(width * height + joint, join["cell"][1] * width + join["cell"][0])
        ids: dict[int, int] = {}
        cell_body: dict[Cell, int] = {}
        joint_body: dict[int, int] = {}
        for x, y in sorted(cells, key=lambda c: (c[1], c[0])):
            cell_body[x, y] = ids.setdefault(sets.find(y * width + x), len(ids))
        for joint in sorted(members):
            joint_body[joint] = ids.setdefault(sets.find(width * height + joint), len(ids))
        sizes = [[0, 0] for _ in ids]
        for body in cell_body.values():
            sizes[body][0] += 1
        for body in joint_body.values():
            sizes[body][1] += 1
        result.append(
            {
                "class": number,
                "cells": cell_body,
                "joints": joint_body,
                "count": len(ids),
                "sizes": sizes,
            }
        )
    return result


_MAX_REACH_M = 65_533


def validate_water(data: dict[str, Any], locations: dict[str, Cell]) -> None:  # noqa: PLR0912
    """Refuse a malformed water section of the hand list, naming the entry and the fault."""

    def only(label: str, entry: object, allowed: set[str], required: set[str]) -> dict[str, Any]:
        if not isinstance(entry, dict):
            raise ValueError(f"{label}: expected a table")
        unknown = set(entry) - allowed
        if unknown:
            raise ValueError(f"{label}: unknown key {sorted(unknown)[0]}")
        missing = required - set(entry)
        if missing:
            raise ValueError(f"{label}: missing {sorted(missing)[0]}")
        return entry

    water = only("water", data.get("water", {}), set(_DEFAULT_WATER), set())
    for name, value in water.items():
        if type(value) not in (int, float) or not math.isfinite(value) or value < 0:
            raise ValueError(f"water {name}: expected a nonnegative number")
    if "strait_m" in water and not water["strait_m"]:
        raise ValueError("water strait_m: expected a length above nothing")
    seen: set[str] = set()
    for item in data.get("water_class", []):
        fields = {"id", "reach_m", "sea_going"}
        entry = only("water_class", item, fields, fields)
        name = entry["id"]
        if not isinstance(name, str) or not name or name in seen:
            raise ValueError(f"water_class {name}: id must be a new nonempty string")
        seen.add(name)
        reach = entry["reach_m"]
        if type(reach) is not int or not 0 <= reach <= _MAX_REACH_M:
            raise ValueError(f"water_class {name}: reach_m must be 0 to {_MAX_REACH_M}")
        if type(entry["sea_going"]) is not bool:
            raise ValueError(f"water_class {name}: sea_going must be true or false")
    names: set[str] = set()
    spots: set[tuple[str, tuple[int, int]]] = set()
    for item in data.get("river_break", []):
        entry = only("river_break", item, {"stretch", "cell", "name"}, {"stretch", "cell", "name"})
        name = entry["name"]
        cell = entry["cell"]
        if not isinstance(name, str) or not name or name in names:
            raise ValueError(f"river_break {name}: name must be a new nonempty string")
        if not isinstance(entry["stretch"], str) or not entry["stretch"]:
            raise ValueError(f"river_break {name}: stretch must be a nonempty string")
        if (
            not isinstance(cell, list)
            or len(cell) != _TWO
            or any(type(value) is not int for value in cell)
        ):
            raise ValueError(f"river_break {name}: cell must have two integers")
        spot = (entry["stretch"], (cell[0], cell[1]))
        if spot in spots:
            raise ValueError(f"river_break {name}: another break is already in that cell")
        names.add(name)
        spots.add(spot)
    marks: set[str] = set()
    for item in data.get("mark", []):
        entry = only("mark", item, {"place"}, {"place"})
        if entry["place"] not in locations or entry["place"] in marks:
            raise ValueError(f"mark {entry['place']}: repeated or unknown place")
        marks.add(entry["place"])
