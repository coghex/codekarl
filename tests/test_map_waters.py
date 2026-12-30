"""CK-348: Ireland water import tooling tests for waters.toml, proposals, network assembly, and widths."""

import sys
import tomllib
import unittest
from collections.abc import Sequence
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
from map_waters_fix import (
    CROP,
    MAIN,
    MAIN_1,
    MAIN_2,
    TERRAIN,
    TIDAL,
    TRIB,
    Dyn,
    W,
    build,
    centre,
    check_network,
    flat_areas,
    river,
    segment,
    signature,
    terrain_rows,
)


class WatersList(unittest.TestCase):
    GOOD = """
[settings]
a = 2.3

[[river]]
id = "suir"
name = "Suir"
tier = 1
source = { epa_names = ["Suir"] }

[[lough]]
name = "Neagh"
source = "UKNI1"
mode = "redrawn"
keep_existing = true
reason = "the owner's edit lough-neagh-higher"

[[keep]]
id = "island"
reason = "the owner's island edit"
point = [52.9, -8.4]

[[reservoir]]
name = "Poulaphouca"
source = "IE_EA_09_1"
reason = "modern"

[[correction]]
id = "shannon-bed"
reason = "wider than its area suggests"
confidence = "medium"
river = "suir"
width_factor = 2.2
"""

    def test_a_good_file_parses(self) -> None:
        waters = W.parse_waters(self.GOOD)
        self.assertEqual([r.id for r in waters.rivers], ["suir"])
        self.assertTrue(waters.loughs[0].keep_existing)
        self.assertEqual(waters.settings.tier_steps, (0, 14, 24))
        self.assertEqual(waters.corrections[0].width_factor, 2.2)

    def refused(self, text: str, *words: str) -> None:
        with self.assertRaises(W.WatersError) as raised:
            W.parse_waters(text)
        for word in words:
            self.assertIn(word, str(raised.exception))

    def test_an_unknown_key_is_refused_naming_the_entry(self) -> None:
        self.refused(
            self.GOOD.replace("tier = 1\n", 'tier = 1\ncolour = "blue"\n'),
            "[[river]] #1 (suir)",
            "colour",
        )
        self.refused(
            self.GOOD + '\n[[lough]]\nname = "Ree"\nsource = "x"\nmode = "added"\ndepth = 3\n',
            "[[lough]] #2 (Ree)",
            "depth",
        )
        self.refused("[settings]\nwidth = 3\n", "[settings]", "width")

    def test_an_empty_name_is_refused_naming_the_river(self) -> None:
        self.refused(
            self.GOOD.replace('name = "Suir"', 'name = ""'), "[[river]] #1 (suir)", "name is empty"
        )

    def test_a_correction_and_a_lough_are_checked(self) -> None:
        self.refused(
            self.GOOD.replace('river = "suir"\nwidth_factor', 'river = "nobody"\nwidth_factor'),
            "nobody",
            "not in the list",
        )
        self.refused(
            self.GOOD.replace('mode = "redrawn"', 'mode = "added"'), "keep_existing", "redrawn"
        )
        self.refused(
            self.GOOD.replace("width_factor = 2.2", 'width_factor = 2.2\nomit = ["a"]'),
            "exactly one",
        )
        self.refused(self.GOOD.replace('mode = "redrawn"', 'mode = "drained"'), "mode")

    def test_a_malformed_source_list_is_refused_naming_the_river_and_the_key(self) -> None:
        """Review 1, finding 4: a string, a table or a number is not a list of codes."""
        for key, value in (
            ("segments", '"AB"'),
            ("segments", "{ EPA = true }"),
            ("segments", "5"),
            ("epa_names", '"Suir"'),
        ):
            self.refused(
                self.GOOD.replace(
                    'source = { epa_names = ["Suir"] }', f"source = {{ {key} = {value} }}"
                ),
                "[[river]] #1 (suir)",
                key,
                "list of non-empty strings",
            )
        self.refused(
            self.GOOD.replace(
                'source = { epa_names = ["Suir"] }', 'source = { segments = ["A", ""] }'
            ),
            "segments",
        )
        mixed = W.parse_waters(
            self.GOOD.replace(
                'source = { epa_names = ["Suir"] }',
                'source = { epa_names = ["Suir"], rwb_codes = ["UKNI-B1"], segments = [".12204", "36_GBNI1"] }',
            )
        )
        river_def = mixed.rivers[0]
        self.assertEqual(
            (river_def.epa_names, river_def.rwb_codes, river_def.segments),
            (("Suir",), ("UKNI-B1",), (".12204", "36_GBNI1")),
        )

    def test_a_source_matching_no_segment_is_refused_naming_the_river(self) -> None:
        with self.assertRaises(W.WatersError) as raised:
            build([MAIN_1, MAIN_2, TIDAL], [river("ghost", "Nowhere")])
        self.assertIn("river ghost", str(raised.exception))
        self.assertIn("matches no segment", str(raised.exception))

    def test_a_river_ending_at_a_river_not_in_the_list_is_refused(self) -> None:
        with self.assertRaises(W.WatersError) as raised:
            build([*MAIN, TRIB], [river("trib", "Trib")])
        self.assertIn("river trib", str(raised.exception))
        self.assertIn("Main", str(raised.exception))
        self.assertIn("not in the list", str(raised.exception))

    def test_a_river_that_cannot_be_built_is_left_out_when_tolerant(self) -> None:
        network = build(
            [*MAIN, TRIB], [river("trib", "Trib"), river("main", "Main")], tolerant=True
        )
        self.assertEqual(network.failed, {})
        self.assertEqual({s.river for s in network.stretches}, {"main", "trib"})
        lost = segment("x", [(2, 20), (10, 20)], "Lost")
        network = build(
            [*MAIN, lost], [river("lost", "Lost"), river("main", "Main")], tolerant=True
        )
        self.assertEqual(set(network.failed), {"lost"})
        self.assertIn("inland", network.failed["lost"])
        self.assertEqual({s.river for s in network.stretches}, {"main"})


class Proposal(unittest.TestCase):
    """`propose`: a first list by the rule the mock-ups used."""

    def surveys(self) -> Dyn:
        long_river = [
            segment(f"a{i}", [(2 + 2 * i, 10), (4 + 2 * i, 10)], "Alpha", order=5)
            for i in range(20)
        ]
        long_river[-1] = segment("a19", [(40, 10), (45, 10)], "Alpha", order=5)
        short = [
            segment("s1", [(2, 20), (8, 20)], "Short", order=5),
            segment("s2", [(8, 20), (12, 20)], "Short", order=3),
        ]
        ni = [
            segment("n1.1", [(2, 25), (20, 25)], source="ni", order=5, body="UKNI-B1"),
            segment("n2.2", [(2, 28), (9, 28)], source="ni", order=4, body="UKNI-B2"),
        ]
        tidal = segment("t1", [(45, 10), (50, 10), (55, 10)], None, continua="T")

        def lake(code: str, name: str, area: float, cells: tuple[int, int, int, int]) -> Dyn:
            return W.Outline(code, name, area, (self.square(cells),), "epa")

        lakes = [
            lake(
                "L1", "Gill", 1.5, (10, 8, 13, 12)
            ),  # touched by Alpha, none of it a lake today: added
            lake("L2", "Redrawn", 2.0, (20, 14, 24, 17)),  # sits on today's lake: redrawn
            lake("L3", "Far", 3.0, (30, 28, 34, 31)),  # no river near it: left out
            lake("L4", "Lough Neagh", 5.0, (50 - 14, 20, 40, 23)),
            lake("L5", "Carrigadrohid Reservoir", 4.0, (6, 14, 9, 17)),
        ]
        surveys = W.Surveys(rivers=[*long_river, *short, *ni], tidal=[], lakes=lakes)
        surveys.rivers.append(tidal)
        return surveys

    @staticmethod
    def square(cells: tuple[int, int, int, int]) -> list[list[tuple[float, float]]]:
        c0, r0, c1, r1 = cells
        return [[CROP.latlon_at(c, r) for c, r in ((c0, r0), (c1, r0), (c1, r1), (c0, r1))]]

    def test_the_rule_gives_the_expected_rivers_tiers_loughs_and_reservoirs(self) -> None:
        rows = terrain_rows(
            lakes=[(c, r) for c in range(20, 24) for r in range(14, 17)]
            + [(c, r) for c in range(36, 40) for r in range(20, 23)]
        )
        grid = W.MapGrid(CROP, rows, [[10.0] * 64 for _ in range(32)])
        surveys = self.surveys()
        text = W.propose_waters(
            surveys,
            grid,
            area_source=lambda graph, network: W.Drainage(
                areas={
                    s.id: (500.0, 500.0) if s.river == "alpha" else (5.0, 5.0)
                    for s in network.stretches
                }
            ),
        )
        document = __import__("tomllib").loads(text)
        names = {r["id"]: r for r in document["river"]}
        self.assertEqual(names["alpha"]["source"], {"epa_names": ["Alpha"]})
        self.assertEqual(
            names["alpha"]["tier"], 2
        )  # a headwater of 21 km can gather at most 20 x 21 + 40 = 460 km2
        self.assertNotIn("short", names)  # 4 km at order 5 and above is under 15 km
        ni = [r for r in document["river"] if r["name"] == ""]
        self.assertEqual(
            [r["source"] for r in ni], [{"rwb_codes": ["UKNI-B1"]}]
        )  # B2 has no segment of order 5
        loughs = {entry["name"]: entry for entry in document["lough"]}
        self.assertEqual(loughs["Gill"]["mode"], "added")
        self.assertEqual(loughs["Redrawn"]["mode"], "redrawn")
        self.assertNotIn("Far", loughs)
        self.assertTrue(loughs["Lough Neagh"]["keep_existing"])
        self.assertIn("lough-neagh-higher", loughs["Lough Neagh"]["reason"])
        self.assertEqual(
            [k["id"] for k in document["keep"]], ["island-iniscealtra", "island-inisfallen"]
        )
        reservoir = document["reservoir"][0]
        self.assertEqual(
            (reservoir["name"], reservoir["reason"]), ("Carrigadrohid Reservoir", "to be checked")
        )

    def test_any_overlap_with_todays_lake_makes_a_lough_redrawn_even_under_a_quarter_and_far_from_a_river(
        self,
    ) -> None:
        # 25 survey cells, one of them lake today: 4 per cent, well under a quarter, and no proposed river is near
        outline = W.Outline("L9", "Thin overlap", 3.0, (self.square((26, 20, 31, 25)),), "epa")
        surveys = self.surveys()
        surveys.lakes.append(outline)
        rows = terrain_rows(lakes=[(27, 22)])
        grid = W.MapGrid(CROP, rows, [[10.0] * 64 for _ in range(32)])
        document = tomllib.loads(W.propose_waters(surveys, grid, area_source=flat_areas(400.0)))
        found = {entry["name"]: entry for entry in document["lough"]}
        self.assertEqual(found["Thin overlap"]["mode"], "redrawn")
        none = W.Outline("L8", "No overlap", 3.0, (self.square((26, 26, 31, 31)),), "epa")
        surveys.lakes.append(none)
        document = tomllib.loads(W.propose_waters(surveys, grid, area_source=flat_areas(400.0)))
        self.assertNotIn(
            "No overlap", {entry["name"] for entry in document["lough"]}
        )  # not near a river, not today's lake

    def test_tiers_follow_the_drained_area(self) -> None:
        self.assertEqual([W.tier_of(a) for a in (1200, 1199.9, 300, 299.9, 0)], [1, 2, 2, 3, 3])

    def test_build_refuses_the_raw_proposal_for_its_empty_names(self) -> None:
        grid = W.MapGrid(CROP, terrain_rows(), [[10.0] * 64 for _ in range(32)])
        text = W.propose_waters(self.surveys(), grid, area_source=flat_areas(400.0))
        with self.assertRaises(W.WatersError) as raised:
            W.parse_waters(text)
        self.assertIn("name is empty", str(raised.exception))
        named = text.replace('name = ""', 'name = "Placeholder"')
        self.assertEqual(len(W.parse_waters(named).rivers), 2)


class Network(unittest.TestCase):
    def test_pieces_in_any_order_and_direction_come_out_as_stretches_running_downstream(
        self,
    ) -> None:
        reversed_piece = W.Seg("m2", "epa", 5, tuple(reversed(MAIN_2.points)), "Main")
        for pieces in (
            [MAIN_1, MAIN_2, TIDAL],
            [TIDAL, MAIN_2, MAIN_1],
            [MAIN_1, reversed_piece, TIDAL],
        ):
            network = build(pieces, [river("main", "Main")])
            self.assertEqual([s.kind for s in network.stretches], ["river", "tidal"])
            self.assertEqual(network.stretches[0].points[0], centre(2, 10))
            check_network(self, network)

    def test_a_chain_of_one_kind_with_no_join_is_one_stretch(self) -> None:
        network = build([MAIN_1, MAIN_2], [river("main", "Main")])
        self.assertEqual(len(network.stretches), 1)
        self.assertEqual(network.stretches[0].id, "main-01")
        self.assertEqual(network.stretches[0].points[0], centre(2, 10))
        self.assertTrue(
            TERRAIN.open_sea(network.stretches[0].points[-1])
        )  # by a run through the sea to open sea
        self.assertEqual(network.stretches[0].ends, "sea")

    def test_a_confluence_makes_a_join_whose_printed_points_are_equal(self) -> None:
        network = build([*MAIN, TRIB], [river("main", "Main"), river("trib", "Trib")])
        check_network(self, network)
        by_id = {s.id: s for s in network.stretches}
        self.assertEqual(by_id["trib-01"].ends, "main-02")
        self.assertEqual(
            by_id["main-01"].ends, "main-02"
        )  # main ends where the tributary arrives, so it is cut there
        self.assertEqual(by_id["trib-01"].points[-1], by_id["main-02"].points[0])
        text = W.rivers_toml(
            W.Waters(rivers=(river("main", "Main"), river("trib", "Trib"))),
            network,
            {s.id: (3.0, 4.0) for s in network.stretches},
            "x",
        )
        self.assertEqual(
            text.count(
                f"[{by_id['trib-01'].points[-1][0]:.5f}, {by_id['trib-01'].points[-1][1]:.5f}]"
            ),
            3,
        )

    def test_a_chain_marked_river_lough_river_is_three_stretches_in_order_with_exact_joins(
        self,
    ) -> None:
        pieces = [
            segment("r1", [(2, 10), (10, 10)], "Main"),
            segment("r2", [(10, 10), (14, 10), (18, 10)], None, continua="L", lake="IE_X_1"),
            segment("r3", [(18, 10), (30, 10), (46, 10)], "Main"),
        ]
        network = build(pieces, [river("main", "Main")])
        self.assertEqual(
            [(s.id, s.kind) for s in network.stretches],
            [("main-01", "river"), ("main-02", "lough"), ("main-03", "river")],
        )
        self.assertEqual([s.ends for s in network.stretches[:2]], ["main-02", "main-03"])
        self.assertEqual(network.stretches[0].points[-1], network.stretches[1].points[0])
        self.assertEqual(network.stretches[1].points[-1], network.stretches[2].points[0])
        self.assertEqual(
            network.stretches[2].ends, "sea"
        )  # by a run through the sea: the survey line stops short of open sea
        self.assertEqual(list(network.sea_runs), ["main-03"])
        check_network(self, network)

    def test_a_river_that_turns_tidal_is_two_stretches(self) -> None:
        network = build(MAIN, [river("main", "Main")])
        self.assertEqual(
            [(s.kind, s.ends) for s in network.stretches], [("river", "main-02"), ("tidal", "sea")]
        )
        self.assertEqual(
            network.stretches[1].points[-1], centre(50, 10)
        )  # cut at the first point in open sea
        check_network(self, network)

    def test_a_hand_drawn_course_begins_and_ends_a_stretch(self) -> None:
        course = W.Correction(
            "bed",
            "the old bed",
            "medium",
            "main",
            replaces=("m2",),
            course=(centre(25, 10), centre(35, 12), centre(46, 10)),
        )
        network = build(MAIN, [river("main", "Main")], corrections=[course])
        self.assertEqual([s.kind for s in network.stretches], ["river", "river", "tidal"])
        self.assertIn(centre(35, 12), network.stretches[1].points)
        self.assertEqual(network.stretches[0].points[-1], network.stretches[1].points[0])
        check_network(self, network)
        with self.assertRaises(W.WatersError):
            build(
                MAIN,
                [river("main", "Main")],
                corrections=[W.Correction("x", "r", "m", "main", omit=("nothing",))],
            )

    def test_a_line_through_a_reservoir_is_a_river(self) -> None:
        pieces = [
            segment("r1", [(2, 10), (10, 10)], "Main"),
            segment("r2", [(10, 10), (18, 10)], None, continua="L", lake="IE_RES"),
            segment("r3", [(18, 10), (46, 10)], "Main"),
            TIDAL,
        ]
        self.assertEqual(
            [s.kind for s in build(pieces, [river("main", "Main")]).stretches],
            ["river", "lough", "river", "tidal"],
        )
        reservoir = frozenset({"IE_RES"})
        network = build(pieces, [river("main", "Main")], reservoir_lakes=reservoir)
        self.assertEqual([s.kind for s in network.stretches], ["river", "tidal"])

    def test_a_side_channel_starts_without_a_join_and_ends_at_one(self) -> None:
        island = [
            segment("a", [(2, 10), (20, 10)], "Main"),
            segment("b", [(20, 10), (24, 10), (28, 10)], "Main"),  # the main channel
            segment("c", [(20, 10), (24, 14), (28, 10)], "Main"),  # round the island
            segment("d", [(28, 10), (46, 10)], "Main"),
            TIDAL,
        ]
        network = build(island, [river("main", "Main")])
        check_network(self, network)
        ends = [s.ends for s in network.stretches]
        side = next(s for s in network.stretches if centre(24, 14) in s.points)
        self.assertNotIn(side.id, ends)  # nothing joins into the start of the side channel
        self.assertIn(
            side.points[0], [p for s in network.stretches if s is not side for p in s.points]
        )  # it starts on the main channel
        self.assertNotIn(
            side.points[0], [s.points[0] for s in network.stretches if s is not side]
        )  # on a stretch, not at its start
        self.assertEqual(
            side.ends, next(s.id for s in network.stretches if s.points[0] == side.points[-1])
        )

    def test_a_missing_line_through_a_lough_is_joined(self) -> None:
        rows = terrain_rows(lakes=[(c, 10) for c in range(20, 25)])
        pieces = [
            segment("up", [(2, 10), (19, 10)], source="ni", body="UP"),
            segment("down", [(25, 10), (46, 10)], source="ni", body="DOWN"),
            TIDAL,
        ]
        rivers = [W.RiverDef("main", "Main", 1, rwb_codes=("UP", "DOWN"))]
        network = build(pieces, rivers, rows)
        self.assertEqual([s.kind for s in network.stretches], ["river", "lough", "river", "tidal"])
        self.assertEqual(network.straight_lough, ["main-02"])
        self.assertEqual(len(network.stretches[1].points), 2)
        self.assertEqual(network.stretches[1].points[0], network.stretches[0].points[-1])
        check_network(self, network, W.Terrain(CROP, rows))

    def test_ends_one_unit_apart_are_one_node(self) -> None:
        """Two surveys round the same junction to either side of a rounding edge: about a metre apart, one node."""
        near = (centre(25, 10)[0] + 0.00001, centre(25, 10)[1])
        pieces = [
            segment("m1", [(2, 10), (25, 10)], "Main"),
            W.Seg("m2", "epa", 5, (near, *MAIN_2.points[1:]), "Main"),
            TIDAL,
        ]
        network = build(pieces, [river("main", "Main")])
        self.assertEqual(len(network.stretches), 2)  # river, tidal: no gap and no confluence
        self.assertEqual([s.kind for s in network.stretches], ["river", "tidal"])

    def test_a_river_line_that_stops_short_of_the_sea_is_refused_where_no_run_can_reach_it(
        self,
    ) -> None:
        """Rule 5: a line that ends 12 cells from the sea is never sent over land; the refusal names the river, the point and the
        distance."""
        with self.assertRaises(W.WatersError) as raised:
            build([segment("r", [(2, 10), (36, 10)], "Main")], [river("main", "Main")])
        message = str(raised.exception)
        self.assertIn("river main", message)
        self.assertIn(f"{centre(36, 10)[0]:.5f}, {centre(36, 10)[1]:.5f}", message)
        self.assertIn("12 cells from the sea", message)

    def test_a_tidal_line_that_ends_short_of_open_sea_takes_the_run_of_rule_4(self) -> None:
        """A tidal line is not a mouth for being tidal: the run through the sea is what takes it to open sea."""
        pieces = [
            segment("a", [(2, 10), (20, 10)], "Main"),
            segment(
                "b", [(20, 10), (30, 10)], None, order=5
            ),  # no name, not through a lough: the river runs on
            segment("c", [(30, 10), (46, 10)], None, continua="T"),
        ]
        network = build(pieces, [river("main", "Main")])
        self.assertEqual([s.kind for s in network.stretches], ["river", "tidal"])
        self.assertTrue(TERRAIN.open_sea(network.stretches[-1].points[-1]))
        self.assertEqual(list(network.sea_runs), ["main-02"])
        check_network(self, network)

    def test_ids_do_not_depend_on_the_input_order(self) -> None:
        first = signature(build([*MAIN, TRIB], [river("main", "Main"), river("trib", "Trib")]))
        for pieces in ([TRIB, TIDAL, MAIN_2, MAIN_1], [MAIN_2, TRIB, MAIN_1, TIDAL]):
            self.assertEqual(
                signature(build(pieces, [river("trib", "Trib"), river("main", "Main")])), first
            )

    def test_the_sea_end_by_a_run_through_the_sea(self) -> None:
        network = build([segment("r", [(2, 10), (46, 10)], "Main")], [river("main", "Main")])
        stretch = network.stretches[0]
        self.assertTrue(TERRAIN.open_sea(stretch.points[-1]))
        self.assertEqual(list(network.sea_runs), ["main-01"])
        self.assertIn("through sea cells", stretch.note)
        self.assertEqual(stretch.survey_end, centre(46, 10))
        check_network(self, network)

    def test_a_river_that_ends_inland_is_refused(self) -> None:
        with self.assertRaises(W.WatersError) as raised:
            build([segment("r", [(2, 10), (10, 10)], "Main")], [river("main", "Main")])
        self.assertIn("inland", str(raised.exception))

    def test_points_are_thinned_within_the_distance_keeping_the_ends_and_written_to_five_places(
        self,
    ) -> None:
        wiggly = [
            centre(2, 10),
            (centre(3, 10)[0] + 0.00002, centre(3, 10)[1]),
            centre(4, 10),
            (centre(5, 10)[0] - 0.00003, centre(5, 10)[1]),
            centre(6, 10),
        ]
        thinned = W.thin(wiggly, 8.0)
        self.assertEqual((thinned[0], thinned[-1]), (wiggly[0], wiggly[-1]))
        self.assertEqual(len(thinned), 2)
        zigzag = [centre(2, 10), centre(3, 11), centre(4, 10)]
        self.assertEqual(W.thin(zigzag, 8.0), zigzag)  # a kink of 400 m stays
        self.assertEqual(
            W.thin(wiggly, 8.0, pinned=[wiggly[2]]), [wiggly[0], wiggly[2], wiggly[-1]]
        )
        for point in thinned:
            self.assertEqual(point, W.round_point(point))
        text = W.rivers_toml(
            W.Waters(rivers=(river("main", "Main"),)),
            build([MAIN_1, MAIN_2], [river("main", "Main")]),
            {"main-01": (3.0, 4.0)},
            "x",
        )
        for line in text.splitlines():
            if line.startswith("  ["):
                self.assertRegex(line, r"^  \[\d+\.\d{5}, -\d+\.\d{5}\],$")


class Widths(unittest.TestCase):
    RIVER = segment("w", [(c, 10) for c in (*range(2, 46, 3), 46)], "Main")
    SETTINGS = W.Settings(simplify_m=0.0)

    def widths(
        self,
        areas: tuple[float, float] | float,
        pieces: Sequence[Dyn] | None = None,
        *,
        settings: Dyn | None = None,
        tidal: Sequence[Dyn] = (),
        corrections: Sequence[Dyn] = (),
    ) -> tuple[Any, dict[str, tuple[float, float]]]:
        """The widths of a built river whose every stretch drains the given area at both points (or the given pair)."""
        network = build(
            pieces or [self.RIVER], [river("main", "Main")], settings=settings or self.SETTINGS
        )
        pair = areas if isinstance(areas, tuple) else (areas, areas)
        given = {s.id: pair for s in network.stretches}
        return network, W.stretch_widths(
            network, given, settings or self.SETTINGS, tidal, corrections
        )

    def test_the_rule_for_given_areas(self) -> None:
        self.assertAlmostEqual(W.width_of(100.0, 2.3, 0.4), 2.3 * 100**0.4)
        _, widths = self.widths(400.0)
        self.assertEqual(widths["main-01"][1], round(2.3 * 400**0.4, 1))

    def test_each_end_has_its_own_width(self) -> None:
        _, widths = self.widths((1.0, 120.0))
        self.assertEqual(widths["main-01"], (W.final_width(2.3), W.final_width(2.3 * 120**0.4)))

    def test_a_stretch_whose_own_area_is_under_a_square_kilometre_has_it_at_both_ends(self) -> None:
        _, widths = self.widths(0.3)
        self.assertEqual(widths["main-01"], (W.final_width(2.3 * 0.3**0.4),) * 2)

    def test_a_width_under_half_a_metre_is_written_as_half_a_metre(self) -> None:
        _, widths = self.widths(1.0, settings=W.Settings(a=0.1, simplify_m=0.0))
        self.assertEqual(widths["main-01"], (0.5, 0.5))
        self.assertEqual(W.final_width(0.04), 0.5)
        self.assertEqual(W.final_width(3.14159), 3.1)

    def test_a_tidal_stretch_takes_its_outlines_width_and_its_cap(self) -> None:
        def outline(half_height: float) -> Dyn:
            ring = [
                CROP.latlon_at(c, r)
                for c, r in (
                    (42.0, 10.5 - half_height),
                    (60.0, 10.5 - half_height),
                    (60.0, 10.5 + half_height),
                    (42.0, 10.5 + half_height),
                )
            ]
            return W.Outline("T1", "Estuary", 1.0, ([ring],), "epa")

        narrow = outline(
            0.3
        )  # 18 x 0.6 cells: twice area over perimeter is 0.58 of a cell, about 280 m
        mean = W.polygon_mean_width_m(narrow.polygons[0])
        self.assertAlmostEqual(mean, 2 * 18 * 0.6 / (2 * 18.6) * 839 * 0.5663, delta=15)
        _, widths = self.widths(50.0, [self.RIVER, TIDAL], tidal=[narrow])
        self.assertEqual(widths["main-02"], (W.final_width(mean), W.final_width(mean)))
        self.assertLess(widths["main-01"][1], 20.0)  # the river above the estuary is not affected
        _, capped = self.widths(50.0, [self.RIVER, TIDAL], tidal=[outline(10.0)])
        self.assertEqual(capped["main-02"], (800.0, 800.0))

    def test_each_kind_of_correction(self) -> None:
        corrections = [
            W.Correction("c1", "r", "high", "main", stretch="main-01", width_m=(10.0, 12.0)),
            W.Correction("c2", "r", "low", "main", width_factor=2.0),
        ]
        _, plain = self.widths(100.0, [self.RIVER, TIDAL])
        _, corrected = self.widths(100.0, [self.RIVER, TIDAL], corrections=corrections[:1])
        self.assertEqual(corrected["main-01"], (10.0, 12.0))
        self.assertEqual(corrected["main-02"], plain["main-02"])
        _, doubled = self.widths(100.0, [self.RIVER, TIDAL], corrections=corrections[1:])
        self.assertEqual(doubled["main-02"], tuple(W.final_width(2 * w) for w in plain["main-02"]))
        self.assertIn("width 10.0 to 12.0 m", corrections[0].describe())
        omit = W.Correction("c3", "r", "low", "main", omit=("t1",))
        self.assertEqual(len(build(MAIN, [river("main", "Main")], corrections=[omit]).stretches), 1)


if __name__ == "__main__":
    unittest.main()
