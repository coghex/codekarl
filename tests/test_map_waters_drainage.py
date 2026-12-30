"""CK-348: Ireland water import tooling tests for duplicate-course detection and drained areas."""

import math
import sys
import unittest
from collections.abc import Callable, Sequence
from itertools import pairwise
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
from map_waters_fix import (
    CROP,
    LOUGH_ROW,
    MAIN_1,
    MAIN_2,
    SEA_COLUMNS,
    TRIB,
    VALLEY_TURNS,
    Dyn,
    W,
    at,
    build,
    cell_km2,
    centre,
    flat_areas,
    river,
    segment,
    signature,
    terrain_rows,
)


class CoursesTwice(unittest.TestCase):
    """CK-354 rule 9: the report's section "Courses built twice"."""

    @staticmethod
    def stretch(identifier: str, points: list[tuple[float, float]]) -> Dyn:
        return W.Stretch(id=identifier, points=points)

    def test_two_courses_ten_metres_apart_for_four_hundred_metres_are_listed_and_a_crossing_is_not(
        self,
    ) -> None:
        lat, lon = 53.0, -8.0
        step = 0.0064  # about 430 m of longitude here
        shift = 10 / 111_319.49  # 10 m of latitude
        network = W.Network(
            stretches=[
                self.stretch("a-01", [(lat, lon), (lat, lon + step)]),
                self.stretch("b-01", [(lat + shift, lon), (lat + shift, lon + step)]),
                self.stretch("c-01", [(lat - 0.01, lon + step / 2), (lat + 0.01, lon + step / 2)]),
            ]
        )
        [(first, second, length)] = W.courses_built_twice(network)
        self.assertEqual((first, second), ("a-01", "b-01"))
        self.assertGreaterEqual(length, 400.0)
        self.assertIn("a-01 and b-01", "\n".join(W._twice_report(network)))
        self.assertIn("1 pairs", "\n".join(W._twice_report(network)))

    @staticmethod
    def straight(
        lat: float, length_m: float, points: int, along_m: float = 0.0
    ) -> list[tuple[float, float]]:
        """A line along a parallel of latitude: `points` collinear points over `length_m` metres (the report's own flat scale), starting
        `along_m` metres east of longitude -8."""
        scale = 111_319.49 * math.cos(math.radians(lat))
        return [
            (lat, -8.0 + (along_m + length_m * i / (points - 1)) / scale) for i in range(points)
        ]

    def test_two_sparse_courses_24_8_metres_apart_are_found_as_the_dense_ones_are(self) -> None:
        """Review 2: nearness is to the other course's line segments, not between sampled points, so two straight courses given by their
        endpoints are listed just as the same courses with 180 collinear vertices are."""
        shift = 24.81 / 111_319.49
        found = []
        for points in (2, 181):
            network = W.Network(
                stretches=[
                    self.stretch("a-01", self.straight(53.4, 420.5, points)),
                    self.stretch("b-01", self.straight(53.4 + shift, 420.5, points, along_m=4.9)),
                ]
            )
            [(first, second, length)] = W.courses_built_twice(network)
            self.assertEqual((first, second), ("a-01", "b-01"), points)
            found.append(length)
        self.assertAlmostEqual(found[0], found[1], delta=15.0)
        self.assertAlmostEqual(
            found[0], 415.6, delta=15.0
        )  # the courses share 415.6 m of their length
        far = 26.0 / 111_319.49  # beyond 25 m: not listed, sparse or dense
        for points in (2, 181):
            network = W.Network(
                stretches=[
                    self.stretch("a-01", self.straight(53.4, 420.5, points)),
                    self.stretch("b-01", self.straight(53.4 + far, 420.5, points, along_m=4.9)),
                ]
            )
            self.assertEqual(W.courses_built_twice(network), [], points)

    @staticmethod
    def north_south(lat: float, lon: float, points: int) -> list[tuple[float, float]]:
        """A line due north over 0.005 degrees of latitude (556.6 m), `points` collinear points."""
        return [(lat + 0.005 * i / (points - 1), lon) for i in range(points)]

    def test_distance_is_local_ground_distance_in_the_north_and_the_south(self) -> None:
        """Review 3: at 55.5 N lines 23.96 m apart are within 25 m (a fixed 53.4 N scale said 25.22); at 51.5 N lines 25.64 m apart are not
        (it said 24.56)."""
        for lat, apart, listed in ((55.5, 23.96, True), (51.5, 25.64, False)):
            shift = apart / (111_319.49 * math.cos(math.radians(lat + 0.0025)))
            for points in (2, 40):
                network = W.Network(
                    stretches=[
                        self.stretch("a-01", self.north_south(lat, -8.0, points)),
                        self.stretch("b-01", self.north_south(lat, -8.0 + shift, points)),
                    ]
                )
                found = W.courses_built_twice(network)
                self.assertEqual(bool(found), listed, (lat, points))
                if listed:
                    self.assertAlmostEqual(found[0][2], 556.6, delta=2.0)

    def test_a_pair_near_the_300_metre_threshold_has_the_same_outcome_sparse_or_dense(self) -> None:
        """Review 3: parallel courses 24.49 m apart; the band round each reaches 5.03 m past the other's end, so a pair that overlaps by
        300 m is credited 305.03 m and one that overlaps by 288 m is credited 293.03 m, whatever the vertices."""
        shift = 24.49 / 111_319.49
        for along, listed in ((100.0, True), (112.0, False)):
            for points in (2, 181):
                network = W.Network(
                    stretches=[
                        self.stretch("a-01", self.straight(53.4, 400.0, points)),
                        self.stretch(
                            "b-01", self.straight(53.4 + shift, 400.0, points, along_m=along)
                        ),
                    ]
                )
                found = W.courses_built_twice(network)
                self.assertEqual(bool(found), listed, (along, points))
                if listed:
                    self.assertAlmostEqual(found[0][2], 305.03, delta=0.5)

    @staticmethod
    def plane(points: list[tuple[float, float]], lat: float = 53.4) -> list[tuple[float, float]]:
        """Points given in metres east and north of (lat, -8.0), as latitude and longitude."""
        scale = 111_319.49 * math.cos(math.radians(lat))
        return [(lat + y / 111_319.49, -8.0 + x / scale) for x, y in points]

    @staticmethod
    def with_midpoints(points: list[tuple[float, float]], times: int) -> list[tuple[float, float]]:
        """The same line with collinear vertices inserted into every segment, `times` rounds."""
        for _ in range(times):
            points = [
                q for a, b in pairwise(points) for q in (a, ((a[0] + b[0]) / 2, (a[1] + b[1]) / 2))
            ] + [points[-1]]
        return points

    def listed(self, first: list[tuple[float, float]], second: list[tuple[float, float]]) -> float:
        """What the report credits a pair of courses, 0 where it lists none."""
        network = W.Network(stretches=[self.stretch("a-01", first), self.stretch("b-01", second)])
        found = W.courses_built_twice(network)
        return found[0][2] if found else 0.0

    def test_curved_courses_are_credited_alike_however_many_vertices_describe_them(self) -> None:
        """Two concentric arcs 20 m apart over about 400 m: the length is the same with every segment split into collinear pieces."""

        def arc(radius: float, steps: int) -> list[tuple[float, float]]:
            span = 400.0 / 500.0  # radians, so the inner arc is 400 m
            return self.plane(
                [
                    (radius * math.sin(span * i / steps), radius * math.cos(span * i / steps))
                    for i in range(steps + 1)
                ]
            )

        inner, outer = arc(500.0, 24), arc(520.0, 24)
        base = self.listed(inner, outer)
        self.assertGreater(base, 380.0)
        for times in (1, 3):
            self.assertAlmostEqual(
                self.listed(self.with_midpoints(inner, times), self.with_midpoints(outer, times)),
                base,
                delta=0.05,
            )

    def test_courses_that_cross_are_credited_only_for_the_length_near_the_crossing(self) -> None:
        """Crossing at 5 degrees the two lines stay within 25 m of each other for 2 x 25 / sin 5 = 573.7 m each; at 10 degrees for 288 m."""
        for degrees, expected in ((5.0, 573.7), (10.0, 0.0), (90.0, 0.0)):
            angle = math.radians(degrees)
            first = self.plane([(-1500.0, 0.0), (1500.0, 0.0)])
            second = self.plane(
                [
                    (-1500.0 * math.cos(angle), -1500.0 * math.sin(angle)),
                    (1500.0 * math.cos(angle), 1500.0 * math.sin(angle)),
                ]
            )
            self.assertAlmostEqual(self.listed(first, second), expected, delta=1.0, msg=degrees)
            self.assertAlmostEqual(
                self.listed(self.with_midpoints(first, 3), second), expected, delta=1.0, msg=degrees
            )

    def test_one_course_beside_another_for_the_whole_of_its_length_is_credited_what_the_shorter_runs(
        self,
    ) -> None:
        """A 400 m course 15 m from the middle of a 1,000 m one: credited 400 m (what the long one runs beside it is 400 m and the two band ends,
        which is more); a 200 m one is not listed; the same course twice is listed at its full length."""
        long = self.plane([(0.0, 0.0), (1000.0, 0.0)])
        inside = self.plane([(300.0, 15.0), (700.0, 15.0)])
        self.assertAlmostEqual(self.listed(long, inside), 400.0, delta=0.5)
        self.assertAlmostEqual(self.listed(inside, long), 400.0, delta=0.5)
        small = self.plane([(400.0, 15.0), (600.0, 15.0)])
        self.assertEqual(self.listed(long, small), 0.0)
        self.assertAlmostEqual(self.listed(long, long), 1000.0, delta=0.5)

    def test_a_course_that_bends_away_is_credited_only_while_it_is_within_25_metres(self) -> None:
        """A course 10 m from another for 400 m that then turns away at 45 degrees: its own length within 25 m is the 400 m and the 15 m of rise
        it takes to leave the band, 15 x sqrt 2 along the turn; the other course's is longer (to x = 390 + 25 sqrt 2), so the lesser is credited."""
        straight = self.plane([(0.0, 0.0), (2000.0, 0.0)])
        bent = self.plane([(0.0, 10.0), (400.0, 10.0), (1000.0, 610.0)])
        self.assertAlmostEqual(
            self.listed(straight, bent), 400.0 + 15.0 * math.sqrt(2.0), delta=0.5
        )

    def test_redundant_vertices_do_not_change_what_a_pair_is_credited(self) -> None:
        """Review 1, finding 3: the total is ground distance, whether a course has two points or forty."""
        shift = 8.9 / 111_319.49
        for points in (2, 40):
            short = W.Network(
                stretches=[
                    self.stretch("a-01", self.straight(53.4, 95.82, points)),
                    self.stretch("b-01", self.straight(53.4 + shift, 95.82, points)),
                ]
            )
            self.assertEqual(W.courses_built_twice(short), [], points)
        lengths = []
        for points in (2, 40):
            long = W.Network(
                stretches=[
                    self.stretch("a-01", self.straight(53.4, 400.0, points)),
                    self.stretch("b-01", self.straight(53.4 + shift, 400.0, points)),
                ]
            )
            [(_, _, length)] = W.courses_built_twice(long)
            lengths.append(length)
        self.assertAlmostEqual(lengths[0], lengths[1], delta=15.0)
        self.assertAlmostEqual(lengths[0], 400.0, delta=15.0)


class DrainedAreas(unittest.TestCase):
    """CK-355: the area a stretch drains is the ground that reaches it down the slopes and along the survey."""

    @staticmethod
    def sloped(
        width: int, height: int, height_at: Callable[[int, int], float], sea_from: int = 48
    ) -> tuple[Dyn, list[list[int]], list[list[float]]]:
        """A crop whose columns from `sea_from` are sea, its rows, and an elevation grid from `height_at(column, row)`."""
        crop = W.Crop((22436, 14979), width, height)
        rows = [
            [W.SEA if c >= sea_from else W.PASTURE for c in range(width)] for _ in range(height)
        ]
        return crop, rows, [[height_at(c, r) for c in range(width)] for r in range(height)]

    def drained(
        self,
        pieces: Sequence[Dyn],
        rivers: Sequence[Dyn],
        grid: tuple[Dyn, list[list[int]], list[list[float]]],
        corrections: Sequence[Dyn] = (),
    ) -> tuple[Dyn, Dyn, Dyn]:
        crop, rows, elevation = grid
        terrain = W.Terrain(crop, rows)
        graph = W.prepare_graph(pieces, terrain, corrections)
        network = W.build_network(
            pieces, rivers, terrain, W.Settings(simplify_m=0.0), corrections, graph=graph
        )
        return graph, network, W.drained_areas(graph, network, elevation, rows, crop)

    def test_a_river_in_flat_ground_with_its_grid_drainage_line_three_cells_off_has_the_land_of_both_banks(
        self,
    ) -> None:
        """The valley the elevation grid draws lies along row 13 as far as column 30 and the survey runs along row 10: the old reading looked
        a cell or two round the survey and missed it. Now the banks' water goes down the valley, meets the survey and is the river's: at its
        mouth the river has nearly all the land of the grid, and the ground adds up."""
        grid = self.sloped(
            64,
            24,
            lambda c, r: 0.5 * (62 - c) + 2.0 * abs(r - (13 if c < VALLEY_TURNS else 10)),
        )
        crop = grid[0]
        pieces = [segment("r", [(2, 10), (46, 10)], "Main")]
        _, _, drainage = self.drained(pieces, [river("main", "Main")], grid)
        total = sum(cell_km2(crop, r) * 48 for r in range(24))
        self.assertAlmostEqual(drainage.ground, total, places=6)
        self.assertAlmostEqual(
            drainage.collected + drainage.to_sea + drainage.off_edge, drainage.ground, places=6
        )
        self.assertGreater(drainage.areas["main-01"][1], 0.9 * total)

    def test_two_tributaries_meeting_give_the_stretch_below_the_sum_of_both(self) -> None:
        grid = self.sloped(64, 24, lambda c, r: 100.0 - c)
        _, _, drainage = self.drained(
            [MAIN_1, MAIN_2, TRIB], [river("main", "Main"), river("trib", "Trib")], grid
        )
        areas = drainage.areas
        self.assertAlmostEqual(
            areas["main-02"][0], areas["main-01"][1] + areas["trib-01"][1], places=9
        )
        self.assertGreater(areas["main-02"][1], areas["main-02"][0])

    def test_an_unlisted_tributary_brings_its_land_to_the_listed_river(self) -> None:
        grid = self.sloped(64, 24, lambda c, r: 100.0 - c)
        both = self.drained(
            [MAIN_1, MAIN_2, TRIB], [river("main", "Main"), river("trib", "Trib")], grid
        )[2]
        alone = self.drained([MAIN_1, MAIN_2, TRIB], [river("main", "Main")], grid)[2]
        # listed, the main river is cut where the tributary joins; unlisted, it is one stretch, and ends with the same ground
        self.assertAlmostEqual(alone.areas["main-01"][1], both.areas["main-02"][1], places=9)
        self.assertGreater(alone.areas["main-01"][1], both.areas["main-01"][1] + 1.0)

    def test_through_a_lough_the_river_below_has_the_ground_above_the_shores_and_the_lough(
        self,
    ) -> None:
        """A grid of 20 x 7 cells with sea from column 14, sloping east and strongly towards row 3: the ground of the 14 land columns drains
        into the river, lough cells included, except the six cells of the last column that touch the sea at once (they go straight into it)."""
        grid = self.sloped(20, 7, lambda c, r: 20.0 - 2 * c + 10 * abs(r - 3), sea_from=14)
        crop, rows, _ = grid
        rows[3][5] = rows[3][6] = W.LAKE
        pieces = [
            segment("a", [(0, 3), (4, 3)], "Main"),
            segment("b", [(4, 3), (7, 3)], None, continua="L", lake="IE_X_1"),
            segment("c", [(7, 3), (13, 3)], "Main"),
        ]
        _, network, drainage = self.drained(pieces, [river("main", "Main")], grid)
        expected = sum(cell_km2(crop, r) * 14 for r in range(7)) - sum(
            cell_km2(crop, r) for r in range(7) if r != LOUGH_ROW
        )
        self.assertIn("lough", {s.kind for s in network.stretches})
        below = network.stretches[-1]
        self.assertEqual(below.kind, "river")
        self.assertAlmostEqual(drainage.areas[below.id][1], expected, places=6)

    def test_a_cell_that_holds_two_lines_gives_its_area_to_the_higher_order_and_the_same_twice(
        self,
    ) -> None:
        """Two lines share the cell (4, 3): whichever has the higher stream order takes its area; a second run gives the same."""
        crop, rows, elevation = self.sloped(12, 7, lambda c, r: 20.0 - 2 * c, sea_from=10)
        cell = cell_km2(crop, 3)
        for orders in ((5, 6), (6, 5)):
            low = segment("low", [(0, 3), (9, 3)], "Low", order=orders[0])
            high = segment("high", [(4, 0), (4, 6)], "High", order=orders[1])
            graph = W.prepare_graph([low, high], W.Terrain(crop, rows))
            first = W._collect_into_lines(graph, elevation, rows, crop, W.Drainage())
            self.assertEqual(
                first, W._collect_into_lines(graph, elevation, rows, crop, W.Drainage())
            )
            winner = "low" if orders[0] > orders[1] else "high"
            loser = "high" if winner == "low" else "low"
            # the row 3 of the low line is cells 0 to 9 and the column of the high line holds (4, 3): the one with the higher order has it
            other = W._collect_into_lines(
                graph,
                elevation,
                rows,
                crop,
                W.Drainage(),
            )
            swapped = W.Graph(
                graph.distance,
                [
                    W.Edge(
                        W.Seg(
                            e.seg.code, e.seg.source, 6 if e.seg.code == loser else 5, e.seg.points
                        ),
                        e.river,
                        e.kind,
                        e.points,
                    )
                    for e in graph.edges
                ],
            )
            changed = W._collect_into_lines(swapped, elevation, rows, crop, W.Drainage())
            self.assertAlmostEqual(changed[loser] - other[loser], cell, places=9, msg=orders)
            self.assertAlmostEqual(other[winner] - changed[winner], cell, places=9, msg=orders)

    def test_a_parting_among_lines_in_no_stretch_goes_to_the_line_nearer_the_mouth(self) -> None:
        """Review 1: 100 km2 arrive at a node where two unwritten lines leave, each collecting 1 km2: the one nearer the mouth has 101."""
        node, near, far, up = centre(10, 10), centre(20, 10), centre(20, 14), centre(2, 10)
        edges = [
            W.Edge(W.Seg("up", "epa", 5, (up, node)), None, "river", [up, node]),
            W.Edge(W.Seg("near", "epa", 5, (node, near)), None, "river", [node, near]),
            W.Edge(W.Seg("far", "epa", 5, (node, far)), None, "river", [node, far]),
        ]
        graph = W.Graph({near: 1.0, far: 2.0}, edges)
        successors = W._successors(graph, W.Network())
        self.assertEqual(successors["up"], "near")
        for _ in range(2):
            lower, _ = W._along_the_survey(successors, {"up": 100.0, "near": 1.0, "far": 1.0})
            self.assertEqual((lower["near"], lower["far"]), (101.0, 1.0))

    def test_a_parting_where_the_written_river_goes_one_way_and_an_unlisted_line_the_other(
        self,
    ) -> None:
        """Review 2, through `build_waters`: 100 km2 are sent into M; M and Z are one written stretch, 1 km2 each; the unlisted A leaves
        between them and is nearer the mouth. The stretch has 100 at its first point and 102 at its last; A has only what its own cells
        collect; and the network is the accepted tool's (the stretch `main-01` of lines M and Z, ending at the sea)."""
        pieces = [
            segment("U", [(2, 10), (8, 10)], "Up", order=5),
            segment("M", [(8, 10), (14, 10)], "Main", order=5),
            segment("Z", [(14, 10), (30, 14), (50, 10)], "Main", order=5),
            segment("A", [(14, 10), (50, 11)], "Other", order=5),
        ]
        own = {"U": 100.0, "M": 1.0, "Z": 1.0, "A": 1.0}
        waters = W.parse_waters(
            '[[river]]\nid = "main"\nname = "Main"\ntier = 1\nsource = { epa_names = ["Main"] }\n'
        )
        grid = W.MapGrid(CROP, terrain_rows(), [[10.0] * 64 for _ in range(32)])
        with mock.patch.object(W.drainage, "_collect_into_lines", lambda *a: own):
            result = W.build_waters(waters, W.Surveys(rivers=pieces), grid)
        [stretch] = result.network.stretches
        self.assertEqual((stretch.id, stretch.ends), ("main-01", "sea"))
        self.assertEqual([e.seg.code for e in stretch.edges], ["M", "Z"])
        self.assertEqual(result.drainage.areas["main-01"], (100.0, 102.0))
        self.assertEqual(result.drainage.lines["A"], 1.0)
        self.assertEqual(
            signature(result.network), signature(build(pieces, [river("main", "Main")]))
        )

    def test_a_line_crossing_the_corner_of_a_cell_between_samples_collects_that_cell(self) -> None:
        """Review 1 of CK-355: the line passes through cell (3, 2) between two quarter-cell samples. The area at its mouth is the same with
        and without a vertex added in that crossing."""
        crop, rows, elevation = self.sloped(10, 7, lambda c, r: 20.0 - c, sea_from=7)
        grid = (crop, rows, elevation)
        corner = [at(2.10, 2.05), at(3.80, 3.75), at(9.50, 3.75)]
        halfway = ((corner[0][0] + corner[1][0]) / 2, (corner[0][1] + corner[1][1]) / 2)
        results = []
        for points in (corner, [corner[0], W.round_point(halfway), *corner[1:]]):
            piece = W.Seg("r", "epa", 5, tuple(points), "Main")
            _, _, drainage = self.drained([piece], [river("main", "Main")], grid)
            results.append(drainage.areas["main-01"][1])
        self.assertAlmostEqual(results[0], results[1], places=9)
        self.assertEqual(
            sorted(W.line_cell_indices(corner[:2], crop))[:2], [2 * 10 + 2, 2 * 10 + 3]
        )

    def test_ground_beyond_a_written_sea_end_is_not_the_lines(self) -> None:
        """Review 1 of CK-355: the builder cuts a line at its first open-sea vertex. A survey line that runs on beyond it drains exactly what
        one that ends there does at that stretch's mouth."""
        crop = W.Crop((22436, 14979), 15, 7)
        rows = [[W.SEA if c in SEA_COLUMNS else W.PASTURE for c in range(15)] for _ in range(7)]
        elevation = [[30.0 - c + 3 * abs(3 - r) for c in range(15)] for r in range(7)]
        grid = (crop, rows, elevation)
        long = W.Seg(
            "r", "epa", 5, (at(1.5, 3.5), at(6.5, 3.5), at(9.5, 3.5), at(13.5, 3.5)), "Main"
        )
        short = W.Seg("r", "epa", 5, (at(1.5, 3.5), at(6.5, 3.5)), "Main")
        areas = []
        for piece in (long, short):
            _, network, drainage = self.drained([piece], [river("main", "Main")], grid)
            self.assertEqual(network.stretches[0].ends, "sea")
            areas.append(drainage.areas["main-01"][1])
        self.assertAlmostEqual(areas[0], areas[1], places=9)

    def test_ground_that_leaves_the_crop_over_land_is_counted_apart(self) -> None:
        """A 5 x 5 grid with sea from column 4 and no line: the land that slopes to the edge leaves over it, the rest goes to the sea."""
        crop, rows, elevation = self.sloped(5, 5, lambda c, r: 20.0 - abs(2 - c), sea_from=4)
        drainage = W.drained_areas(W.Graph({}, []), W.Network(), elevation, rows, crop)
        self.assertAlmostEqual(drainage.ground, 4.506655122, places=6)
        self.assertAlmostEqual(drainage.to_sea, 1.126663780, places=6)
        self.assertAlmostEqual(drainage.off_edge, 3.379991341, places=6)
        self.assertEqual(drainage.collected, 0.0)

    def test_unwritten_lines_arriving_where_a_written_and_an_unwritten_line_leave_go_down_the_written_line(
        self,
    ) -> None:
        node, written, loose, up = centre(10, 10), centre(20, 10), centre(20, 14), centre(2, 10)
        edges = [
            W.Edge(W.Seg("up", "epa", 5, (up, node)), None, "river", [up, node]),
            W.Edge(W.Seg("w", "epa", 5, (node, written)), "main", "river", [node, written]),
            W.Edge(W.Seg("loose", "epa", 5, (node, loose)), None, "river", [node, loose]),
        ]
        graph = W.Graph(
            {written: 5.0, loose: 1.0}, edges
        )  # the unwritten line is nearer the mouth, and still not chosen
        stretch = W.Stretch(id="main-01", river="main", edges=[edges[1]], start=node)
        successors = W._successors(graph, W.Network(stretches=[stretch]))
        self.assertEqual(successors["up"], "w")

    def test_a_hand_drawn_course_collects_through_its_own_cells_and_everything_adds_up(
        self,
    ) -> None:
        grid = self.sloped(64, 24, lambda c, r: 100.0 - c)
        crop = grid[0]
        old = segment("old", [(2, 10), (46, 10)], "Main")
        course = W.Correction(
            "c", "x", "high", "main", course=(centre(2, 16), centre(46, 16)), replaces=("old",)
        )
        _, _, drainage = self.drained([old], [river("main", "Main")], grid, (course,))
        self.assertNotIn("old", drainage.lines)  # the line it stands in for collects nothing
        self.assertAlmostEqual(
            drainage.lines["course:c"], 45 * cell_km2(crop, 16), delta=2 * cell_km2(crop, 16)
        )
        self.assertAlmostEqual(
            drainage.collected + drainage.to_sea + drainage.off_edge, drainage.ground, places=6
        )

    def test_a_headwater_has_at_least_a_square_kilometre_and_at_most_its_own_area(self) -> None:
        grid = self.sloped(64, 24, lambda c, r: 100.0 - c)
        _, _, drainage = self.drained(
            [segment("r", [(2, 10), (46, 10)], "Main")], [river("main", "Main")], grid
        )
        first, last = drainage.areas["main-01"]
        self.assertEqual(first, min(last, 1.0))
        with mock.patch.object(W.drainage, "_collect_into_lines", lambda *a: {"r": 0.3}):
            _, _, small = self.drained(
                [segment("r", [(2, 10), (46, 10)], "Main")], [river("main", "Main")], grid
            )
        self.assertEqual(
            small.areas["main-01"], (0.3, 0.3)
        )  # a stretch of 0.3 km2 has 0.3 at both ends

    def test_a_run_through_sea_cells_collects_nothing(self) -> None:
        grid = self.sloped(64, 24, lambda c, r: 100.0 - c)
        _, network, drainage = self.drained(
            [segment("r", [(2, 10), (46, 10)], "Main")], [river("main", "Main")], grid
        )
        stretch = network.stretches[0]
        self.assertTrue(stretch.run)
        self.assertEqual(drainage.areas[stretch.id][1], drainage.lines["r"])

    def test_a_tier_the_list_gives_is_the_tier_built(self) -> None:
        waters = W.parse_waters(
            '[[river]]\nid = "main"\nname = "Main"\ntier = 3\nsource = { epa_names = ["Main"] }\n'
        )
        grid = W.MapGrid(CROP, terrain_rows(), [[10.0] * 64 for _ in range(32)])
        result = W.build_waters(
            waters,
            W.Surveys(rivers=[segment("r", [(2, 10), (46, 10)], "Main")]),
            grid,
            area_source=flat_areas(2000.0),
        )
        self.assertIn("tier = 3", result.rivers_toml)


if __name__ == "__main__":
    unittest.main()
