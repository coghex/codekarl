"""Derive the material grids from the committed, projected geological extracts."""

from __future__ import annotations

import argparse
import hashlib
import math
import re
import sqlite3
import tempfile
import tomllib
from collections.abc import Sequence
from contextlib import closing
from pathlib import Path

import numpy as np
import shapely
from ireland_grid import CELL_M, HALF_WORLD_M, Crop
from numpy.typing import NDArray
from PIL import Image

HALF = 500
IRON_THRESHOLD = 447
ENVELOPE_SIZES = (0, 32, 48, 48, 64)
WET_CLASSES = ("very_poor",)
REQUIRED_PALETTE = {
    "white": (255, 255, 255),
    "well": (137, 205, 102),
    "imperfect": (191, 208, 217),
    "poor": (128, 162, 179),
    "very_poor": (32, 91, 121),
    "peat": (168, 112, 0),
    "alluvium": (255, 211, 127),
    "made": (0, 255, 255),
}
RGB_CHANNELS = 3
TILE_LIMIT = 2048
MAX_VALUE = 1000
WET_HALF = 32


def read_features(
    path: Path, columns: list[str], *, by_fid: bool = False
) -> list[tuple[list[str], object]]:
    """Read the standard GeoPackage geometry blobs without a GDAL installation."""
    with closing(sqlite3.connect(path)) as connection:
        table, geometry = connection.execute(
            "SELECT table_name, column_name FROM gpkg_geometry_columns"
        ).fetchone()
        names = ", ".join('"' + name.replace('"', '""') + '"' for name in [*columns, geometry])
        order = " ORDER BY fid" if by_fid else ""
        rows = connection.execute(f'SELECT {names} FROM "{table}"{order}').fetchall()
    result = []
    for row in rows:
        blob = row[-1]
        if blob is None:
            continue
        envelope = (blob[3] >> 1) & 7
        if blob[:2] != b"GP" or envelope >= len(ENVELOPE_SIZES):
            raise ValueError(f"{path.name}: invalid GeoPackage geometry header")
        offset = 8 + ENVELOPE_SIZES[envelope]
        result.append(
            (
                [str(value) if value is not None else "" for value in row[:-1]],
                shapely.from_wkb(blob[offset:]),
            )
        )
    return result


def encode(values: NDArray[np.integer]) -> NDArray[np.uint8]:
    """Encode thousandths as the specified floor to a single unsigned byte."""
    return (np.asarray(values, dtype=np.uint32) * 255 // 1000).astype(np.uint8)


def decode(values: NDArray[np.uint8]) -> NDArray[np.uint16]:
    """Decode a material image exactly as the runtime does."""
    return (np.asarray(values, dtype=np.uint32) * 1000 // 255).astype(np.uint16)


def neighbours(mask: NDArray[np.bool_]) -> NDArray[np.bool_]:
    """Whether any of the eight neighbouring cells has the given property."""
    padded = np.pad(mask, 1, constant_values=False)
    height, width = mask.shape
    result = np.zeros_like(mask)
    for y in range(3):
        for x in range(3):
            if (x, y) != (1, 1):
                result |= padded[y : y + height, x : x + width]
    return result


def classify_drainage(
    pixels: NDArray[np.uint8], palette: dict[str, tuple[int, int, int]], name: str
) -> NDArray[np.uint8]:
    """Validate exact legend colours and count wet pixels in each 8 by 8 cell."""
    height, width, channels = pixels.shape
    if channels != RGB_CHANNELS or height % 8 or width % 8:
        raise ValueError(f"{name}: expected RGB pixels in complete 8 by 8 cells")
    missing = set(WET_CLASSES) - palette.keys()
    if missing:
        raise ValueError(f"{name}: missing wet classes {sorted(missing)}")
    packed = pixels.astype(np.uint32)
    packed = (packed[:, :, 0] << 16) | (packed[:, :, 1] << 8) | packed[:, :, 2]
    colours = {key: (value[0] << 16) | (value[1] << 8) | value[2] for key, value in palette.items()}
    valid = np.isin(packed, list(colours.values()))
    if not np.all(valid):
        y, x = np.argwhere(~valid)[0]
        rgb = tuple(int(value) for value in pixels[y, x])
        raise ValueError(f"{name}: unknown pixel ({x}, {y}) colour {rgb}")
    wet = np.isin(packed, [colours[key] for key in WET_CLASSES])
    return wet.reshape(height // 8, 8, width // 8, 8).sum(axis=(1, 3)).astype(np.uint8)


def drainage_masks(
    root: Path, crop: Crop, source: dict[str, object]
) -> tuple[NDArray[np.uint8], NDArray[np.bool_]]:
    """Read pinned tiles and preserve both wet counts and non-white coverage."""
    palette = {key: tuple(value) for key, value in source["palette"].items()}
    for name, rgb in REQUIRED_PALETTE.items():
        if palette.get(name) != rgb:
            raise ValueError(f"drainage palette: {name} must be {rgb}")
    counts = np.zeros((crop.height, crop.width), dtype=np.uint8)
    covered = np.zeros_like(counts, dtype=bool)
    nonwhite = np.zeros_like(counts, dtype=bool)
    for tile in source["tiles"]:
        path = root / tile["extract"]
        if hashlib.sha256(path.read_bytes()).hexdigest() != tile["sha256"]:
            raise ValueError(f"{path.name}: tile checksum mismatch")
        x0, y0, x1, y1 = tile["cell_range"]
        if not (0 <= x0 < x1 <= crop.width and 0 <= y0 < y1 <= crop.height):
            raise ValueError(f"{path.name}: invalid cell range")
        if np.any(covered[y0:y1, x0:x1]):
            raise ValueError(f"{path.name}: overlapping tile cell ranges")
        with Image.open(path) as image:
            if image.size != ((x1 - x0) * 8, (y1 - y0) * 8) or max(image.size) > TILE_LIMIT:
                raise ValueError(f"{path.name}: tile size does not match its cell range")
            pixels = np.asarray(image.convert("RGB"))
        counts[y0:y1, x0:x1] = classify_drainage(pixels, palette, path.name)
        white = np.all(pixels == (255, 255, 255), axis=2)
        nonwhite[y0:y1, x0:x1] = (~white).reshape(y1 - y0, 8, x1 - x0, 8).any(axis=(1, 3))
        covered[y0:y1, x0:x1] = True
    if not np.all(covered):
        raise ValueError("drainage tiles do not cover the map exactly once")
    return counts, nonwhite


def drainage_wet(root: Path, crop: Crop, source: dict[str, object]) -> NDArray[np.uint8]:
    """Read the wet-pixel counts from the validated tiles."""
    return drainage_masks(root, crop, source)[0]


def apply_edits(
    values: dict[str, NDArray[np.uint16]],
    land: NDArray[np.bool_],
    crop: Crop,
    edits: list[dict[str, object]],
) -> tuple[dict[str, NDArray[np.uint16]], list[dict[str, object]]]:
    """Apply evidenced replacements to copies, retaining derived values for checks."""
    result = {name: layer.copy() for name, layer in values.items()}
    seen: set[tuple[str, int, int]] = set()
    applied = []
    for index, edit in enumerate(edits):
        name, evidence, value = edit.get("layer"), edit.get("evidence"), edit.get("value")
        if not isinstance(name, str) or name not in result:
            raise ValueError(f"edit {index}: unknown layer {name}")
        if not isinstance(evidence, str) or not evidence.strip():
            raise ValueError(f"edit {index}: evidence is required")
        if type(value) is not int or not 0 <= value <= MAX_VALUE:
            raise ValueError(f"edit {index}: value must be an integer from 0 to 1000")
        keys = set(edit)
        grid_keys, point_keys = {"x", "y"}, {"latitude", "longitude"}
        if (
            grid_keys <= keys
            and not keys & point_keys
            and type(edit["x"]) is int
            and type(edit["y"]) is int
        ):
            x, y = edit["x"], edit["y"]
        elif point_keys <= keys and not keys & grid_keys:
            try:
                latitude, longitude = float(edit["latitude"]), float(edit["longitude"])
                if not math.isfinite(latitude) or not math.isfinite(longitude):
                    raise ValueError("coordinates must be finite")
                x, y = crop.cell_of(latitude, longitude)
            except (ValueError, TypeError, OverflowError) as error:
                raise ValueError(f"edit {index}: invalid coordinates") from error
            x, y = math.floor(x), math.floor(y)
        else:
            raise ValueError(f"edit {index}: a cell or latitude and longitude is required")
        if not (0 <= y < land.shape[0] and 0 <= x < land.shape[1] and land[y, x]):
            raise ValueError(f"edit {index}: cell ({x}, {y}) is not land")
        key = (name, x, y)
        if key in seen:
            raise ValueError(f"edit {index}: duplicate {name} cell ({x}, {y})")
        seen.add(key)
        original = int(result[name][y, x])
        result[name][y, x] = value
        applied.append(
            {
                "layer": name,
                "x": x,
                "y": y,
                "derived": original,
                "edited": value,
                "evidence": evidence,
            }
        )
    return result, applied


def iron_values(
    peat_pm: NDArray[np.integer],
    _till_pm: NDArray[np.integer],
    terrain: tuple[NDArray[np.bool_], NDArray[np.bool_]],
    wet_count: NDArray[np.integer] | None = None,
) -> NDArray[np.uint16]:
    """Score bog-ore rules without deposit records or a regional bonus."""
    marsh, land = terrain
    peat = (peat_pm >= HALF) & land
    peat_edge = peat & neighbours(land & ~peat)
    values = np.zeros(peat.shape, dtype=np.uint16)
    values[peat] = 600
    if wet_count is not None:
        wet = (wet_count >= WET_HALF) & land
        values[wet] = np.maximum(values[wet], 450)
    values[peat_edge | (marsh & land)] = 900
    return values


def weighted(samples: NDArray[np.uint16], groups: NDArray[np.int32]) -> NDArray[np.uint16]:
    """Floor each source class's share, then floor the weighted class sum."""
    order = np.argsort(groups, axis=1, kind="stable")
    keys = np.take_along_axis(groups, order, axis=1)
    scores = np.take_along_axis(samples, order, axis=1).astype(np.uint32)
    positions = np.broadcast_to(np.arange(256, dtype=np.int32), keys.shape)
    starts = np.concatenate(
        (np.ones((len(keys), 1), dtype=bool), keys[:, 1:] != keys[:, :-1]), axis=1
    )
    ends = np.concatenate(
        (keys[:, :-1] != keys[:, 1:], np.ones((len(keys), 1), dtype=bool)), axis=1
    )
    next_end = np.minimum.accumulate(np.where(ends, positions + 1, 256)[:, ::-1], axis=1)[:, ::-1]
    shares = np.where(starts, (next_end - positions) * 1000 // 256, 0).astype(np.uint32)
    return ((shares * scores).sum(axis=1) // 1000).astype(np.uint16)


class PolygonClasses:
    """A projected extract and its explicit class scores, indexed by polygon part.

    `source` is one file, or the pieces of one extract in order. Pieces are joined into one layer, each read by
    fid, because where polygons overlap the earliest record of the whole extract wins.
    """

    def __init__(
        self,
        source: Path | Sequence[Path],
        columns: list[str],
        classes: dict[str, list[int]],
        width: int,
    ) -> None:
        if isinstance(source, Path):
            name = source.name
            features = read_features(source, columns)
        else:
            name = ", ".join(path.name for path in source)
            features = [row for path in source for row in read_features(path, columns, by_fid=True)]
        keys = ["|".join(values) for values, _ in features]
        missing = sorted(set(keys) - set(classes))
        if missing:
            raise ValueError(f"{name}: missing class codes {missing}")
        self.scores = np.asarray([classes[key] for key in keys], dtype=np.uint16).reshape(-1, width)
        ids = {key: index + 1 for index, key in enumerate(sorted(set(keys)))}
        self.groups = np.asarray([ids[key] for key in keys], dtype=np.int32)
        self.group_count = len(ids) + 1
        self.keys = np.asarray(keys)
        geometries = np.asarray([geometry for _, geometry in features], dtype=object)
        parts, self.parents = shapely.get_parts(geometries, return_index=True)
        self.tree = shapely.STRtree(parts)
        shapely.prepare(self.tree.geometries)

    def lookup(self, points: NDArray[np.object_]) -> NDArray[np.int32]:
        """Return source record indices; overlapping polygons choose the earliest record."""
        pairs = self.tree.query(points)
        matched = np.full(len(points), len(self.scores), dtype=np.int32)
        if pairs.shape[1]:
            inside = shapely.contains(self.tree.geometries[pairs[1]], points[pairs[0]])
            np.minimum.at(matched, pairs[0][inside], self.parents[pairs[1][inside]])
        matched[matched == len(self.scores)] = -1
        return matched


def piece_paths(materials: Path, manifest: dict[str, object], name: str) -> list[Path]:
    """The files of an extract that is stored in pieces, in manifest order."""
    source = next(source for source in manifest["source"] if source["id"] == name)
    return [materials / piece["extract"] for piece in source["piece"]]


def _source_layers(
    root: Path, manifest: dict[str, object], classes: dict[str, dict[str, list[int]]]
) -> dict[str, PolygonClasses]:
    paths = root / "materials" / "src"
    quaternary = piece_paths(root / "materials", manifest, "quaternary")
    return {
        "q": PolygonClasses(quaternary, ["QSED_CODE"], classes["quaternary"], 5),
        "nq": PolygonClasses(
            paths / "ni_superficial.gpkg", ["LEX_RCS"], classes["ni_superficial"], 5
        ),
        "b": PolygonClasses(paths / "bedrock.gpkg", ["NEWCODE", "LITHCODE"], classes["bedrock"], 2),
        "nb": PolygonClasses(paths / "ni_bedrock.gpkg", ["LEX_RCS"], classes["ni_bedrock"], 2),
        "peat": PolygonClasses(paths / "peat.gpkg", ["gridcode"], {"1": [1], "2": [2]}, 1),
    }


def _scored(layer: PolygonClasses, indices: NDArray[np.int32], width: int) -> NDArray[np.uint16]:
    result = np.zeros((len(indices), width), dtype=np.uint16)
    present = indices >= 0
    result[present] = layer.scores[indices[present]]
    return result


def _groups(layer: PolygonClasses, indices: NDArray[np.int32]) -> NDArray[np.int32]:
    result = np.zeros(len(indices), dtype=np.int32)
    present = indices >= 0
    result[present] = layer.groups[indices[present]]
    return result


def _sample_row(
    layers: dict[str, PolygonClasses],
    classes: dict[str, dict[str, list[int]]],
    columns: NDArray[np.integer],
    row: int,
    crop: Crop,
) -> tuple[NDArray[np.uint16], ...]:
    # Each cell is sampled at the centres of its 16 by 16 subcells.
    sx = (np.arange(16) + 0.5) / 16
    dx, dy = np.meshgrid(sx, sx)
    xs = (crop.origin[0] + columns[:, None] + dx.reshape(1, -1)) * CELL_M - HALF_WORLD_M
    ys = HALF_WORLD_M - (crop.origin[1] + row + dy.reshape(1, -1)) * CELL_M
    ys = np.broadcast_to(ys, xs.shape)
    points = shapely.points(xs.ravel(), ys.ravel())
    index = {name: layer.lookup(points) for name, layer in layers.items()}
    q = _scored(layers["q"], index["q"], 5)
    nq = _scored(layers["nq"], index["nq"], 5)
    b = _scored(layers["b"], index["b"], 2)
    nb = _scored(layers["nb"], index["nb"], 2)
    in_gsi = index["q"] >= 0
    in_ni_bedrock = index["nb"] >= 0
    # GSNI omits a superficial polygon where bedrock lies at or near the surface.
    uncovered_ni = ~in_gsi & (index["nq"] < 0) & in_ni_bedrock
    nq[uncovered_ni] = classes["ni_superficial"]["NO_SUPERFICIAL"]
    surface = np.where(in_gsi[:, None], q, nq)
    rock = np.where((index["b"] >= 0)[:, None], b, nb)
    surface_ids = np.where(
        in_gsi,
        _groups(layers["q"], index["q"]),
        layers["q"].group_count + _groups(layers["nq"], index["nq"]),
    )
    surface_ids[uncovered_ni] = layers["q"].group_count + layers["nq"].group_count
    peat = _scored(layers["peat"], index["peat"], 1)[:, 0]
    peat = np.where(index["peat"] >= 0, peat == 1, nq[:, 4] == 1)
    unresolved = classes.get("unclassified_bedrock", {})
    fallback = np.zeros(len(points), dtype=bool)
    for name, prefix in (("b", "gsi:"), ("nb", "gsni:")):
        selected = index[name] >= 0
        if name == "nb":
            selected &= index["b"] < 0
        keys = layers[name].keys[index[name][selected]]
        fallback[selected] = np.isin(
            keys, [key.removeprefix(prefix) for key in unresolved if key.startswith(prefix)]
        )
    n = len(columns)
    groups = surface_ids.reshape(n, 256)
    clay = weighted(surface[:, 0].reshape(n, 256), groups)
    fieldstone = weighted(surface[:, 1].reshape(n, 256), groups)
    quality = ((rock[:, 0] * surface[:, 2]).reshape(n, 256).sum(axis=1) // 256).astype(np.uint16)
    limestone = ((rock[:, 1] * surface[:, 2]).reshape(n, 256).sum(axis=1) // 256).astype(np.uint16)
    till = (surface[:, 3].reshape(n, 256).sum(axis=1) * 1000 // 256).astype(np.uint16)
    peat_pm = (peat.reshape(n, 256).sum(axis=1) * 1000 // 256).astype(np.uint16)
    fallback_pm = (fallback.reshape(n, 256).sum(axis=1) * 1000 // 256).astype(np.uint16)
    return clay, fieldstone, quality, limestone, till, peat_pm, fallback_pm


def review_bog_candidates(
    source: list[tuple[list[str], object]], reviews: list[dict[str, object]]
) -> list[dict[str, object]]:
    """Match every notes-based candidate to exactly one evidenced verdict."""
    candidates = {}
    for values, point in source:
        if not re.search(r"bog[\s-]*iron", " ".join(values[2:6]), re.IGNORECASE):
            continue
        number = int(float(values[0]))
        previous = candidates.get(number)
        if previous is not None and not previous[1].equals(point):
            raise ValueError(f"bog-ore record {number}: inconsistent points")
        candidates[number] = (values, point)
    verdicts = {}
    for row in reviews:
        number = row["minlocno"]
        if number in verdicts:
            raise ValueError(f"bog-ore record {number}: duplicate verdict")
        if (
            row.get("verdict") not in ("deposit", "excluded")
            or not str(row.get("reason", "")).strip()
        ):
            raise ValueError(f"bog-ore record {number}: invalid verdict or reason")
        verdicts[number] = row
    if missing := set(candidates) - set(verdicts):
        raise ValueError(f"bog-ore records missing verdicts: {sorted(missing)}")
    if extra := set(verdicts) - set(candidates):
        raise ValueError(f"bog-ore verdicts not candidates: {sorted(extra)}")
    return [
        {
            "id": number,
            "townland": candidates[number][0][1],
            "point": candidates[number][1],
            "verdict": verdicts[number]["verdict"],
            "reason": verdicts[number]["reason"],
        }
        for number in sorted(candidates)
    ]


def apply_bog_deposits(
    rules: NDArray[np.uint16],
    land: NDArray[np.bool_],
    crop: Crop,
    candidates: list[dict[str, object]],
) -> tuple[NDArray[np.uint16], list[tuple[int, int]], list[dict[str, object]]]:
    """Set reviewed deposit cells after the rules layer and list every candidate."""
    derived = rules.copy()
    eligible = []
    result = []
    for candidate in candidates:
        point = candidate["point"]
        x = math.floor((point.x + HALF_WORLD_M) / CELL_M) - crop.origin[0]
        y = math.floor((HALF_WORLD_M - point.y) / CELL_M) - crop.origin[1]
        on_land = 0 <= y < crop.height and 0 <= x < crop.width and bool(land[y, x])
        value = int(rules[y, x]) if on_land else None
        result.append({**candidate, "x": x, "y": y, "land": on_land, "rules": value})
        if candidate["verdict"] == "deposit" and on_land:
            eligible.append((x, y))
            derived[y, x] = 1000
    return derived, eligible, result


def _terrain(root: Path) -> tuple[NDArray[np.bool_], NDArray[np.bool_]]:
    terrain = tomllib.loads((root / "terrain.toml").read_text())
    keys = {entry["name"]: bytes.fromhex(entry["key"]) for entry in terrain["terrain"]}
    with Image.open(root / "terrain.png") as image:
        pixels = np.asarray(image.convert("RGB"))

    def equal(name: str) -> NDArray[np.bool_]:
        return np.all(pixels == np.frombuffer(keys[name], dtype=np.uint8), axis=2)

    return ~(equal("sea") | equal("lake")), equal("marsh")


def iron_lift(
    rules: NDArray[np.uint16],
    republic_land: NDArray[np.bool_],
    deposit_cells: list[tuple[int, int]],
) -> tuple[dict[str, int | float | None], bool]:
    """Measure the rules' deposit lift without allowing deposits to score themselves."""
    hits = republic_land & (rules >= IRON_THRESHOLD)
    land_cells = int(republic_land.sum())
    land_hit = int(hits.sum())
    eligible = [(x, y) for x, y in deposit_cells if republic_land[y, x]]
    deposits = len(eligible)
    deposits_hit = sum(bool(hits[y, x]) for x, y in eligible)
    defined = bool(land_cells and land_hit and deposits)
    lift = deposits_hit * land_cells / (deposits * land_hit) if defined else None
    report = {
        "land_cells": land_cells,
        "land_hit": land_hit,
        "deposits": deposits,
        "deposits_hit": deposits_hit,
        "lift": lift,
    }
    return report, defined and deposits_hit * 10 * land_cells >= 13 * deposits * land_hit


def read_iron_sites(path: Path) -> list[dict[str, object]]:
    """Validate the pinned Table 5.1 and gazetteer locators for every site."""
    rows = tomllib.loads(path.read_text())["site"]
    required = (
        "iid",
        "name",
        "county",
        "townland",
        "printed_grid",
        "reading",
        "list_source",
        "position_source",
        "easting_m",
        "northing_m",
        "latitude",
        "longitude",
    )
    seen = set()
    for row in rows:
        name = row.get("name", "unnamed")
        missing = [key for key in required if key not in row or str(row[key]).strip() == ""]
        if missing:
            raise ValueError(f"iron site {name}: missing {', '.join(missing)}")
        if row["iid"] in seen:
            raise ValueError(f"iron site {name}: duplicate IID {row['iid']}")
        seen.add(row["iid"])
    return rows


def ground_scale_for_row(global_row: int) -> int:
    """Reproduce the map catchment's fixed-point ground scale at the row centre."""
    y_metres = (global_row + 0.5) * CELL_M
    latitude = 2 * math.atan(math.exp((HALF_WORLD_M - y_metres) / 6_378_137)) - math.pi / 2
    return max(1, min(65536, math.floor(math.cos(latitude) * 65536 + 0.5)))


def reach_grids(
    ore: NDArray[np.uint16], crop: Crop, radii: tuple[int, int, int]
) -> tuple[list[NDArray[np.bool_]], NDArray[np.float64]]:
    """Find ore and mean decoded material around each centre by the game's integer test."""
    height, width = ore.shape
    result = [np.zeros_like(ore, dtype=bool) for _ in radii]
    means = np.zeros_like(ore, dtype=np.float64)
    for y in range(height):
        scale = ground_scale_for_row(crop.origin[1] + y)
        cell_scaled = int(CELL_M) * scale
        extent = (max(radii) * 65536 + cell_scaled - 1) // cell_scaled
        limit = [(radius * 65536) ** 2 for radius in radii]
        total = np.zeros(width, dtype=np.uint64)
        count = np.zeros(width, dtype=np.uint32)
        for dy in range(-extent, extent + 1):
            source_y = y + dy
            if not 0 <= source_y < height:
                continue
            for dx in range(-extent, extent + 1):
                distance2 = (dx * dx + dy * dy) * cell_scaled * cell_scaled
                if distance2 > max(limit) or abs(dx) >= width:
                    continue
                if dx >= 0:
                    target, source = slice(0, width - dx), slice(dx, width)
                else:
                    target, source = slice(-dx, width), slice(0, width + dx)
                values = ore[source_y, source]
                for index, boundary in enumerate(limit):
                    if distance2 <= boundary:
                        result[index][y, target] |= values >= IRON_THRESHOLD
                if distance2 <= limit[0]:
                    total[target] += values
                    count[target] += 1
        means[y] = np.divide(total, count, out=np.zeros(width, dtype=float), where=count != 0)
    return result, means


def site_best(values: NDArray[np.uint16], crop: Crop, x: int, y: int, radius: int) -> int:
    """Highest decoded value in a site's game catchment."""
    scale = ground_scale_for_row(crop.origin[1] + y)
    cell = int(CELL_M) * scale
    extent = (radius * 65536 + cell - 1) // cell
    limit = (radius * 65536) ** 2
    best = 0
    for dy in range(-extent, extent + 1):
        for dx in range(-extent, extent + 1):
            if (dx * dx + dy * dy) * cell * cell > limit:
                continue
            xx, yy = x + dx, y + dy
            if 0 <= yy < values.shape[0] and 0 <= xx < values.shape[1]:
                best = max(best, int(values[yy, xx]))
    return best


def iron_site_results(
    sites: list[dict[str, object]],
    crop: Crop,
    grids: list[NDArray[np.bool_]],
    means: NDArray[np.float64],
) -> list[dict[str, object]]:
    """Report each site's location and ore reach without making it a gate."""
    rows = []
    for site in sites:
        x, y = crop.cell_of(site["latitude"], site["longitude"])
        x, y = math.floor(x), math.floor(y)
        if not (0 <= y < means.shape[0] and 0 <= x < means.shape[1]):
            raise ValueError(f"iron site {site['name']}: outside map")
        rows.append(
            {
                "name": site["name"],
                "x": x,
                "y": y,
                "cohort": site.get("cohort", False),
                "county": site.get("county", ""),
                "reaches": [bool(grid[y, x]) for grid in grids],
                "mean": float(means[y, x]),
            }
        )
    return rows


def _report(
    root: Path,
    crop: Crop,
    outputs: tuple[dict[str, NDArray[np.uint16]], dict[str, NDArray[np.uint16]]],
    land: NDArray[np.bool_],
    evidence: dict[str, object],
) -> tuple[str, bool]:
    decoded, edited_decoded = outputs
    sites = evidence["sites"]
    fallback_pm = evidence["fallback"]
    fallback_count = evidence["fallback_count"]
    edits = evidence["edits"]
    lines = [
        "CK-496 material layer report; values are decoded thousandths.",
        "Source archives fetched 2026-12-06; GSNI used a generic browser User-Agent.",
        "Original and extract SHA-256 values are pinned in sources.toml; extract hashes were verified.",
    ]
    for name, values in edited_decoded.items():
        lines.append(f"{name} island_total_pm={int(values[land].sum())}")
    fallback_cells = int(fallback_pm[land].sum()) / 1000
    lines.append(
        f"unclassified_bedrock codes={fallback_count} land_cells={fallback_cells:.3f} projected_km2={fallback_cells * CELL_M * CELL_M / 1_000_000:.3f}"
    )
    locations = tomllib.loads(
        (root.parent.parent / "scenarios/ireland-768/locations.toml").read_text()
    )["location"]
    cashel = []
    for loc in locations:
        if loc["kind"] == "cashel":
            x, y = crop.cell_of(loc["lat"], loc["lon"])
            cashel.append(int(decoded["fieldstone"][int(y), int(x)]))
    field_mean = float(decoded["fieldstone"][land].mean())
    cashel_mean = float(np.mean(cashel))
    lines.append(
        f"fieldstone cashel_mean={cashel_mean:.3f} land_mean={field_mean:.3f} ratio={cashel_mean / field_mean:.3f}"
    )
    lon, lat = crop.centres()

    def mean_box(s: float, n: float, w: float, e: float) -> float:
        selected = land & (lat >= s) & (lat <= n) & (lon >= w) & (lon <= e)
        return float(decoded["limestone"][selected].mean())

    midland, wicklow = mean_box(53.0, 53.8, -8.5, -7.0), mean_box(52.8, 53.2, -6.6, -6.2)
    lines.append(
        f"limestone midland_mean={midland:.3f} wicklow_mean={wicklow:.3f} ratio={midland / wicklow if wicklow else float('inf'):.3f}"
    )
    for edit in edits:
        lines.append(
            f"edit {edit['layer']} ({edit['x']},{edit['y']}) derived={edit['derived']} edited={edit['edited']} evidence={edit['evidence']}"
        )
    republic = land & evidence["coverage"]
    lift, iron_passed = iron_lift(evidence["rules_iron"], republic, evidence["deposit_cells"])
    lift_value = f"{lift['lift']:.2f}" if lift["lift"] is not None else "undefined"
    lines.append(
        f"iron lift={lift_value} land_cells={lift['land_cells']} land_hit={lift['land_hit']} "
        f"deposits={lift['deposits']} deposits_hit={lift['deposits_hit']}"
    )
    for candidate in evidence["candidates"]:
        lines.append(
            f"deposit {candidate['id']} {candidate['townland']} verdict={candidate['verdict']} "
            f"cell=({candidate['x']},{candidate['y']}) land={candidate['land']} "
            f"rules={candidate['rules']} reason={candidate['reason']}"
        )
    kinds = tomllib.loads((root / "location_kinds.toml").read_text())["kind"]
    first = min(value for kind in kinds for value in kind.get("catchment_m", []))
    radii = (first, 3500, 5000)
    grids, means = reach_grids(decoded["iron_ore"], crop, radii)
    rows = iron_site_results(sites, crop, grids, means)
    for row in rows:
        readings = " ".join(
            f"reach_{radius}={yes}" for radius, yes in zip(radii, row["reaches"], strict=True)
        )
        lines.append(
            f"iron site={row['name']} cell=({row['x']},{row['y']}) {readings} mean_{first}={row['mean']:.3f}"
        )
        if not row["cohort"]:
            before = site_best(decoded["iron_ore"], crop, row["x"], row["y"], first)
            after = site_best(edited_decoded["iron_ore"], crop, row["x"], row["y"], first)
            lines.append(
                f"iron named={row['name']} before={before} byte={(before * 255 + 999) // 1000} after={after} byte={(after * 255 + 999) // 1000}"
            )
    republic_sites = [row for row in rows if row["cohort"] and row["county"] != "Antrim"]
    for index, radius in enumerate(radii):
        site_hits = sum(bool(row["reaches"][index]) for row in republic_sites)
        land_hits = int((grids[index] & republic).sum())
        land_count = int(republic.sum())
        lines.append(
            f"iron reach_{radius} republic_sites={site_hits}/{len(republic_sites)} republic_land={land_hits}/{land_count}"
        )
    site_mean = (
        sum(row["mean"] for row in republic_sites) / len(republic_sites) if republic_sites else 0
    )
    land_mean = float(means[republic].mean()) if republic.any() else 0
    lines.append(f"iron mean_{first} sites={site_mean:.3f} republic_land={land_mean:.3f}")
    checks = (
        cashel_mean >= 1.5 * field_mean,
        midland >= 3 * wicklow and midland > 0,
        iron_passed,
    )
    lines.append(
        "checks "
        + " ".join(
            f"{key}={'PASS' if ok else 'FAIL'}"
            for key, ok in zip(("cashel", "limestone", "iron"), checks, strict=True)
        )
    )
    return "\n".join(lines) + "\n", all(checks)


def derive(root: Path, destination: Path) -> bool:
    manifest = tomllib.loads((root / "materials/sources.toml").read_text())
    if "drainage" not in manifest:
        raise ValueError("sources.toml: the owner-provided drainage tiles are missing")
    for source in manifest["source"]:
        for file in source.get("piece", [source]):
            path = root / "materials" / file["extract"]
            if hashlib.sha256(path.read_bytes()).hexdigest() != file["sha256"]:
                raise ValueError(f"extract checksum mismatch: {path}")
    for key in ("iron_site_extract", "bog_ore_verdicts"):
        source = manifest[key]
        path = root / "materials" / source["extract"]
        if hashlib.sha256(path.read_bytes()).hexdigest() != source["sha256"]:
            raise ValueError(f"extract checksum mismatch: {path}")
    legend = root / "materials" / manifest["drainage"]["legend"]
    if hashlib.sha256(legend.read_bytes()).hexdigest() != manifest["drainage"]["legend_sha256"]:
        raise ValueError(f"legend checksum mismatch: {legend}")
    classes = tomllib.loads((root / "materials/classes.toml").read_text())
    crop = Crop.of_map_toml(root / "map.toml")
    wet, coverage = drainage_masks(root / "materials", crop, manifest["drainage"])
    layers = _source_layers(root, manifest, classes)
    land, marsh = _terrain(root)
    arrays = [np.zeros(land.shape, dtype=np.uint16) for _ in range(7)]
    for row in range(crop.height):
        cols = np.flatnonzero(land[row])
        if len(cols):
            for target, result in zip(
                arrays, _sample_row(layers, classes, cols, row, crop), strict=True
            ):
                target[row, cols] = result
        if row % 50 == 0:
            print(f"sampled row {row}/{crop.height}", flush=True)
    clay, fieldstone, quality, limestone, till, peat, fallback = arrays
    rules_iron = iron_values(peat, till, (marsh, land), wet)
    source = read_features(
        root / "materials/src/mineral.gpkg",
        [
            "MINLOCNO",
            "TOWNLAND",
            "NOTES1",
            "NOTES2",
            "NOTES3",
            "NOTES4",
        ],
    )
    verdicts = tomllib.loads((root / "materials/bog_ore_records.toml").read_text())["record"]
    candidates = review_bog_candidates(source, verdicts)
    iron, deposit_cells, candidates = apply_bog_deposits(rules_iron, land, crop, candidates)
    values = {
        "clay": clay,
        "fieldstone": fieldstone,
        "quality_stone": quality,
        "limestone": limestone,
        "iron_ore": iron,
    }
    edits = tomllib.loads((root / "materials/edits.toml").read_text()).get("edit", [])
    edited, applied = apply_edits(values, land, crop, edits)
    decoded = {name: decode(encode(layer)) for name, layer in values.items()}
    edited_decoded = {}
    for name, layer in edited.items():
        image = encode(layer)
        Image.fromarray(image).save(destination / f"material_{name}.png", compress_level=9)
        edited_decoded[name] = decode(image)
    sites = [
        {**site, "cohort": True} for site in read_iron_sites(root / "materials/iron_sites.toml")
    ]
    evidence = {
        "sites": sites + manifest["iron_site"],
        "fallback": fallback,
        "fallback_count": len(classes.get("unclassified_bedrock", {})),
        "edits": applied,
        "coverage": coverage,
        "rules_iron": decode(encode(rules_iron)),
        "deposit_cells": deposit_cells,
        "candidates": candidates,
    }
    report, passed = _report(root, crop, (decoded, edited_decoded), land, evidence)
    (destination / "report.txt").write_text(report)
    print(report, end="")
    return passed


def main() -> None:
    """Generate the images, or compare a fresh run with the committed output."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare without overwriting")
    args = parser.parse_args()
    root = Path(__file__).resolve().parent
    with tempfile.TemporaryDirectory(prefix="ck-materials-") as directory:
        output = Path(directory)
        passed = derive(root, output)
        for item in output.iterdir():
            target = root / ("materials" if item.name == "report.txt" else "") / item.name
            if args.check:
                if item.read_bytes() != target.read_bytes():
                    raise ValueError(f"derived output differs: {target}")
            else:
                target.write_bytes(item.read_bytes())
        if not passed:
            raise ValueError("material history checks failed; see materials/report.txt")


if __name__ == "__main__":
    main()
