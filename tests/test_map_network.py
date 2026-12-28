"""Contract tests for the travel network tool: movement, routing, proposals and resolution."""

import tempfile
import tomllib
import unittest
from fractions import Fraction
from itertools import pairwise
from pathlib import Path

from map_network_fix import network


class MovementTests(unittest.TestCase):
    def test_two_cell_step_preserves_course_and_checks_both_middle_cells(self) -> None:
        land = [[True, True, False], [False, True, True]]
        course = [(0, 0), (2, 1)]
        self.assertTrue(network.legal_course(land, course))
        self.assertEqual(course, [(0, 0), (2, 1)])
        land[0][1] = False
        self.assertFalse(network.legal_course(land, course))

    def test_diagonal_cannot_cut_between_water_cells(self) -> None:
        land = [[True, False], [False, True]]
        self.assertFalse(network.legal_course(land, [(0, 0), (1, 1)]))
        self.assertFalse(network.legal_course(land, [(0, 0), (2, 0)]))


class RoutingTests(unittest.TestCase):
    def test_routes_through_waypoint_and_avoids_expensive_ground(self) -> None:
        land = [[True] * 7 for _ in range(5)]
        land[2][3] = False
        costs = [[1] * 7 for _ in range(5)]
        costs[1] = [20] * 7
        result = network.route(land, costs, [(0, 2), (3, 4), (6, 2)])
        self.assertIn((3, 4), result)
        self.assertNotIn((3, 2), result)
        self.assertGreaterEqual(min(y for _, y in result), 2)
        self.assertTrue(network.legal_course(land, result))
        self.assertEqual(result, network.route(land, costs, [(0, 2), (3, 4), (6, 2)]))

    def test_unreachable_waypoint_is_refused(self) -> None:
        land = [[True, False, True]]
        with self.assertRaisesRegex(ValueError, "no course"):
            network.route(land, [[1, 1, 1]], [(0, 0), (2, 0)])

    def test_earlier_ground_discount_can_change_route(self) -> None:
        land = [[True] * 7 for _ in range(3)]
        costs = [[100] * 7 for _ in range(3)]
        earlier = {(x, 0) for x in range(7)} | {(0, 1), (6, 1)}
        direct = network.route(land, costs, [(0, 1), (6, 1)])
        reused = network.route(land, costs, [(0, 1), (6, 1)], earlier=earlier, reuse=100_000)
        self.assertTrue(all(y == 1 for _, y in direct))
        self.assertTrue(any(y == 0 for _, y in reused))


class CompletionTests(unittest.TestCase):
    def test_first_legal_parent_endpoint_is_chosen_without_changing_parent(self) -> None:
        land = [[True] * 4 for _ in range(2)]
        parent = [(3, 0), (2, 1)]
        child = [(1, 0), (2, 0)]
        self.assertEqual(network.complete_join(land, parent, child), [(1, 0), (2, 0), (3, 0)])
        self.assertEqual(parent, [(3, 0), (2, 1)])

    def test_singleton_is_relocated_to_parent(self) -> None:
        land = [[True] * 4 for _ in range(2)]
        self.assertEqual(network.complete_join(land, [(3, 0), (2, 1)], [(2, 0)]), [(3, 0)])

    def test_refuses_when_neither_completion_is_legal(self) -> None:
        land = [[True, True, True, False], [True, False, False, True]]
        with self.assertRaisesRegex(ValueError, "no legal completion"):
            network.complete_join(land, [(3, 0), (2, 1)], [(2, 0)])

    def test_only_legal_endpoint_is_selected(self) -> None:
        land = [[True, True, True, False], [True, True, True, True]]
        self.assertEqual(
            network.complete_join(land, [(3, 0), (2, 1)], [(1, 0), (2, 0)]),
            [(1, 0), (2, 0), (2, 1)],
        )


class GroundMarkTests(unittest.TestCase):
    def test_diagonal_leaning_cell_changes_mark_but_unrelated_cell_does_not(self) -> None:
        terrain = [[1] * 4 for _ in range(4)]
        course = [(0, 0), (1, 1)]
        original = network.ground_mark(course, terrain)
        terrain[3][3] = 2
        self.assertEqual(original, network.ground_mark(course, terrain))
        terrain[0][1] = 2
        self.assertNotEqual(original, network.ground_mark(course, terrain))


class CostTests(unittest.TestCase):
    def test_slope_and_river_costs_can_change_the_course(self) -> None:
        land = [[True] * 5 for _ in range(3)]
        costs = [[100] * 5 for _ in range(3)]
        elevations = [[0] * 5 for _ in range(3)]
        elevations[1][2] = 10000
        steep = network.route(land, costs, [(0, 1), (4, 1)], elevation=elevations, slope=10_000_000)
        self.assertNotIn((2, 1), steep)
        crossings = {((1, 1), (2, 1)): 10000000000}
        diverted = network.route(land, costs, [(0, 1), (4, 1)], crossings=crossings)
        self.assertNotIn(((1, 1), (2, 1)), list(pairwise(diverted)))


class TerrainTests(unittest.TestCase):
    def test_land_uses_terrain_kind_including_offshore_place_cells(self) -> None:
        rules = [
            {"key": "000001", "kind": "land"},
            {"key": "000002", "kind": "lake"},
            {"key": "000003", "kind": "sea"},
        ]
        self.assertEqual(
            network.terrain_land([[(0, 0, 1), (0, 0, 2), (0, 0, 3)]], rules), [[True, False, False]]
        )
        with self.assertRaisesRegex(ValueError, "unknown terrain"):
            network.terrain_land([[(0, 0, 4)]], rules)

    def test_fertility_reduces_ground_cost_without_float_ties(self) -> None:
        costs = network.terrain_costs([["pasture", "pasture"]], [[0, 250]], {"pasture": "1"}, "0.5")
        self.assertEqual(costs, [[1250000, 750000]])

    def test_ground_mark_changes_when_a_river_crossing_changes(self) -> None:
        course = [(0, 0), (1, 0)]
        terrain = [[1, 1]]
        first = network.ground_mark(course, terrain, crossings=(("river", 20),))
        second = network.ground_mark(course, terrain, crossings=(("river", 21),))
        self.assertNotEqual(first, second)


class TopologyTests(unittest.TestCase):
    def test_shared_course_is_one_stretch_even_when_traversed_backwards(self) -> None:
        courses = {"a": [(0, 0), (1, 0), (2, 0), (3, 0)], "b": [(2, 0), (1, 0), (0, 0)]}
        stretches, links = network.split_courses(courses, set())
        self.assertEqual(len(stretches), 2)
        self.assertEqual(links["a"][0][0], links["b"][0][0])
        self.assertNotEqual(links["a"][0][1], links["b"][0][1])

    def test_loop_cuts_at_first_and_second_occurrence(self) -> None:
        courses = {"a": [(0, 0), (1, 0), (1, 1), (0, 1), (1, 0), (2, 0)]}
        stretches, links = network.split_courses(courses, {(1, 0)})
        lines = [stretches[index] for index, _ in links["a"]]
        self.assertEqual(len(lines), 3)
        self.assertEqual(lines[1][0], lines[1][-1])

    def test_ids_survive_and_removed_highest_id_is_not_reused(self) -> None:
        old = {((0, 0), (1, 0)): 3, ((1, 0), (2, 0)): 8}
        kept, next_id = network.allocate_ids([((0, 0), (1, 0))], old, 9)
        self.assertEqual(kept, {((0, 0), (1, 0)): 3})
        assigned, next_id = network.allocate_ids(
            [((0, 0), (1, 0)), ((1, 0), (3, 0))], kept, next_id
        )
        self.assertEqual(assigned[((1, 0), (3, 0))], 9)
        self.assertEqual(next_id, 10)


class CoordinateTests(unittest.TestCase):
    def test_side_table_is_written_with_the_network_header(self) -> None:
        graph = {"format": 4, "cell_side_mm": [475671, 475723]}
        stored = tomllib.loads(network.dump_roads(graph))
        self.assertEqual(stored["cell_side_mm"], [475671, 475723])

    def test_ground_cell_sides_use_row_midpoint_and_millimetres(self) -> None:
        self.assertEqual(network.cell_side_lengths_mm(15000, 3), [475671, 475723, 475774])
        self.assertEqual(network.cell_side_lengths_mm(15001, 2), [475723, 475774])

    def test_cell_centres_give_ground_length_and_tidal_zero(self) -> None:
        origin = (20000, 15000)
        self.assertEqual(network.ground_length([(0, 0)], origin), 0)
        length = network.ground_length([(0, 0), (1, 0)], origin)
        self.assertGreater(length, 450)
        self.assertLess(length, 600)
        self.assertEqual(length, network.ground_length([(1, 0), (0, 0)], origin))


class InputTests(unittest.TestCase):
    def test_classification_uses_terrain_name_and_rejects_unknown_pixels(self) -> None:
        rules = [
            {"key": "010203", "kind": "land", "name": "pasture"},
            {"key": "040506", "kind": "lake", "name": "lake"},
        ]
        self.assertEqual(
            network.terrain_names([[(1, 2, 3), (4, 5, 6)]], rules), [["pasture", "lake"]]
        )
        with self.assertRaisesRegex(ValueError, "unknown terrain"):
            network.terrain_names([[(8, 8, 8)]], rules)

    def test_ireland_terrain_places_inishmacsaint_on_land(self) -> None:
        map_dir = Path(__file__).resolve().parents[1] / "assets/map/ireland"
        layers = network.read_rasters(map_dir)
        self.assertEqual(layers["terrain"][258][418], "pasture")
        self.assertTrue(layers["land"][258][418])


class RiverTests(unittest.TestCase):
    def test_crossing_uses_position_on_river_for_width(self) -> None:
        river = [(0, 0), (0, 20), (0, 100)]
        crossings = network.river_crossings([(-1, 50), (1, 50)], river, (10, 30))
        self.assertEqual(len(crossings), 1)
        self.assertEqual(crossings[0][1], 20)

    def test_parallel_segments_have_no_crossing(self) -> None:
        self.assertEqual(network.river_crossings([(0, 0), (2, 0)], [(0, 1), (2, 1)], (20, 30)), [])


class FreshnessTests(unittest.TestCase):
    def test_change_to_any_input_or_creation_of_absent_network_invalidates_preview(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            hand, raster, stored = root / "network.toml", root / "terrain.png", root / "roads.toml"
            hand.write_bytes(b"hand")
            raster.write_bytes(b"map")
            files = {"hand": hand, "raster": raster, "stored": stored}
            captured = network.snapshot(files)
            self.assertTrue(network.snapshot_matches(files, captured))
            raster.write_bytes(b"new map")
            self.assertFalse(network.snapshot_matches(files, captured))
            raster.write_bytes(b"map")
            stored.write_bytes(b"network")
            self.assertFalse(network.snapshot_matches(files, captured))


class StartingStateTests(unittest.TestCase):
    def test_shared_state_prefers_road_then_higher_level(self) -> None:
        self.assertEqual(
            network.starting_state([("path", 5), ("road", 1), ("road", 3)]), ("road", 3)
        )
        self.assertEqual(network.starting_state([("path", 1), ("path", 5)]), ("path", 5))


class HandListTests(unittest.TestCase):
    def test_refuses_unknown_key_bad_level_and_late_parent(self) -> None:
        land = [[True] * 4 for _ in range(2)]
        locations = {"a": (0, 0), "b": (3, 0)}
        first = {"id": "a_to_b", "from": "a", "to": "b", "category": "road", "level": 1}
        second = {
            "id": "child",
            "from": "a",
            "to": {"parent": "a_to_b", "cell": [1, 0]},
            "category": "path",
            "level": 1,
        }
        network.validate_hand_list({"link": [first, second]}, locations, land)
        with self.assertRaisesRegex(ValueError, "unknown"):
            network.validate_hand_list({"link": [{**first, "typo": 1}]}, locations, land)
        with self.assertRaisesRegex(ValueError, "level"):
            network.validate_hand_list({"link": [{**first, "level": 6}]}, locations, land)
        with self.assertRaisesRegex(ValueError, "parent"):
            network.validate_hand_list({"link": [second, first]}, locations, land)

    def test_same_node_with_via_is_refused_and_without_is_allowed(self) -> None:
        land = [[True] * 3]
        locations = {"a": (0, 0), "b": (2, 0)}
        parent = {"id": "parent", "from": "a", "to": "b", "category": "road", "level": 1}
        child = {
            "id": "child",
            "from": "a",
            "to": {"parent": "parent", "cell": [0, 0]},
            "category": "path",
            "level": 1,
        }
        network.validate_hand_list({"link": [parent, child]}, locations, land)
        with self.assertRaisesRegex(ValueError, "link child: same node"):
            network.validate_hand_list({"link": [parent, {**child, "via": ["b"]}]}, locations, land)

    def test_landing_has_exactly_one_access_and_must_be_land(self) -> None:
        land = [[True, False]]
        locations = {"isle": (0, 0)}
        access = [{"place": "isle", "quality": "offshore"}]
        with self.assertRaisesRegex(ValueError, "missing landing"):
            network.validate_hand_list({"access": access}, locations, land)
        with self.assertRaisesRegex(ValueError, "on water"):
            network.validate_hand_list(
                {"access": access, "landing": [{"place": "isle", "cell": [1, 0]}]}, locations, land
            )

    def test_white_island_completion_crosses_drumragh_at_recorded_width(self) -> None:
        import tomllib  # noqa: PLC0415  # Only this real-map witness needs TOML parsing.

        root = Path(__file__).resolve().parents[1]
        map_dir = root / "assets/map/ireland"
        crop = tomllib.loads((map_dir / "map.toml").read_text())["crop"]
        rivers = tomllib.loads((map_dir / "rivers.toml").read_text())["stretch"]
        drumragh = next(stretch for stretch in rivers if stretch["id"] == "drumragh-01")
        origin = tuple(crop["origin"])
        points = [network.project_point(lat, lon, origin) for lat, lon in drumragh["points"]]
        course = [(479_500_000, 223_500_000), (480_500_000, 224_500_000)]
        widths = tuple(Fraction(str(value)) for value in drumragh["width_m"])
        crossings = network.river_crossings(course, points, widths)
        self.assertEqual(len(crossings), 1)
        self.assertAlmostEqual(float(crossings[0][1]), 22.6, places=1)

    def test_pin_parent_and_landing_bounds_and_duplicate_access_are_named(self) -> None:
        import math  # noqa: PLC0415  # Project a small validation fixture.

        radius = 6_378_137.0
        half = math.pi * radius

        def point(x: int, y: int) -> tuple[float, float]:
            lon = math.degrees(((22436 + x + 0.5) * 839 - half) / radius)
            lat = math.degrees(
                2 * math.atan(math.exp((half - (14979 + y + 0.5) * 839) / radius)) - math.pi / 2
            )
            return lat, lon

        land = [[True, False, True], [True, True, True]]
        locations = {"a": (0, 0), "b": (2, 0)}
        road = {"id": "road", "from": "a", "to": "b", "category": "road", "level": 1}
        lat, lon = point(1, 0)
        with self.assertRaisesRegex(ValueError, "link road pin.*water"):
            network.validate_hand_list(
                {"link": [{**road, "via": [{"lat": lat, "lon": lon, "note": "pin"}]}]},
                locations,
                land,
                (22436, 14979),
            )
        with self.assertRaisesRegex(ValueError, "link road pin.*outside"):
            network.validate_hand_list(
                {"link": [{**road, "via": [{"lat": 0, "lon": 0, "note": "pin"}]}]},
                locations,
                land,
                (22436, 14979),
            )
        child = {
            "id": "child",
            "from": "a",
            "to": {"parent": "road", "cell": [1, 0]},
            "category": "path",
            "level": 1,
        }
        with self.assertRaisesRegex(ValueError, "link child parent.*water"):
            network.validate_hand_list({"link": [road, child]}, locations, land)
        access = [{"place": "a", "quality": "offshore"}]
        landing = {"place": "a", "cell": [0, 0]}
        with self.assertRaisesRegex(ValueError, "landing a: repeated"):
            network.validate_hand_list(
                {"access": access, "landing": [landing, landing]}, locations, land
            )
        with self.assertRaisesRegex(ValueError, "access a: repeated"):
            network.validate_hand_list({"access": access * 2}, locations, land)


class ProposalTests(unittest.TestCase):
    def test_moved_parent_blocks_child_and_propagates_to_descendant(self) -> None:
        land = [[True] * 5 for _ in range(3)]
        costs = [[1] * 5 for _ in range(3)]
        links = [
            {"id": "parent", "points": [(0, 0), (2, 2), (4, 0)]},
            {"id": "child", "points": [(0, 1), (2, 0)], "joins": [("parent", (2, 0))]},
            {"id": "grandchild", "points": [(1, 1), (0, 1)], "joins": [("child", (0, 1))]},
        ]
        baseline = {
            "parent": {"course": [(0, 0), (2, 0), (4, 0)], "points": [(0, 0), (4, 0)]},
            "child": {"course": [(0, 1), (2, 0)], "points": [(0, 1), (2, 0)]},
            "grandchild": {"course": [(1, 1), (0, 1)], "points": [(1, 1), (0, 1)]},
        }
        result = network.propose_courses(links, baseline, land, costs)
        self.assertIn("parent", result["candidates"])
        self.assertIn("child", result["blocked"])
        self.assertIn("grandchild", result["blocked"])
        self.assertIn("parent", result["blocked"]["child"])
        self.assertIn("child", result["blocked"]["grandchild"])

    def test_changed_pin_is_proposed_again_until_baseline_changes(self) -> None:
        land = [[True] * 4 for _ in range(3)]
        costs = [[1] * 4 for _ in range(3)]
        links = [{"id": "road", "points": [(0, 0), (2, 2), (3, 0)]}]
        baseline = {
            "road": {"course": [(0, 0), (1, 0), (2, 0), (3, 0)], "points": [(0, 0), (3, 0)]}
        }
        first = network.propose_courses(links, baseline, land, costs)
        again = network.propose_courses(links, baseline, land, costs)
        self.assertEqual(first, again)
        self.assertIn((2, 2), first["candidates"]["road"])
        self.assertEqual(baseline["road"]["points"], [(0, 0), (3, 0)])

    def test_flooded_support_cell_causes_reroute(self) -> None:
        land = [[True, False], [True, True]]
        costs = [[1, 1], [1, 1]]
        links = [{"id": "road", "points": [(0, 0), (1, 1)]}]
        baseline = {"road": {"course": [(0, 0), (1, 1)], "points": [(0, 0), (1, 1)]}}
        result = network.propose_courses(links, baseline, land, costs)
        self.assertEqual(result["candidates"]["road"], [(0, 0), (0, 1), (1, 1)])

    def test_new_blocked_child_and_descendant_have_no_candidate(self) -> None:
        land = [[True] * 5 for _ in range(3)]
        links = [
            {"id": "parent", "points": [(0, 0), (4, 0)], "joins": []},
            {"id": "new", "points": [(2, 2), (2, 1)], "joins": [("parent", (2, 1))]},
            {"id": "later", "points": [(1, 2), (2, 2)], "joins": [("new", (2, 2))]},
        ]
        baseline = {
            "parent": {
                "course": [(0, 0), (1, 0), (2, 0), (3, 0), (4, 0)],
                "points": [(0, 0), (4, 0)],
            }
        }
        proposal = network.propose_courses(links, baseline, land, [[1] * 5 for _ in range(3)])
        self.assertFalse(proposal["complete"])
        self.assertIn("nearest", proposal["blocked"]["new"])
        self.assertIn("waiting for blocked parent new", proposal["blocked"]["later"])
        self.assertNotIn("new", proposal["candidates"])
        self.assertNotIn("later", proposal["candidates"])

    def test_only_links_with_changed_resolved_places_are_proposed(self) -> None:
        land = [[True] * 5 for _ in range(3)]
        costs = [[1] * 5 for _ in range(3)]
        links = [
            {"id": "end", "points": [(0, 0), (4, 1)], "joins": []},
            {"id": "through", "points": [(0, 2), (4, 1), (4, 2)], "joins": []},
            {"id": "untouched", "points": [(0, 2), (4, 2)], "joins": []},
        ]
        baseline = {
            "end": {"course": [(0, 0), (1, 0), (2, 0), (3, 0), (4, 0)], "points": [(0, 0), (4, 0)]},
            "through": {
                "course": [(0, 2), (2, 1), (4, 0), (4, 1), (4, 2)],
                "points": [(0, 2), (4, 0), (4, 2)],
            },
            "untouched": {
                "course": [(0, 2), (1, 2), (2, 2), (3, 2), (4, 2)],
                "points": [(0, 2), (4, 2)],
            },
        }
        plan = network.propose_courses(links, baseline, land, costs)
        self.assertEqual(set(plan["candidates"]), {"end", "through"})


class ResolutionTests(unittest.TestCase):
    def test_offshore_end_and_through_waypoint_resolve_to_landing(self) -> None:
        locations = {"a": (0, 0), "isle": (2, 1), "b": (4, 0)}
        data = {
            "access": [{"place": "isle", "quality": "offshore"}],
            "landing": [{"place": "isle", "cell": [2, 0]}],
            "link": [
                {
                    "id": "route",
                    "from": "a",
                    "to": "b",
                    "via": ["isle"],
                    "category": "road",
                    "level": 1,
                },
                {"id": "approach", "from": "isle", "to": "a", "category": "path", "level": 1},
            ],
        }
        resolved = network.resolve_links(data, locations, (0, 0))
        self.assertEqual(resolved[0]["points"], [(0, 0), (2, 0), (4, 0)])
        self.assertEqual(resolved[1]["points"], [(2, 0), (0, 0)])

    def test_ireland_locations_project_to_the_scenario_cells(self) -> None:
        root = Path(__file__).resolve().parents[1]
        origin = (22436, 14979)
        locations = network.read_locations(
            root / "assets/scenarios/ireland-768/locations.toml", origin
        )
        self.assertEqual(len(locations), 125)
        self.assertEqual(locations["inishmacsaint"], (418, 258))
