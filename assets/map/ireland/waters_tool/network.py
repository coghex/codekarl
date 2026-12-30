"""River-network assembly, lough joining, orientation, and sea closure."""

from __future__ import annotations

import collections
import heapq
import math
from collections.abc import Iterable, Sequence
from dataclasses import dataclass, replace

from .features import (
    Contest,
    Edge,
    Network,
    Seg,
    Stretch,
    _Components,
    _snap_ends,
    pair_surveys,
    seg_kind,
    thin,
)
from .model import (
    MIN_ORDER,
    MOUTH_REACH_CELLS,
    SNAP_LIMIT_M,
    LatLon,
    Terrain,
    WatersError,
    clean_line,
    ground_m,
    path_length_m,
)
from .output import lough_has_lake
from .schema import Correction, RiverDef, Settings


def _prepare(segments: Sequence[Seg], corrections: Sequence[Correction]) -> list[Seg]:
    """Segments at the written precision, the lines both surveys have made one, without the ones a correction leaves out, plus the
    hand-drawn courses."""
    return _corrected(_cleaned(segments), corrections)


def _cleaned(segments: Sequence[Seg]) -> list[Seg]:
    """Segments at the written precision, with their ends snapped and the lines that are in both surveys paired (rule 7)."""
    cleaned = []
    for seg in segments:
        line = clean_line(seg.points)
        if len(line) >= 2:  # noqa: PLR2004
            cleaned.append(replace(seg, points=tuple(line)))
    return pair_surveys(_snap_ends(cleaned))


def _corrected(cleaned: Sequence[Seg], corrections: Sequence[Correction]) -> list[Seg]:
    """The segments without the ones a correction leaves out, plus the hand-drawn courses; a segment is named by either of its
    codes or by its water body."""

    def matches(seg: Seg, codes: Iterable[str]) -> bool:
        return any(c in codes for c in seg.codes) or (
            seg.water_body is not None and seg.water_body in codes
        )

    for correction in corrections:
        codes = set(correction.omit) | set(correction.replaces)
        if codes and not any(matches(seg, codes) for seg in cleaned):
            message = (
                f"correction {correction.id}: the survey has none of its segments {sorted(codes)}"
            )
            raise WatersError(message)
    result = list(cleaned)
    for correction in corrections:
        codes = set(correction.omit) | set(correction.replaces)
        gone = [seg for seg in result if matches(seg, codes)]
        result = [seg for seg in result if not matches(seg, codes)]
        if correction.course:
            result.append(_course_seg(correction, gone, result))
    return result


def _course_seg(correction: Correction, replaced: Sequence[Seg], rest: Sequence[Seg]) -> Seg:
    """A hand-drawn course, its ends snapped to the nodes where the segments it stands in for met the rest."""
    kept_nodes = {n for seg in rest for n in (seg.points[0], seg.points[-1])}
    boundary = sorted({n for seg in replaced for n in (seg.points[0], seg.points[-1])} & kept_nodes)
    points = clean_line(correction.course)
    if len(boundary) == 1:
        # rule 6: the segments it stands in for met the rest of the river at one point only, so the course starts there and its far
        # end is free: it is the river's last reach
        node = boundary[0]
        if ground_m(node, points[-1]) < ground_m(node, points[0]):
            points.reverse()
        if ground_m(node, points[0]) > SNAP_LIMIT_M:
            message = f"correction {correction.id}: the course does not meet the river where the survey segments it replaces did"
            raise WatersError(message)
        points = clean_line([node, *points[1:]])
    elif boundary:
        first = min(boundary, key=lambda n: (ground_m(n, points[0]), n))
        others = [n for n in boundary if n != first] or boundary
        last = min(others, key=lambda n: (ground_m(n, points[-1]), n))
        if (
            first == last
            or max(ground_m(first, points[0]), ground_m(last, points[-1])) > SNAP_LIMIT_M
        ):
            message = f"correction {correction.id}: the course does not meet the river where the survey segments it replaces did"
            raise WatersError(message)
        points = [first, *points[1:-1], last]
    order = max((seg.order for seg in replaced), default=MIN_ORDER)
    return Seg(
        f"course:{correction.id}",
        "course",
        order,
        tuple(points),
        river_hint=correction.river,
        course=correction.id,
        course_kind=correction.kind,
    )


def _piece_mouth(ends: Sequence[LatLon], terrain: Terrain) -> LatLon | None:
    """Rule 2: the one mouth of a piece that reaches no open sea: of its loose ends, the one with the shortest way to open sea by rule 4
    (ties to the first by position); where none has one, the one nearest a sea cell within 30 cells (a river's survey line can stop
    short of the sea, at the head of its estuary). None where the piece has no sea in reach."""
    ways = [(run.cells, n) for n in ends if (run := terrain.sea_run(n)) is not None]
    if ways:
        return min(ways)[1]
    reach = [(d, n) for n in ends if (d := terrain.sea_distance(n)) is not None]
    return min(reach)[1] if reach else None


def _join_loughs(raws: Sequence[Seg], terrain: Terrain) -> tuple[list[Seg], set[LatLon]]:
    """Joins each piece of network with no mouth to another one through the lough they both touch (the survey has no
    line through some loughs), and returns the segments with the mouths: the line ends in open sea (rule 1) and one loose end of
    each piece that reaches none (rule 2)."""
    segs = list(raws)
    degree: collections.Counter[LatLon] = collections.Counter(
        n for s in segs for n in (s.points[0], s.points[-1])
    )
    components = _Components()
    for seg in segs:
        components.union(seg.points[0], seg.points[-1])
    # rule 1 (CK-354): the end of a survey line that lies in an open-sea cell is at the sea; nothing else is a mouth for being tidal
    # or near the coast
    mouths = {n for n in degree if terrain.open_sea(n)}
    by_patch: dict[int, list[LatLon]] = collections.defaultdict(list)
    for node, count in sorted(degree.items()):
        if count == 1 and node not in mouths and (patch := terrain.patch_near(node)) is not None:
            by_patch[patch].append(node)
    changed = True
    while changed:
        changed = False
        with_mouth = {components.find(n) for n in mouths}
        for root in sorted(
            {components.find(n) for ends in by_patch.values() for n in ends} - with_mouth
        ):
            for _patch, ends in sorted(by_patch.items()):
                own = [n for n in ends if components.find(n) == root and degree[n] == 1]
                others = [n for n in ends if components.find(n) != root and degree[n] == 1]
                if own and others:
                    node = own[0]
                    other = min(others, key=lambda n: (ground_m(node, n), n))
                    segs.append(
                        Seg(
                            f"lough-join:{node[0]:.5f},{node[1]:.5f}",
                            "join",
                            MIN_ORDER,
                            (node, other),
                            course_kind="lough",
                            course="join",
                        )
                    )
                    degree[node] += 1
                    degree[other] += 1
                    components.union(node, other)
                    changed = True
                    break
            if changed:
                break
    ends_by_root: dict[LatLon, list[LatLon]] = collections.defaultdict(list)
    for node, count in sorted(degree.items()):
        if count == 1:
            ends_by_root[components.find(node)].append(node)
    for root in sorted(set(ends_by_root) - {components.find(n) for n in mouths}):
        if (mouth := _piece_mouth(ends_by_root[root], terrain)) is not None:
            mouths.add(mouth)
    return segs, mouths


def _orient(segs: Sequence[Seg], mouths: set[LatLon]) -> tuple[dict[LatLon, float], list[Edge]]:
    """Each node's length to the nearest mouth, and every line turned to run downstream (towards the nearer end to a mouth)."""
    links: dict[LatLon, list[tuple[LatLon, float]]] = collections.defaultdict(list)
    for seg in segs:
        length = seg.length_m
        links[seg.points[0]].append((seg.points[-1], length))
        links[seg.points[-1]].append((seg.points[0], length))
    distance: dict[LatLon, float] = {}
    queue = [(0.0, node) for node in sorted(mouths)]
    heapq.heapify(queue)
    while queue:
        far, node = heapq.heappop(queue)
        if node in distance:
            continue
        distance[node] = far
        for other, length in links[node]:
            if other not in distance:
                heapq.heappush(queue, (far + length, other))
    edges = []
    for seg in sorted(segs, key=lambda s: (s.points[0], s.points[-1], s.code)):
        first, last = seg.points[0], seg.points[-1]
        d_first, d_last = distance.get(first, math.inf), distance.get(last, math.inf)
        forward = d_first > d_last if d_first != d_last else first > last
        edges.append(
            Edge(
                seg,
                seg.river_hint,
                "river",
                list(seg.points) if forward else list(reversed(seg.points)),
                "lough" if seg.source == "join" else None,
            )
        )
    return distance, edges


def _claim(edges: list[Edge], rivers: Sequence[RiverDef], known: frozenset[str]) -> list[Contest]:
    """Gives each edge its river, in this order (CK-354 rule 9): the river that lists it in `segments` (by either of its codes);
    failing that, the river that lists its Irish name; failing that, the river that lists its water body; failing that, a river
    that runs on into it: the unnamed Irish lines (through loughs and tidal water, and the few the EPA does not name) and the
    joins the tool added that run on from a river's end, the larger river taking a line two rivers both reach. Returns the lines
    that two rivers' entries both reach, with the river that has each. Raises `WatersError` for a code the survey does not have and
    for a line listed in the `segments` of two rivers."""
    by_segment: dict[str, str] = {}
    for river in rivers:
        for code in river.segments:
            if code not in known:
                message = f"river {river.id}: the survey has no segment {code!r}"
                raise WatersError(message)
            by_segment[code] = river.id
    by_name = {n: r.id for r in rivers for n in r.epa_names}
    by_code = {c: r.id for r in rivers for c in r.rwb_codes}
    contests: list[Contest] = []
    for edge in edges:
        if edge.river is not None:
            continue
        listed = [(c, by_segment[c]) for c in edge.seg.codes if c in by_segment]
        if len({river for _, river in listed}) > 1:
            (code_a, river_a), (code_b, river_b) = listed[0], listed[1]
            message = f"line {edge.seg.label()} is in the segments of rivers {river_a} (as {code_a}) and {river_b} (as {code_b})"
            raise WatersError(message)
        named = by_name.get(edge.seg.name or "")
        bodied = by_code.get(edge.seg.water_body or "")
        owner, how = (
            (listed[0][1], "segments")
            if listed
            else (named, "name")
            if named
            else (bodied, "water body")
        )
        edge.river = owner
        contests += [
            Contest(edge.seg, owner or "", other, how)
            for other in sorted({r for r in (named, bodied) if r and r != owner})
        ]
    starting: dict[LatLon, list[Edge]] = collections.defaultdict(list)
    for edge in edges:
        starting[edge.start].append(edge)
    biggest = {r.id: max([e.seg.order for e in edges if e.river == r.id] or [0]) for r in rivers}
    for river in sorted((r.id for r in rivers), key=lambda i: (-biggest[i], i)):
        queue = collections.deque(sorted(e.end for e in edges if e.river == river))
        seen: set[LatLon] = set()
        while queue:
            node = queue.popleft()
            if node in seen:
                continue
            seen.add(node)
            for edge in starting[node]:
                runs_on = (edge.seg.name is None and edge.seg.irish) or edge.seg.source == "join"
                if edge.river is None and runs_on:
                    edge.river = river
                    queue.append(edge.end)
    return contests


@dataclass
class Graph:
    """The survey lines of a build, joined, oriented downstream and measured: what depends on the terrain, not on the list."""

    distance: dict[LatLon, float]
    edges: list[Edge]
    known: frozenset[str] = (
        frozenset()
    )  # every segment code the survey has, before a correction leaves any out


def prepare_graph(
    segments: Sequence[Seg], terrain: Terrain, corrections: Sequence[Correction] = ()
) -> Graph:
    """Segments at the written precision, the lines both surveys have made one, corrections applied, loughs joined, every line
    turned to run downstream."""
    cleaned = _cleaned(segments)
    known = frozenset(code for seg in cleaned for code in seg.codes)
    joined, mouths = _join_loughs(_corrected(cleaned, corrections), terrain)
    distance, edges = _orient(joined, mouths)
    return Graph(distance, edges, known)


class _RiverErrors(Exception):
    """The rivers a build could not make, each with why."""

    def __init__(
        self, problems: dict[str, str], blockers: dict[str, list[tuple[str, str]]]
    ) -> None:
        super().__init__(problems)
        self.problems = problems
        self.blockers = blockers


def build_network(  # noqa: PLR0913 -- the list, the terrain and each optional rule are separate inputs
    segments: Sequence[Seg],
    rivers: Sequence[RiverDef],
    terrain: Terrain,
    settings: Settings | None = None,
    corrections: Sequence[Correction] = (),
    reservoir_lakes: frozenset[str] = frozenset(),
    *,
    tolerant: bool = False,
    graph: Graph | None = None,
) -> Network:
    """The network of the listed rivers (design 4.1, format rules 2 and 3). Raises `WatersError` naming each river that cannot
    be built; with `tolerant` those rivers are left out and named in `Network.failed` instead."""
    failed: dict[str, str] = {}
    blockers: dict[str, list[tuple[str, str]]] = {}
    graph = graph or prepare_graph(segments, terrain, corrections)
    while True:
        listed = [r for r in rivers if r.id not in failed]
        try:
            network = _build_once(graph, listed, terrain, settings or Settings(), reservoir_lakes)
        except _RiverErrors as errors:
            if not tolerant:
                message = "; ".join(f"river {r}: {m}" for r, m in sorted(errors.problems.items()))
                raise WatersError(message) from None
            failed.update(errors.problems)
            for river_id, found in errors.blockers.items():
                known = blockers.setdefault(river_id, [])
                known += [b for b in found if b not in known]
            continue
        network.failed = failed
        network.blockers = blockers
        return network


def _close_at_sea(edges: list[Edge], terrain: Terrain) -> list[Edge]:
    """Cuts each line at its first vertex in open sea and drops the lines that lie beyond one."""
    dead: set[LatLon] = set()
    kept: list[Edge] = []
    for edge in edges:
        if terrain.open_sea(edge.start):
            dead.add(edge.end)
            continue
        cut = next((i for i, p in enumerate(edge.points) if i > 0 and terrain.open_sea(p)), None)
        if cut is not None and cut < len(edge.points) - 1:
            dead.add(edge.end)
            edge.points = edge.points[: cut + 1]
        kept.append(edge)
    while True:
        beyond = [e for e in kept if e.start in dead]
        if not beyond:
            return kept
        dead.update(e.end for e in beyond)
        kept = [e for e in kept if e.start not in dead]


def _build_once(  # noqa: PLR0912, PLR0915 -- one pass over the graph reads best in one place
    graph: Graph,
    rivers: Sequence[RiverDef],
    terrain: Terrain,
    settings: Settings,
    reservoir_lakes: frozenset[str],
) -> Network:
    distance = graph.distance
    edges = [
        Edge(e.seg, e.seg.river_hint, e.kind, list(e.points), e.synthetic) for e in graph.edges
    ]
    for edge in edges:
        edge.kind = "lough" if edge.synthetic else seg_kind(edge.seg, reservoir_lakes)
    contests = _claim(edges, rivers, graph.known)
    problems = {
        r.id: "its source matches no segment of the survey"
        for r in rivers
        if not any(e.river == r.id for e in edges)
    }
    blockers: dict[str, list[tuple[str, str]]] = {}
    selected = _close_at_sea([e for e in edges if e.river is not None], terrain)
    chosen = {id(e) for e in selected}
    starts: dict[LatLon, list[Edge]] = collections.defaultdict(list)
    enters: dict[LatLon, list[Edge]] = collections.defaultdict(list)
    leaving: dict[LatLon, list[Edge]] = collections.defaultdict(list)
    for edge in selected:
        starts[edge.start].append(edge)
        enters[edge.end].append(edge)
    for edge in edges:
        leaving[edge.start].append(edge)

    def far(node: LatLon) -> float:
        return distance.get(node, 0.0)

    main = {
        node: min(out, key=lambda e: (far(e.end), e.seg.code, e.points))
        for node, out in starts.items()
    }
    follows: dict[int, Edge] = {}
    for edge in selected:
        onward = main.get(edge.end)
        if (
            onward is not None
            and len(enters[edge.end]) == 1
            and onward.river == edge.river
            and onward.kind == edge.kind
            and edge.seg.course is None
            and onward.seg.course is None
        ):
            follows[id(edge)] = onward
    continued = {id(e) for e in follows.values()}
    stretches: list[Stretch] = []
    stretch_of: dict[int, Stretch] = {}
    for edge in sorted(
        (e for e in selected if id(e) not in continued),
        key=lambda e: (-far(e.start), e.start, e.points, e.seg.code),
    ):
        chain = [edge]
        while id(chain[-1]) in follows:
            chain.append(follows[id(chain[-1])])
        points = list(chain[0].points)
        for link in chain[1:]:
            points.extend(link.points[1:])
        stretch = Stretch(
            river=edge.river or "",
            kind=edge.kind,
            points=points,
            length_m=sum(e.length_m for e in chain),
            order=max(e.seg.order for e in chain),
            codes=tuple(e.seg.code for e in chain),
            start=edge.start,
            finish=chain[-1].end,
            distance=far(edge.start),
            edges=chain,
        )
        stretches.append(stretch)
        stretch_of.update({id(member): stretch for member in chain})
    for river in rivers:
        own = sorted(
            (s for s in stretches if s.river == river.id),
            key=lambda s: (-round(s.distance, 3), s.start, s.finish),
        )
        for number, stretch in enumerate(own, 1):
            stretch.id = f"{river.id}-{number:02d}"
    network = Network()
    for stretch in stretches:
        onward = main.get(stretch.finish)
        if onward is not None:
            stretch.ends = stretch_of[id(onward)].id
        elif terrain.open_sea(stretch.finish):
            stretch.ends = "sea"
        elif unlisted := [
            e for e in leaving[stretch.finish] if e.river is None and id(e) not in chosen
        ]:
            other = unlisted[0].seg
            at = f"{other.label()} at {stretch.finish[0]:.5f}, {stretch.finish[1]:.5f}"
            problems.setdefault(
                stretch.river,
                f"it ends at {other.name or other.water_body or other.code}, which is not in the list (segment {at}; list its name, its water body or its segment code)",
            )
            blocker = (
                ("epa_names", other.name)
                if other.name
                else ("rwb_codes", other.water_body)
                if other.water_body
                else ("segments", other.code)
            )
            if blocker not in blockers.setdefault(stretch.river, []):
                blockers[stretch.river].append(blocker)
        elif (run := terrain.sea_run(stretch.finish)) is not None:
            stretch.survey_end = stretch.finish
            stretch.run = run.points
            stretch.points.extend(run.points)
            stretch.note = "its last run to the open sea is a line through sea cells the tool added"
        else:
            problems.setdefault(stretch.river, _no_way_to_sea(stretch.finish, terrain))
    if problems:
        raise _RiverErrors(problems, blockers)
    pins = {node for node, out in starts.items() if len(out) > 1}
    for stretch in stretches:
        if any(e.synthetic for e in stretch.edges):
            stretch.note = "the survey has no line through this lough: the ends are joined by a straight line the tool added"
        # thinning keeps the stretch's last survey point and every point the run adds (rule 4): a line between two sea points can
        # cross land
        kept = pins | set(stretch.run) | ({stretch.survey_end} if stretch.survey_end else set())
        thinned = thin(stretch.points, settings.simplify_m, kept)
        if (
            stretch.kind == "lough"
            and lough_has_lake(stretch.points, terrain)
            and not lough_has_lake(thinned, terrain)
        ):
            thinned = stretch.points  # thinning would move every midpoint out of the lake
        stretch.points = thinned
    network.stretches = sorted(stretches, key=lambda s: (s.river, s.id))
    network.rivers = sorted({s.river for s in stretches})
    network.straight_lough = [s.id for s in network.stretches if any(e.synthetic for e in s.edges)]
    network.sea_runs = {
        s.id: path_length_m([s.survey_end, *s.run]) for s in network.stretches if s.survey_end
    }
    network.contests = contests
    return network


def _no_way_to_sea(finish: LatLon, terrain: Terrain) -> str:
    """Rule 5: why a stretch that ends short of open sea gets no run: its last point, and how many cells it is from the sea."""
    where = f"{finish[0]:.5f}, {finish[1]:.5f}"
    far = terrain.sea_distance(finish)
    if far == 0:
        return (
            f"it ends at {where} in sea that has no way to open sea (a pool), 0 cells from the sea"
        )
    cells = f"{far} cells" if far is not None else f"more than {MOUTH_REACH_CELLS} cells"
    return f"it ends inland at {where}, {cells} from the sea, short of open sea or a listed river: it needs a hand-drawn course or the sea it lacks"
