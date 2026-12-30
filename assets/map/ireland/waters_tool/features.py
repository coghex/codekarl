"""Survey segments, lough outlines, river-network data types, and cross-survey pairing."""

from __future__ import annotations

import collections
import math
from collections.abc import Callable, Iterable, Sequence
from dataclasses import dataclass, field, replace
from itertools import pairwise
from typing import Any

from .model import (
    GROUND_M_PER_DEGREE,
    POINT_DECIMALS,
    SNAP_UNITS,
    LatLon,
    Polygon,
    clean_line,
    path_length_m,
)


@dataclass(frozen=True)
class Seg:
    """A survey river segment, oriented as the survey gives it."""

    code: str
    source: str
    order: int
    points: tuple[LatLon, ...]
    name: str | None = None
    water_body: str | None = None
    continua: str | None = None
    lake_code: str | None = None
    river_hint: str | None = None
    course: str | None = None
    course_kind: str = "river"
    twin: str | None = (
        None  # a line in both surveys (rule 7): the Irish survey's segment code, `code` being DAERA's
    )
    twin_order: int = 0  # ... and the stream order DAERA gives it, `order` being the Irish survey's

    @property
    def length_m(self) -> float:
        """The ground length of the segment."""
        return path_length_m(self.points)

    @property
    def codes(self) -> tuple[str, ...]:
        """Every segment code the line answers to: one, or two for a line that is in both surveys."""
        return (self.code, self.twin) if self.twin else (self.code,)

    @property
    def irish(self) -> bool:
        """Whether the Irish survey has the line (alone, or as one line with DAERA's)."""
        return self.source in ("epa", "both")

    @property
    def epa_order(self) -> int:
        """The stream order the Irish survey gives the line, 0 where it does not have it."""
        return self.order if self.source in ("epa", "both") else 0

    @property
    def ni_order(self) -> int:
        """The stream order DAERA gives the line, 0 where it does not have it."""
        return (
            self.order if self.source == "ni" else self.twin_order if self.source == "both" else 0
        )

    def label(self) -> str:
        """The line's code, with its second code where it has one, for a message."""
        return " / ".join(self.codes)


@dataclass(frozen=True)
class Outline:
    """A surveyed lake or tidal outline: a code, a name, its area and its polygons (each a shell and holes)."""

    code: str
    name: str
    area_km2: float
    polygons: tuple[Polygon, ...]
    source: str


def lines_of(geometry: dict[str, Any] | None) -> list[list[LatLon]]:
    """The lines of a GeoJSON geometry as (latitude, longitude)."""
    if not geometry:
        return []
    lines = {
        "LineString": [geometry.get("coordinates")],
        "MultiLineString": geometry.get("coordinates"),
    }.get(geometry.get("type", ""), [])
    return [[(c[1], c[0]) for c in line] for line in lines or [] if line]


def polygons_of(geometry: dict[str, Any] | None) -> list[Polygon]:
    """The polygons of a GeoJSON geometry; each is its rings in (latitude, longitude)."""
    if not geometry:
        return []
    kind = geometry.get("type")
    shapes = (
        [geometry["coordinates"]]
        if kind == "Polygon"
        else geometry["coordinates"]
        if kind == "MultiPolygon"
        else []
    )
    return [[[(c[1], c[0]) for c in ring] for ring in shape] for shape in shapes]


def epa_segments(collection: dict[str, Any]) -> list[Seg]:
    """The Irish EPA river network routes (`Segment_Code`, `EPA_Name`, `ORDER_`, `Continua`, `Lake_Waterbody_Code`)."""
    segments = []
    for feature in collection["features"]:
        props = feature["properties"]
        lines = lines_of(feature.get("geometry"))
        for number, line in enumerate(lines, 1):
            code = props["Segment_Code"] + (f"#{number}" if len(lines) > 1 else "")
            segments.append(
                Seg(
                    code,
                    "epa",
                    int(props["ORDER_"]),
                    tuple(line),
                    props.get("EPA_Name") or None,
                    None,
                    props.get("Continua") or None,
                    props.get("Lake_Waterbody_Code") or None,
                )
            )
    return segments


NI_MARKS = {
    "L": "L",
    "T": "T",
}  # DAERA's SEGMENT_TYPE `Y` is a plain river line; `L` is a lough line and `T` a tidal one


def ni_segments(collection: dict[str, Any]) -> list[Seg]:
    """DAERA's river segments (`RWB_CD`, `STRAHLER`, `SEGMENT_TYPE`); the survey gives no names. A line with an empty water-body code
    has none (the tidal Foyle, the Quoile's last reach)."""
    segments = []
    for feature in collection["features"]:
        props = feature["properties"]
        identifier = props.get("OBJECTID", feature.get("id"))
        for number, line in enumerate(lines_of(feature.get("geometry")), 1):
            suffix = f"#{number}" if number > 1 else ""
            segments.append(
                Seg(
                    f"{props['RWB_CD']}.{identifier}{suffix}",
                    "ni",
                    int(props["STRAHLER"]),
                    tuple(line),
                    None,
                    props["RWB_CD"] or None,
                    NI_MARKS.get(str(props.get("SEGMENT_TYPE") or "")),
                )
            )
    return segments


def outlines(
    collection: dict[str, Any],
    source: str,
    code: str,
    name: str,
    area: Callable[[dict[str, Any]], float],
) -> list[Outline]:
    """Lake or tidal outlines from a feature collection, in a fixed order."""
    result = []
    for feature in collection["features"]:
        props = feature["properties"]
        polygons = polygons_of(feature.get("geometry"))
        if polygons:
            result.append(
                Outline(
                    str(props.get(code) or "?"),
                    str(props.get(name) or "?"),
                    area(props),
                    tuple(polygons),
                    source,
                )
            )
    return sorted(result, key=lambda o: (o.name, o.code))


@dataclass
class Edge:
    """A survey segment with its river, its kind and its points running downstream."""

    seg: Seg
    river: str | None
    kind: str
    points: list[LatLon]
    synthetic: str | None = None

    @property
    def start(self) -> LatLon:
        """The upstream node."""
        return self.points[0]

    @property
    def end(self) -> LatLon:
        """The downstream node."""
        return self.points[-1]

    @property
    def length_m(self) -> float:
        """The ground length."""
        return path_length_m(self.points)


@dataclass
class Stretch:
    """A stretch of the network (format rule 2): one river, one kind, running downstream."""

    id: str = ""
    river: str = ""
    kind: str = "river"
    points: list[LatLon] = field(default_factory=list)
    ends: str = "sea"
    length_m: float = 0.0
    order: int = 0
    codes: tuple[str, ...] = ()
    start: LatLon = (0.0, 0.0)
    finish: LatLon = (0.0, 0.0)
    distance: float = 0.0
    note: str = ""
    course: str | None = None
    edges: list[Edge] = field(default_factory=list)
    survey_end: LatLon | None = (
        None  # the last survey point, where the run to open sea (rule 4) starts
    )
    run: tuple[LatLon, ...] = ()  # the points the tool added after it


@dataclass(frozen=True)
class Contest:
    """A line that two rivers' entries both reach (CK-354 rules 7 and 9): `river` has it, `other` lists it another way."""

    seg: Seg
    river: str
    other: str
    how: str  # how `river` has it: "segments", "name" or "water body"


@dataclass
class Network:
    """The built network: stretches in their written order, what the tool added, and the rivers it could not build."""

    stretches: list[Stretch] = field(default_factory=list)
    rivers: list[str] = field(default_factory=list)
    straight_lough: list[str] = field(default_factory=list)
    sea_runs: dict[str, float] = field(
        default_factory=dict
    )  # stretch id -> length in metres of the run the tool added
    contests: list[Contest] = field(default_factory=list)
    lough_as_river: dict[str, str] = field(default_factory=dict)
    failed: dict[str, str] = field(default_factory=dict)
    blockers: dict[str, list[tuple[str, str]]] = field(default_factory=dict)


def seg_kind(seg: Seg, reservoir_lakes: frozenset[str]) -> str:
    """ "lough" or "tidal" where the survey marks the line so, otherwise "river"; a line through a reservoir is a river."""
    if seg.course is not None:
        return seg.course_kind
    if seg.continua == "L":
        return "river" if seg.lake_code in reservoir_lakes else "lough"
    return "tidal" if seg.continua in ("T", "C") else "river"


def thin(
    points: Sequence[LatLon], tolerance_m: float, pinned: Iterable[LatLon] = ()
) -> list[LatLon]:
    """Douglas-Peucker thinning to a ground distance, keeping the two ends and any pinned point."""
    if len(points) < 3 or tolerance_m <= 0:  # noqa: PLR2004
        return list(points)
    mean = math.radians(sum(p[0] for p in points) / len(points))
    flat = [
        (p[1] * math.cos(mean) * GROUND_M_PER_DEGREE, p[0] * GROUND_M_PER_DEGREE) for p in points
    ]
    pins = set(pinned)
    must = [i for i, p in enumerate(points) if i in (0, len(points) - 1) or p in pins]
    keep = set(must)
    for low, high in pairwise(must):
        stack = [(low, high)]
        while stack:
            first, last = stack.pop()
            worst, split = 0.0, -1
            for index in range(first + 1, last):
                distance = _segment_distance(flat[index], flat[first], flat[last])
                if distance > worst:
                    worst, split = distance, index
            if worst > tolerance_m:
                keep.add(split)
                stack += [(first, split), (split, last)]
    return [p for i, p in enumerate(points) if i in keep]


def _segment_distance(
    point: tuple[float, float], a: tuple[float, float], b: tuple[float, float]
) -> float:
    d_x, d_y = b[0] - a[0], b[1] - a[1]
    square = d_x * d_x + d_y * d_y
    share = (
        0.0
        if square == 0
        else max(0.0, min(1.0, ((point[0] - a[0]) * d_x + (point[1] - a[1]) * d_y) / square))
    )
    return math.hypot(point[0] - a[0] - share * d_x, point[1] - a[1] - share * d_y)


class _Components:
    """Union-find over nodes."""

    def __init__(self) -> None:
        self.parent: dict[LatLon, LatLon] = {}

    def find(self, node: LatLon) -> LatLon:
        """The representative of a node's component (the smallest node it has met)."""
        self.parent.setdefault(node, node)
        while self.parent[node] != node:
            self.parent[node] = self.parent[self.parent[node]]
            node = self.parent[node]
        return node

    def union(self, a: LatLon, b: LatLon) -> None:
        """Joins two components under the smaller representative."""
        root_a, root_b = self.find(a), self.find(b)
        if root_a != root_b:
            self.parent[max(root_a, root_b)] = min(root_a, root_b)


def _snap_ends(segs: list[Seg]) -> list[Seg]:
    """Ends that differ by one unit of the written precision (about a metre: a rounding edge) become the same node."""
    units: dict[tuple[int, int], LatLon] = {}
    for seg in segs:
        for node in (seg.points[0], seg.points[-1]):
            units[(round(node[0] * 10**POINT_DECIMALS), round(node[1] * 10**POINT_DECIMALS))] = node
    components = _Components()
    for (lat, lon), node in units.items():
        for d_lat in range(-SNAP_UNITS, SNAP_UNITS + 1):
            for d_lon in range(-SNAP_UNITS, SNAP_UNITS + 1):
                other = units.get((lat + d_lat, lon + d_lon))
                if other is not None:
                    components.union(node, other)
    snapped = []
    for seg in segs:
        first, last = components.find(seg.points[0]), components.find(seg.points[-1])
        line = clean_line([first, *seg.points[1:-1], last])
        if len(line) >= 2:  # noqa: PLR2004
            snapped.append(replace(seg, points=tuple(line)))
    return snapped


PAIR_TOLERANCE_M = 2.0

PAIR_TOLERANCE_SHARE = 0.01


def pair_surveys(segs: Sequence[Seg]) -> list[Seg]:
    """Rule 7 (CK-354): a segment of the Irish survey and one of DAERA's with the same two end points and the same length, to
    within 2 m or 1 % of the Irish line's length (the larger), are one line. Pairing is one to one: where more than one line on
    either side fits, the pair with the closest lengths is taken first, then by code, and a line is paired at most once. The one
    line keeps DAERA's points, water-body code and segment code, and the Irish survey's segment code, name, mark and lake code
    where it has them (the Irish mark, then DAERA's)."""
    by_ends: dict[tuple[LatLon, LatLon], list[Seg]] = collections.defaultdict(list)
    for seg in segs:
        low, high = sorted((seg.points[0], seg.points[-1]))
        by_ends[(low, high)].append(seg)
    pairs: list[tuple[float, str, str]] = []
    for group in by_ends.values():
        irish = [s for s in group if s.source == "epa"]
        daera = [s for s in group if s.source == "ni"]
        for epa in irish:
            epa_length = epa.length_m
            for ni in daera:
                gap = abs(epa_length - ni.length_m)
                if gap <= max(PAIR_TOLERANCE_M, PAIR_TOLERANCE_SHARE * epa_length):
                    pairs.append((gap, epa.code, ni.code))
    by_code = {s.code: s for s in segs}
    taken: set[str] = set()
    merged: dict[str, Seg] = {}
    for _gap, epa_code, ni_code in sorted(pairs):
        if epa_code in taken or ni_code in taken:
            continue
        taken.update((epa_code, ni_code))
        epa, ni = by_code[epa_code], by_code[ni_code]
        merged[ni_code] = Seg(
            ni.code,
            "both",
            epa.order,
            ni.points,
            epa.name,
            ni.water_body,
            epa.continua or ni.continua,
            epa.lake_code,
            twin=epa.code,
            twin_order=ni.order,
        )
    return [
        merged.get(seg.code, seg) for seg in segs if not (seg.source == "epa" and seg.code in taken)
    ]
