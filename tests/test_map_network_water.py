"""Contract tests for water layers, river graphs, landings, crossing ends and water storage."""

import tempfile
import tomllib
import unittest
from pathlib import Path
from typing import ClassVar
from unittest import mock

from map_network_fix import (
    BARGE as _BARGE,
)
from map_network_fix import (
    LAYER_LAND as _LAYER_LAND,
)
from map_network_fix import (
    ORIGIN as _ORIGIN,
)
from map_network_fix import (
    crossing_stretches,
    crossing_world,
    kinds_of,
    landings_at,
    network,
    spans,
    survey,
    water_context,
    water_graph,
    work_water,
)


class WaterLayerTests(unittest.TestCase):
    def test_distance_is_to_the_nearest_cell_that_is_not_sea_and_a_lake_counts_as_land(
        self,
    ) -> None:
        layer = network.sea_distance_layer(kinds_of("l~~~~~", "~~~~~."), _ORIGIN)
        one = (network.cell_side_um(0, _ORIGIN) + 500_000) // 1_000_000
        self.assertEqual((layer[0][0], layer[1][5]), (65_535, 65_535))
        self.assertEqual((layer[0][1], layer[1][4]), (one, one))
        # (2, 0) is two cells from the lake and three from the land; (3, 1) is two from the land.
        self.assertEqual(layer[0][2], network.sea_distance_layer(kinds_of("l~~"), _ORIGIN)[0][2])
        self.assertLess(layer[0][3], layer[0][2] * 2)

    def test_distance_is_straight_in_cells_so_a_diagonal_is_longer_than_a_side(self) -> None:
        layer = network.sea_distance_layer(kinds_of("~~~", "~~~", "~~."), _ORIGIN)
        side = network.cell_side_um(0, _ORIGIN)
        self.assertEqual(layer[1][2], (side + 500_000) // 1_000_000)
        self.assertGreater(layer[1][1], layer[1][2])

    def test_half_a_metre_goes_up_and_a_class_at_the_exact_distance_may_use_the_cell(self) -> None:
        side = network.cell_side_um(0, _ORIGIN)
        for cells in range(1, 6):
            layer = network.sea_distance_layer(kinds_of("." + "~" * cells), _ORIGIN)
            self.assertEqual(layer[0][cells], (cells * side + 500_000) // 1_000_000)
        # A half goes up: with a side of 474.5 m, two cells are 949 m exactly.
        self.assertEqual((2 * 474_500_000 + 500_000) // 1_000_000, 949)
        self.assertEqual((474_500_000 + 500_000) // 1_000_000, 475)
        distance = network.sea_distance_layer(kinds_of(".~~"), _ORIGIN)[0][2]
        for reach, usable in ((distance, True), (distance - 1, False)):
            context = water_context(
                [".~~"], classes=[{"id": "c", "reach_m": reach, "sea_going": True}]
            )
            _, plan = work_water(context)
            self.assertEqual((2, 0) in plan["usable"][0], usable, reach)

    def test_distance_is_cut_at_65534_and_land_is_65535(self) -> None:
        layer = network.sea_distance_layer(kinds_of("." + "~" * 300), _ORIGIN)[0]
        self.assertEqual(layer[0], 65_535)
        self.assertLess(layer[100], 65_534)
        self.assertEqual(layer[300], 65_534)
        self.assertEqual(max(v for v in layer if v != _LAYER_LAND), 65_534)

    def test_a_reach_beyond_65533_metres_is_refused(self) -> None:
        for reach in (65_534, -1):
            with self.assertRaisesRegex(ValueError, "reach_m"):
                network.validate_water(
                    {"water_class": [{"id": "x", "reach_m": reach, "sea_going": True}]}, {}
                )
        network.validate_water(
            {"water_class": [{"id": "x", "reach_m": 65_533, "sea_going": True}]}, {}
        )

    def test_the_layer_round_trips_as_one_channel_of_sixteen_bits(self) -> None:
        layer = [[0, 65_535, 1000], [65_534, 7, 8]]
        data = network.sea_distance_png(layer)
        self.assertEqual(network.read_sea_distance(data, 3, 2), layer)
        with self.assertRaisesRegex(ValueError, "size"):
            network.read_sea_distance(data, 2, 3)
        import io  # noqa: PLC0415  # Encode samples of the wrong format.

        from PIL import Image  # noqa: PLC0415  # Pillow is a tool dependency.

        stream = io.BytesIO()
        Image.new("L", (3, 2)).save(stream, format="PNG")
        with self.assertRaisesRegex(ValueError, "sample format"):
            network.read_sea_distance(stream.getvalue(), 3, 2)
        with self.assertRaisesRegex(ValueError, "malformed"):
            network.read_sea_distance(b"not a png", 3, 2)


class RiverGraphTests(unittest.TestCase):
    def test_a_river_narrowing_across_one_lake_cell_is_usable_to_half_way(self) -> None:
        context = water_context(
            ["....", ".l..", "...."],
            [survey("r-1", [(0, 1.5), (3, 1.5)], width=(21, 19))],
        )
        graph, plan = work_water(context)
        self.assertEqual(
            spans(graph, "r-1"),
            [(0, 333_333, True), (333_333, 500_000, True), (500_000, 1_000_000, False)],
        )
        self.assertEqual([j["cell"] for j in graph["joint"]], [[0, 1], [1, 1], [1, 1], [2, 1]])
        self.assertEqual(
            [(j["reach"], j["cell"], j["classes"]) for j in graph["water_join"]],
            [(1, [1, 1], ["barge", "currach"])],
        )
        self.assertEqual([c["bodies"] for c in graph["water_class"]], [1, 1])
        self.assertEqual(plan["bodies"][0]["sizes"], [[1, 3]])

    def test_a_river_widening_across_one_lake_cell_is_joined_at_half_way(self) -> None:
        context = water_context(
            ["....", ".l..", "...."],
            [survey("r-1", [(0, 1.5), (3, 1.5)], width=(19, 21))],
        )
        graph, _ = work_water(context)
        self.assertEqual(spans(graph, "r-1"), [(0, 500_000, False), (500_000, 1_000_000, True)])
        self.assertEqual([(j["reach"], j["cell"]) for j in graph["water_join"]], [(1, [1, 1])])

    def test_a_line_through_three_lake_cells_has_a_joint_and_a_join_for_each(self) -> None:
        context = water_context(
            ["......", ".lll..", "......"],
            [survey("r-1", [(0, 1.5), (6, 1.5)])],
        )
        graph, plan = work_water(context)
        self.assertEqual(
            spans(graph, "r-1"),
            [
                (0, 166_667, True),
                (166_667, 333_333, True),
                (333_333, 500_000, True),
                (500_000, 1_000_000, True),
            ],
        )
        self.assertEqual([j["cell"] for j in graph["water_join"]], [[1, 1], [2, 1], [3, 1]])
        self.assertTrue(all(r["length_mm"] > 0 for r in graph["reach"]))
        self.assertEqual([c["bodies"] for c in graph["water_class"]], [1, 1])
        self.assertEqual(plan["bodies"][0]["sizes"], [[3, 5]])

    def test_a_stretch_with_two_distant_points_is_in_every_cell_between(self) -> None:
        context = water_context(
            ["..........", "..l..l....", ".........."],
            [survey("r-1", [(0.5, 1.5), (9.5, 1.5)])],
        )
        graph, _ = work_water(context)
        self.assertEqual([j["cell"] for j in graph["water_join"]], [[2, 1], [5, 1]])
        self.assertEqual([c["bodies"] for c in graph["water_class"]], [1, 1])

    def test_open_cells_touching_only_at_a_corner_are_two_bodies(self) -> None:
        context = water_context(["l.", ".l"])
        graph, _ = work_water(context)
        self.assertEqual([c["bodies"] for c in graph["water_class"]], [2, 2])

    def test_two_lines_in_one_land_cell_are_two_bodies(self) -> None:
        context = water_context(
            ["...", "...", "..."],
            [survey("a-1", [(0.2, 1.3), (2.8, 1.3)]), survey("b-1", [(0.2, 1.7), (2.8, 1.7)])],
        )
        graph, _ = work_water(context)
        self.assertEqual([c["bodies"] for c in graph["water_class"]], [2, 2])

    def test_a_break_is_at_the_middle_of_the_first_run_and_splits_the_river(self) -> None:
        context = water_context(
            [".....", "..l..", "....."],
            [survey("r-1", [(0, 1.5), (5, 1.5)])],
            extra={"river_break": [{"stretch": "r-1", "cell": [2, 1], "name": "Falls"}]},
        )
        # The lake cell is the one the line is in: the break at its middle cuts the line there.
        graph, _ = work_water(context)
        item = graph["river_break"][0]
        above, below = graph["joint"][item["above"]], graph["joint"][item["below"]]
        self.assertEqual((above["stretch"], below["stretch"]), ("r-1", "r-1"))
        self.assertEqual((item["name"], item["cell"]), ("Falls", [2, 1]))
        # The lake cell holds the run from 0.4 to 0.6; its middle, 0.5, is the break. No reach spans it.
        self.assertEqual(
            spans(graph, "r-1"),
            [(0, 400_000, True), (400_000, 500_000, True), (500_000, 1_000_000, True)],
        )
        self.assertEqual(item["below"], item["above"] + 1)
        self.assertEqual(len(graph["joint"]), 5)
        # Each side of the break is joined to the lake cell, so that cell is the one way between them.
        self.assertEqual([j["cell"] for j in graph["water_join"]], [[2, 1], [2, 1]])
        self.assertEqual([c["bodies"] for c in graph["water_class"]], [1, 1])

    def test_a_break_beside_a_lake_cell_the_line_is_not_in_does_not_rejoin_the_river(self) -> None:
        context = water_context(
            ["..l..", ".....", "....."],
            [survey("r-1", [(0, 1.5), (5, 1.5)])],
            extra={"river_break": [{"stretch": "r-1", "cell": [2, 1], "name": "Falls"}]},
        )
        graph, _ = work_water(context)
        # The river's two parts and the lake cell above it: three bodies.
        self.assertEqual([c["bodies"] for c in graph["water_class"]], [3, 3])

    def test_a_break_in_a_cell_the_stretch_is_not_in_is_refused(self) -> None:
        context = water_context(
            ["....."],
            [survey("r-1", [(0, 0.5), (5, 0.5)])],
            extra={"river_break": [{"stretch": "r-1", "cell": [2, 3], "name": "Falls"}]},
        )
        with self.assertRaisesRegex(ValueError, "Falls.*not in cell"):
            work_water(context)

    def test_a_tributary_a_lough_and_its_outlet_are_one_body(self) -> None:
        context = water_context(
            ["........", "..lll...", "........"],
            [
                survey("main-1", [(4, 1.5), (8, 1.5)]),
                survey("lough-1", [(1.5, 1.5), (4, 1.5)], kind="lough", ends="main-1"),
                survey("trib-1", [(5, 0.2), (5, 1.5)], ends="main-1"),
            ],
        )
        graph, _ = work_water(context)
        self.assertEqual([c["bodies"] for c in graph["water_class"]], [1, 1])

    def test_a_fork_round_an_island_with_a_break_on_one_arm_is_one_body(self) -> None:
        rows = [".........." for _ in range(4)]
        rows[1] = ".l......l."
        arms = [
            survey("north-1", [(1.5, 1.5), (3, 0.5), (7, 0.5), (8.5, 1.5)]),
            survey("south-1", [(1.5, 1.5), (3, 2.5), (7, 2.5), (8.5, 1.5)]),
        ]
        breaks = [{"stretch": "north-1", "cell": [5, 0], "name": "North falls"}]
        graph, _ = work_water(water_context(rows, arms, extra={"river_break": breaks}))
        # The north arm is cut in two, and the south arm is the only way between its parts.
        self.assertEqual([c["bodies"] for c in graph["water_class"]], [1, 1])
        both = [*breaks, {"stretch": "south-1", "cell": [5, 2], "name": "South falls"}]
        graph, _ = work_water(water_context(rows, arms, extra={"river_break": both}))
        self.assertEqual([c["bodies"] for c in graph["water_class"]], [2, 2])

    def test_a_reach_between_a_crossing_and_a_break_0_4_metres_apart_is_400_mm(self) -> None:
        context = water_context(["..."], [survey("r-1", [(0, 0.5), (3, 0.5)])])
        line = network.WaterLine(
            network.RiverLine(context["rivers"][0], _ORIGIN), network.Fraction(20), []
        )
        # 0.4 m along the line, at this latitude, as a position in the tool's own units.
        side = network.cell_side_um(0, _ORIGIN) / 1e6
        start = network.Fraction(1_000_000)
        end = start + network.Fraction(0.4 / side * 1_000_000)
        self.assertEqual(network.reach_length_mm(line, start, end, _ORIGIN), 400)
        self.assertEqual(network.reach_length_mm(line, start, start + 1, _ORIGIN), 1)


class LandingTests(unittest.TestCase):
    def test_a_place_takes_the_nearest_shore_and_each_class_its_body(self) -> None:
        rows = ["~~~~~", "~...~", "~...~", "~~~~~"]
        graph, _ = work_water(water_context(rows), water_graph([(1, "place", (2, 1), "p")]))
        [landing] = landings_at(graph, 1)
        self.assertEqual(
            (landing["cell"], landing["shore"], landing["approach_m"], landing["bodies"]),
            ([2, 0], [2, 1], 0, [0, 0]),
        )
        self.assertNotIn("bank", landing)

    def test_an_approach_is_a_path_over_land_so_it_bends_round_a_lake_cell(self) -> None:
        rows = ["...~", ".l.~"]
        graph = water_graph(
            [(1, "place", (0, 1), "p"), (2, "landing", (0, 0), "p")],
            access=[("p", "offshore", 2)],
        )
        graph, _ = work_water(water_context(rows), graph)
        by_cell = {tuple(x["cell"]): x for x in landings_at(graph, 1)}
        side = network.cell_side_um(1, _ORIGIN)
        # The lake beside the place is a landing of its own; the sea is three steps away over land.
        self.assertEqual(by_cell[1, 1]["approach_m"], 0)
        self.assertEqual(by_cell[3, 0]["shore"], [2, 0])
        self.assertEqual(by_cell[3, 0]["approach_m"], (3 * side + 500_000) // 1_000_000)

    def test_a_place_that_reaches_two_barge_bodies_gets_a_landing_in_each(self) -> None:
        rows = ["...~", ".l.~"]
        graph = water_graph(
            [(1, "place", (0, 1), "p"), (2, "landing", (0, 0), "p")], [("p", "offshore", 2)]
        )
        graph, plan = work_water(water_context(rows), graph)
        barge = {x["bodies"][0] for x in landings_at(graph, 1)}
        self.assertEqual(len(barge), 2)
        self.assertEqual(plan["bodies"][0]["count"], 2)

    def test_a_junction_on_marsh_or_high_ground_has_no_landing_and_is_reported(self) -> None:
        rows = ["~m~", "~.~", "~h~", "~~~"]
        nodes = [
            (1, "junction", (1, 0), None),
            (2, "junction", (1, 2), None),
            (3, "junction", (1, 1), None),
        ]
        graph, plan = work_water(water_context(rows), water_graph(nodes))
        self.assertEqual(landings_at(graph, 1), [])
        self.assertEqual(landings_at(graph, 2), [])
        self.assertTrue(landings_at(graph, 3))
        self.assertEqual(
            sorted((r["node"], r["reason"]) for r in plan["refused"]),
            [(1, "marsh"), (2, "50 m above the water")],
        )

    def test_a_place_in_marsh_and_a_mainland_landing_node_on_marsh_each_get_one(self) -> None:
        rows = ["~m~m~"]
        nodes = [(1, "place", (1, 0), "p"), (2, "landing", (3, 0), "q"), (3, "place", (3, 0), "q")]
        graph, _ = work_water(water_context(rows), water_graph(nodes, [("q", "offshore", 2)]))
        self.assertTrue(landings_at(graph, 1))
        self.assertTrue(landings_at(graph, 2))

    def test_a_lake_shore_is_judged_by_its_height_above_the_lake_and_the_sea_by_its_height_above_zero(
        self,
    ) -> None:
        rows = ["l.~"]
        context = water_context(rows, heights={(0, 0): 100, (1, 0): 105})
        graph, plan = work_water(context, water_graph([(1, "junction", (1, 0), None)]))
        # 5 m above the lake is fine; 105 m above the sea at the other side is not.
        self.assertEqual([x["cell"] for x in landings_at(graph, 1)], [[0, 0]])
        self.assertEqual([r["reason"] for r in plan["refused"]], ["105 m above the water"])

    def test_a_river_in_the_nodes_own_cell_is_never_too_high(self) -> None:
        rows = ["...", ".h.", "..."]
        context = water_context(rows, [survey("r-1", [(0, 1.5), (3, 1.5)])])
        graph, plan = work_water(context, water_graph([(1, "junction", (1, 1), None)]))
        self.assertEqual(len(landings_at(graph, 1)), 1)
        self.assertEqual(plan["refused"], [])

    def test_a_junction_where_a_river_widens_past_20_m_gets_a_landing_half_way(self) -> None:
        rows = ["...", "...", "..."]
        context = water_context(rows, [survey("r-1", [(0, 1.5), (3, 1.5)], width=(19, 21))])
        graph, _ = work_water(context, water_graph([(1, "junction", (1, 1), None)]))
        [landing] = landings_at(graph, 1)
        reach = graph["reach"][
            next(i for i, r in enumerate(graph["reach"]) if r["from"] == landing["joint"])
        ]
        self.assertEqual((reach["begin"], reach["usable"]), (500_000, True))
        self.assertEqual((landing["bank"], landing["bodies"]), ("left", [0, 0]))

    def test_a_node_with_a_break_in_its_cell_gets_a_landing_on_each_side_on_one_bank(self) -> None:
        rows = ["...", "...", "..."]
        breaks = [{"stretch": "r-1", "cell": [1, 1], "name": "Falls"}]
        context = water_context(
            rows, [survey("r-1", [(0, 1.5), (3, 1.5)])], extra={"river_break": breaks}
        )
        graph, _ = work_water(context, water_graph([(1, "junction", (1, 1), None)]))
        landings = landings_at(graph, 1)
        self.assertEqual(len(landings), 2)
        self.assertEqual({x["bank"] for x in landings}, {"left"})
        self.assertEqual(sorted(x["run"] for x in landings), [0, 1])
        self.assertEqual(len({x["bodies"][0] for x in landings}), 2)

    def test_a_landing_keeps_its_id_when_a_joint_is_added_upstream(self) -> None:
        river = survey("r-1", [(0, 1.5), (6, 1.5)])
        nodes = [(1, "junction", (4, 1), None)]
        rows = ["......", "......", "......"]
        graph, _ = work_water(water_context(rows, [river]), water_graph(nodes))
        before = landings_at(graph, 1)[0]
        previous = {"landing": graph["landing"], "next_landing_id": graph["next_landing_id"]}
        again, _ = work_water(
            water_context(
                [".l....", ".l....", "......"][:0]
                or ["..l...", "......", "......"][:0]
                or ["......", ".l....", "......"],
                [river],
            ),
            water_graph(nodes),
            previous=previous,
        )
        after = landings_at(again, 1)[0]
        self.assertEqual(after["id"], before["id"])
        self.assertNotEqual(after["joint"], before["joint"])

    def test_the_two_places_held_as_shore_each_get_a_strait_with_the_classes_the_mark_allows(
        self,
    ) -> None:
        rows = ["~~~~~", "~...~", "~~~~~"]
        nodes = [(1, "place", (1, 1), "p"), (2, "landing", (2, 1), "p")]
        for marks, classes in (([], ["barge", "currach"]), ([{"place": "p"}], ["currach"])):
            context = water_context(rows, extra={"mark": marks})
            graph, _ = work_water(context, water_graph(nodes, [("p", "offshore", 2)]))
            self.assertEqual(
                [
                    (s["place"], s["from"], s["to"], s["length_m"], s["classes"])
                    for s in graph["strait"]
                ],
                [("p", 1, 2, 500, classes)],
            )
            # A marked place's landings have a body for the currach and none for the barge.
            bodies = [x["bodies"] for x in graph["landing"] if x["node"] in {1, 2}]
            self.assertTrue(all((b[0] < 0) == bool(marks) and b[1] >= 0 for b in bodies), bodies)

    def test_an_island_place_across_water_from_its_landing_has_no_strait(self) -> None:
        rows = ["~~~~~~~", "~.~~~.~", "~~~~~~~"]
        nodes = [(1, "place", (1, 1), "p"), (2, "landing", (5, 1), "p")]
        graph, _ = work_water(water_context(rows), water_graph(nodes, [("p", "offshore", 2)]))
        self.assertEqual(graph["strait"], [])

    def test_a_place_with_no_water_on_its_land_has_no_landing(self) -> None:
        graph, _ = work_water(water_context(["....."]), water_graph([(1, "place", (2, 0), "p")]))
        self.assertEqual(graph["landing"], [])


class CrossingEndTests(unittest.TestCase):
    ROWS: ClassVar[list[str]] = ["......", "......", "......"]
    ROAD: ClassVar[list[tuple[int, int]]] = [(0, 1), (1, 1), (2, 1), (3, 1)]

    def test_a_none_crossing_with_both_banks_allowed_has_both_ends_in_one_body(self) -> None:
        river = survey("r-1", [(2.2, 0), (2.2, 3)])
        _, graph, _ = crossing_world(self.ROWS, [river], self.ROAD, [("r", (2, 1), "none")])
        [stretch] = crossing_stretches(graph)
        ends = {x["end"]: x for x in graph["landing"] if x.get("crossing") == stretch["id"]}
        self.assertEqual(sorted(ends), ["from", "to"])
        self.assertEqual(stretch["landing_from"], ends["from"]["id"])
        self.assertEqual(stretch["landing_to"], ends["to"]["id"])
        self.assertEqual(ends["from"]["bodies"], ends["to"]["bodies"])
        self.assertEqual(ends["from"]["joint"], ends["to"]["joint"])
        # The river runs south: the road's west is its right bank, and the east its left.
        self.assertEqual((ends["from"]["bank"], ends["to"]["bank"]), ("right", "left"))
        self.assertEqual(
            (ends["from"]["node"], ends["to"]["node"]), (stretch["from"], stretch["to"])
        )

    def test_a_crossing_end_on_marsh_has_a_landing(self) -> None:
        river = survey("r-1", [(2.2, 0), (2.2, 3)])
        rows = ["......", "..m...", "......"]
        _, graph, plan = crossing_world(rows, [river], self.ROAD, [("r", (2, 1), "none")])
        [stretch] = crossing_stretches(graph)
        self.assertIn("landing_from", stretch)
        self.assertIn("landing_to", stretch)
        ends = {x["end"]: x for x in graph["landing"] if x.get("crossing") == stretch["id"]}
        self.assertEqual(ends["from"]["joint"], ends["to"]["joint"])
        self.assertEqual((ends["from"]["bank"], ends["to"]["bank"]), ("right", "left"))
        self.assertEqual(
            [(r["node"], r["reason"]) for r in plan["refused"]], [(stretch["to"], "marsh")]
        )
        report = network.water_report(graph, plan)
        self.assertIn(
            f"stretch {stretch['id']}: landings {stretch['landing_from']}, {stretch['landing_to']}; barge crosses; currach crosses",
            "\n".join(report),
        )

    def test_a_crossing_whose_nearest_point_is_a_break_has_no_landing_at_either_end(self) -> None:
        river = survey("r-1", [(2.2, 0), (2.2, 3)])
        breaks = [{"stretch": "r-1", "cell": [2, 1], "name": "Falls"}]
        _, graph, plan = crossing_world(
            self.ROWS, [river], self.ROAD, [("r", (2, 1), "none")], extra={"river_break": breaks}
        )
        [stretch] = crossing_stretches(graph)
        self.assertNotIn("landing_from", stretch)
        self.assertNotIn("landing_to", stretch)
        self.assertEqual(
            sorted(r["reason"] for r in plan["refused"] if "crossing" in r),
            ["the point is a break", "the point is a break"],
        )
        self.assertIn(
            f"stretch {stretch['id']}: landings none, none; barge cannot cross; currach cannot cross",
            "\n".join(network.water_report(graph, plan)),
        )

    def test_a_stretch_over_two_rivers_that_do_not_meet_has_landings_and_no_boat_crosses(
        self,
    ) -> None:
        rivers = [
            survey("a-1", [(1.6, 0), (1.6, 3)]),
            survey("b-1", [(2.3, 0), (2.3, 3)], ends="sea"),
        ]
        _, graph, plan = crossing_world(
            self.ROWS, rivers, self.ROAD, [("a", (1, 1), "none"), ("b", (2, 1), "none")]
        )
        [stretch] = crossing_stretches(graph)
        self.assertEqual(len(stretch["crossings"]), 2)
        landings = {x["end"]: x for x in graph["landing"] if x.get("crossing") == stretch["id"]}
        self.assertEqual(sorted(landings), ["from", "to"])
        self.assertNotEqual(landings["from"]["bodies"], landings["to"]["bodies"])
        self.assertIsNotNone(plan)

    def test_marsh_end_adds_a_joint_without_joining_two_rivers(self) -> None:
        rivers = [
            survey("a-1", [(1.6, 0), (1.6, 3)]),
            survey("b-1", [(2.3, 0), (2.3, 3)], ends="sea"),
        ]
        _, graph, plan = crossing_world(
            ["......", "..m...", "......"],
            rivers,
            self.ROAD,
            [("a", (1, 1), "none"), ("b", (2, 1), "none")],
        )
        # The accepted tool's graph for this same fixture had seven joints, five reaches,
        # and these six landing keys and ids; the marsh crossing end had no landing.
        old = {
            (1, "right", "river", "a-1", (1, 1), 0): 1,
            (1, "left", "river", "b-1", (2, 1), 0): 2,
            (2, "left", "river", "b-1", (2, 1), 0): 3,
            (2, "right", "river", "a-1", (1, 1), 0): 4,
            (100, "right", "river", "a-1", (1, 1), 0): 5,
            ("crossing", 100, "from"): 6,
        }
        self.assertEqual((len(graph["joint"]), len(graph["reach"])), (8, 6))
        self.assertTrue(
            old.items() <= {network.landing_key(x): x["id"] for x in graph["landing"]}.items()
        )
        [stretch] = crossing_stretches(graph)
        ends = {x["end"]: x for x in graph["landing"] if x.get("crossing") == stretch["id"]}
        self.assertEqual(
            (ends["from"]["id"], ends["from"]["joint"], ends["from"]["bodies"]), (6, 2, [0, 0])
        )
        self.assertEqual(
            (ends["to"]["id"], ends["to"]["joint"], ends["to"]["bodies"]), (7, 6, [1, 1])
        )
        report = "\n".join(network.water_report(graph, plan))
        self.assertIn("barge cannot cross; currach cannot cross", report)

    def test_two_crossing_stretches_meeting_at_a_node_have_a_landing_for_each_end(self) -> None:
        rivers = [
            survey("a-1", [(2.5, 0), (2.5, 3)]),
            survey("b-1", [(3.1, 0), (3.1, 3)]),
        ]
        road = [(0, 1), (1, 1), (2, 1), (3, 1), (4, 1)]
        rows = ["......", "......", "......"]
        _, graph, _ = crossing_world(
            rows, rivers, road, [("a", (2, 1), "none"), ("b", (3, 1), "none")]
        )
        first, second = sorted(crossing_stretches(graph), key=lambda s: s["cells"][0])
        self.assertEqual(first["to"], second["from"])
        by_id = {x["id"]: x for x in graph["landing"]}
        arriving, leaving = by_id[first["landing_to"]], by_id[second["landing_from"]]
        # The first river is met at the centre of the shared node's cell: it belongs to the stretch
        # arriving there, on the bank opposite the side the road comes from.
        self.assertEqual(arriving["bank"], "left")
        # The second river is met half way on, and the road lies on its west bank before it.
        self.assertEqual(leaving["bank"], "right")
        self.assertNotEqual(arriving["joint"], leaving["joint"])
        # The node also has landings of its own in each river it holds, apart from the crossing ends'.
        own = [x for x in landings_at(graph, first["to"]) if "crossing" not in x]
        self.assertEqual(len(own), 1)
        self.assertEqual(own[0]["survey"], "a-1")
        self.assertNotEqual(own[0]["id"], arriving["id"])

    def test_a_crossing_ends_landing_is_known_by_its_stretch_and_end_alone(self) -> None:
        for bank in ("left", "right"):
            for node in (1, 2, 17):
                key = network.landing_key(
                    {"node": node, "bank": bank, "crossing": 52, "end": "from"}
                )
                self.assertEqual(key, ("crossing", 52, "from"))
        self.assertNotEqual(
            network.landing_key({"node": 1, "crossing": 52, "end": "from"}),
            network.landing_key({"node": 1, "crossing": 52, "end": "to"}),
        )

    def test_a_crossing_end_keeps_its_id_when_its_bank_or_node_changes_on_a_rebuild(self) -> None:
        river = survey("r-1", [(2.2, 0), (2.2, 3)])
        _, graph, _ = crossing_world(self.ROWS, [river], self.ROAD, [("r", (2, 1), "none")])
        ends = {x["end"]: x for x in graph["landing"] if x.get("crossing") is not None}
        self.assertEqual(sorted(ends), ["from", "to"])
        flipped = {"left": "right", "right": "left"}
        # The survey or the approach now puts each end on the other bank and at another node, the crossing and its end the same.
        previous = {
            "landing": [
                {**x, "bank": flipped[x["bank"]], "node": x["node"] + 50} if "crossing" in x else x
                for x in graph["landing"]
            ],
            "next_landing_id": graph["next_landing_id"],
        }
        _, again, _ = crossing_world(
            self.ROWS, [river], self.ROAD, [("r", (2, 1), "none")], previous=previous
        )
        after = {x["end"]: x for x in again["landing"] if x.get("crossing") is not None}
        for end in ("from", "to"):
            self.assertEqual(after[end]["id"], ends[end]["id"], end)
            self.assertEqual(after[end]["bank"], ends[end]["bank"])
        self.assertEqual(again["next_landing_id"], graph["next_landing_id"])

    def test_in_a_group_whose_first_point_is_not_its_widest_the_end_is_at_the_nearest_point(
        self,
    ) -> None:
        # One river crossed three times within 500 m is one crossing; it widens as it goes, so the
        # first point is the narrowest and the group is wide at its last.
        river = survey(
            "r-1",
            [(1.6, 0), (1.6, 2), (2.0, 2), (2.0, 1), (2.4, 1), (2.4, 3)],
            width=(5, 40),
        )
        _, graph, _ = crossing_world(self.ROWS, [river], self.ROAD, [("r", (2, 1), "none")])
        [stretch] = crossing_stretches(graph)
        self.assertEqual(len(stretch["crossings"]), 1)
        self.assertNotIn("landing_from", stretch)
        self.assertIn("landing_to", stretch)


class WaterFormatTests(unittest.TestCase):
    """The stored format 3, built from the shared fixture with a river added beside its roads."""

    FIXTURE: ClassVar[Path] = Path(__file__).resolve().parents[1] / "crates/map/tests/network"

    def make(self, directory: str) -> tuple[Path, Path]:
        import shutil  # noqa: PLC0415  # Work on a copy of the shared fixture.

        copy = Path(directory) / "fixture"
        shutil.copytree(self.FIXTURE / "map", copy / "map")
        shutil.copytree(self.FIXTURE / "scenarios", copy / "scenarios")
        map_dir, scenario = copy / "map/fixture", copy / "scenarios/fixture"
        river = survey("sea-1", [(1, 8.5), (12, 8.5)], width=(30, 30))
        stretch = {**river, "points": [list(p) for p in river["points"]]}
        text = (
            "format = 2\n\n[tiers]\nshow_from_step = [0, 14, 24]\n\n"
            '[[river]]\nid = "sea"\nname = "Sea"\ntier = 3\n\n[[stretch]]\n'
            'id = "sea-1"\nriver = "sea"\nkind = "river"\nwidth_m = [30.0, 30.0]\nends = "sea"\n'
            f"points = {stretch['points']}\n"
        )
        (map_dir / "rivers.toml").write_text(text)
        network.build_network(map_dir, scenario)
        return map_dir, scenario

    def test_two_builds_give_the_same_bytes_and_ids(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make(directory)
            first = {n: (scenario / n).read_bytes() for n in ("roads.toml", "sea_distance.png")}
            network.build_network(map_dir, scenario)
            self.assertEqual({n: (scenario / n).read_bytes() for n in first}, first)
            network.check_network(map_dir, scenario)
            stored = tomllib.loads(first["roads.toml"].decode())
            self.assertEqual(stored["format"], 4)
            self.assertEqual(
                [(c["id"], c["bodies"]) for c in stored["water_class"]],
                [("barge", 3), ("currach", 3)],
            )
            self.assertEqual(stored["sea_distance"], "sea_distance.png")

    def test_a_build_that_fails_leaves_the_stored_network_the_layer_and_the_report(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make(directory)
            names = ("roads.toml", "sea_distance.png", "network-report.md")
            before = {n: (scenario / n).read_bytes() for n in names}
            hand = scenario / "network.toml"
            hand.write_text(hand.read_text().replace("reach_m = 1000", "reach_m = 900"))
            with (
                mock.patch.object(
                    network.commands, "network_report", side_effect=RuntimeError("fails")
                ),
                self.assertRaisesRegex(RuntimeError, "fails"),
            ):
                network.build_network(map_dir, scenario)
            self.assertEqual({n: (scenario / n).read_bytes() for n in names}, before)
            original = Path.replace
            count = 0

            def interrupted(path: Path, target: Path) -> Path:
                nonlocal count
                count += 1
                if count == _WRITES_BEFORE_FAILURE:
                    raise OSError("injected write failure")
                return original(path, target)

            with (
                mock.patch.object(Path, "replace", interrupted),
                self.assertRaisesRegex(OSError, "injected"),
            ):
                network.build_network(map_dir, scenario)
            self.assertEqual({n: (scenario / n).read_bytes() for n in names}, before)

    def test_check_refuses_a_layer_that_is_missing_stale_malformed_or_changed(self) -> None:
        import io  # noqa: PLC0415  # Encode layers of other shapes.

        from PIL import Image  # noqa: PLC0415  # Pillow is a tool dependency.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make(directory)
            layer = scenario / "sea_distance.png"
            good = layer.read_bytes()
            values = network.read_sea_distance(good, 14, 10)

            def refuses(data: bytes | None, pattern: str) -> None:
                if data is None:
                    layer.unlink()
                else:
                    layer.write_bytes(data)
                with self.assertRaisesRegex(ValueError, pattern):
                    network.check_network(map_dir, scenario)
                layer.write_bytes(good)

            refuses(None, "missing")
            refuses(b"not a png", "malformed")
            eight = io.BytesIO()
            Image.new("L", (14, 10)).save(eight, format="PNG")
            refuses(eight.getvalue(), "sample format")
            other = io.BytesIO()
            Image.new("I;16", (13, 10)).save(other, format="PNG")
            refuses(other.getvalue(), "size")
            changed = [row[:] for row in values]
            changed[0][0] = 7
            refuses(network.sea_distance_png(changed), r"cell \(0, 0\) is 7")
            network.check_network(map_dir, scenario)

    def test_check_refuses_each_recorded_hash_when_its_file_changes(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make(directory)
            rivers = map_dir / "rivers.toml"
            original = rivers.read_text()
            rivers.write_text(
                original + "# a comment changes the bytes and nothing else\n".replace("\\\n", "\n")
            )
            with self.assertRaisesRegex(ValueError, "rivers_sha256"):
                network.check_network(map_dir, scenario)
            rivers.write_text(original)
            from PIL import Image  # noqa: PLC0415  # Same pixels, other bytes.

            with Image.open(map_dir / "terrain.png") as image:
                image.convert("RGB").save(map_dir / "terrain.png", compress_level=1, optimize=False)
            with self.assertRaisesRegex(ValueError, "terrain_sha256"):
                network.check_network(map_dir, scenario)

    def test_check_refuses_a_river_graph_with_one_reach_changed(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make(directory)
            roads = scenario / "roads.toml"
            text = roads.read_text()
            self.assertIn("length_mm = ", text)
            mark = text.index("[[reach]]")
            line = text.index("length_mm = ", mark)
            end = text.index("\n".replace("\\\n", "\n"), line)
            roads.write_text(text[:line] + "length_mm = 1" + text[end:])
            with self.assertRaisesRegex(ValueError, "reach 0 differs"):
                network.check_network(map_dir, scenario)

    def test_the_report_gains_each_water_section_and_the_road_beside_water_with_no_node(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as directory:
            _, scenario = self.make(directory)
            report = (scenario / "network-report.md").read_text()
            for heading in (
                "## Water classes",
                "## Bodies of water",
                "## Landings",
                "## Places without a landing",
                "## Shores refused",
                "## Crossing stretches by boat",
                "## Straits",
                "## Sea-going marks",
                "## Roads beside usable water with no node",
                "## Places joined by land and water",
            ):
                self.assertIn(heading, report)
            self.assertIn("- stretch 6: cell (3, 4)", report)

    def test_a_hand_list_with_a_river_width_for_a_class_is_refused(self) -> None:
        bad = {"water_class": [{**_BARGE, "river_width_m": 20}]}
        with self.assertRaisesRegex(ValueError, "water_class: unknown key river_width_m"):
            network.validate_water(bad, {})
        with self.assertRaisesRegex(ValueError, "water river_width_m"):
            network.validate_water({"water": {"river_width_m": -1}}, {})
        with self.assertRaisesRegex(ValueError, "mark q: repeated or unknown place"):
            network.validate_water({"mark": [{"place": "q"}]}, {"p": (0, 0)})
        with self.assertRaisesRegex(ValueError, "already in that cell"):
            network.validate_water(
                {
                    "river_break": [
                        {"stretch": "s", "cell": [1, 1], "name": "A"},
                        {"stretch": "s", "cell": [1, 1], "name": "B"},
                    ]
                },
                {},
            )


_WRITES_BEFORE_FAILURE = 3
