"""Contract tests for travel network storage, seeding, reports, acceptance and preview."""

import tempfile
import unittest
from fractions import Fraction
from itertools import pairwise
from pathlib import Path
from typing import Any
from unittest import mock

from map_network_fix import network


class StorageTests(unittest.TestCase):
    def test_toml_is_sorted_and_preserves_direction_and_tidal_connector(self) -> None:
        import tomllib  # noqa: PLC0415  # Only the storage witness parses TOML.

        graph: dict[str, Any] = {
            "format": 1,
            "hand_list_sha256": "a" * 64,
            "baseline_sha256": "b" * 64,
            "next_node_id": 3,
            "next_stretch_id": 2,
            "node": [
                {"id": 2, "kind": "place", "cell": [0, 0], "place": "isle"},
                {"id": 1, "kind": "landing", "cell": [0, 0], "place": "isle"},
            ],
            "stretch": [
                {
                    "id": 1,
                    "from": 1,
                    "to": 2,
                    "cells": [[0, 0]],
                    "length_m": 0,
                    "category": "path",
                    "level": 1,
                    "tidal": True,
                }
            ],
            "link": [
                {"id": "road", "from_node": 1, "to_node": 1, "stretches": [], "record": "seed"}
            ],
            "join": [],
            "road": [],
            "access": [{"place": "isle", "quality": "offshore_at_high_tide", "landing": 1}],
        }
        text = network.dump_roads(graph)
        parsed = tomllib.loads(text)
        self.assertEqual(parsed["node"][0]["id"], 1)
        self.assertEqual(parsed["stretch"][0]["cells"], [[0, 0]])
        self.assertTrue(parsed["stretch"][0]["tidal"])
        self.assertEqual(parsed["link"][0]["stretches"], [])
        graph["node"].reverse()
        self.assertEqual(network.dump_roads(graph), text)

    def test_build_graph_joins_parent_and_keeps_offshore_place_separate(self) -> None:
        places = {"a": (0, 0), "b": (3, 0), "c": (1, 1), "isle": (2, 0)}
        access = {"isle": ("offshore", (2, 0))}
        links = [
            {
                "id": "parent",
                "from": "a",
                "to": "b",
                "category": "road",
                "level": 1,
                "record": "seed",
            },
            {
                "id": "child",
                "from": "c",
                "to": {"parent": "parent", "cell": [1, 0]},
                "category": "path",
                "level": 1,
                "record": "seed",
            },
        ]
        courses = {"parent": [(0, 0), (1, 0), (2, 0), (3, 0)], "child": [(1, 1), (1, 0)]}
        graph = network.make_graph(
            places, access, links, courses, [], (20000, 15000), "a" * 64, "b" * 64
        )
        isle = next(
            node
            for node in graph["node"]
            if node.get("place") == "isle" and node["kind"] == "place"
        )
        landing = next(
            node
            for node in graph["node"]
            if node.get("place") == "isle" and node["kind"] == "landing"
        )
        self.assertNotEqual(isle["id"], landing["id"])
        self.assertFalse(
            any(isle["id"] in (stretch["from"], stretch["to"]) for stretch in graph["stretch"])
        )
        self.assertEqual(graph["join"][0]["link"], "child")
        self.assertEqual(graph["join"][0]["parent"], "parent")
        self.assertEqual(
            network.dump_roads(graph),
            network.dump_roads(
                network.make_graph(
                    places,
                    access,
                    links,
                    courses,
                    [],
                    (20000, 15000),
                    "a" * 64,
                    "b" * 64,
                    previous=graph,
                )
            ),
        )

    def test_tidal_connector_can_be_one_cell_and_has_stable_id(self) -> None:
        places = {"a": (0, 0), "b": (2, 0), "tide": (1, 0)}
        access = {"tide": ("offshore_at_high_tide", (1, 0))}
        links = [
            {"id": "road", "from": "a", "to": "b", "category": "road", "level": 1, "record": "seed"}
        ]
        courses = {"road": [(0, 0), (1, 0), (2, 0)]}
        graph = network.make_graph(
            places, access, links, courses, [], (20000, 15000), "a" * 64, "b" * 64
        )
        tidal = next(stretch for stretch in graph["stretch"] if stretch["tidal"])
        self.assertEqual(tidal["cells"], [[1, 0]])
        self.assertEqual(tidal["length_m"], 0)
        again = network.make_graph(
            places, access, links, courses, [], (20000, 15000), "a" * 64, "b" * 64, previous=graph
        )
        self.assertEqual(network.dump_roads(graph), network.dump_roads(again))

    def test_graph_refuses_course_that_does_not_reach_declared_end(self) -> None:
        places = {"a": (0, 0), "b": (2, 0)}
        links = [
            {"id": "road", "from": "a", "to": "b", "category": "road", "level": 1, "record": "seed"}
        ]
        with self.assertRaisesRegex(ValueError, "road.*endpoint"):
            network.make_graph(
                places,
                {},
                links,
                {"road": [(0, 0), (1, 0)]},
                [],
                (20000, 15000),
                "a" * 64,
                "b" * 64,
            )

    def test_join_distance_uses_first_visit_on_looping_parent(self) -> None:
        places = {"a": (0, 0), "b": (3, 0), "c": (1, 2)}
        links = [
            {
                "id": "parent",
                "from": "a",
                "to": "b",
                "category": "road",
                "level": 1,
                "record": "seed",
            },
            {
                "id": "child",
                "from": "c",
                "to": {"parent": "parent", "cell": [1, 0]},
                "category": "path",
                "level": 1,
                "record": "seed",
            },
        ]
        courses = {
            "parent": [(0, 0), (1, 0), (1, 1), (0, 1), (1, 0), (2, 0), (3, 0)],
            "child": [(1, 2), (1, 1), (1, 0)],
        }
        graph = network.make_graph(
            places, {}, links, courses, [], (20000, 15000), "a" * 64, "b" * 64
        )
        self.assertEqual(
            graph["join"][0]["along_m"], network.ground_length([(0, 0), (1, 0)], (20000, 15000))
        )

    def test_replacing_junction_identity_does_not_reuse_changed_stretch_ids(self) -> None:
        places = {"a": (0, 0), "b": (2, 0), "c": (1, 1)}
        links = [
            {
                "id": "parent",
                "from": "a",
                "to": "b",
                "category": "road",
                "level": 1,
                "record": "seed",
            },
            {
                "id": "child",
                "from": "c",
                "to": {"parent": "parent", "cell": [1, 0]},
                "category": "path",
                "level": 1,
                "record": "seed",
            },
        ]
        courses = {"parent": [(0, 0), (1, 0), (2, 0)], "child": [(1, 1), (1, 0)]}
        old = network.make_graph(places, {}, links, courses, [], (20000, 15000), "a" * 64, "b" * 64)
        new = network.make_graph(
            {**places, "d": (1, 0)},
            {},
            links,
            courses,
            [],
            (20000, 15000),
            "a" * 64,
            "b" * 64,
            previous=old,
        )
        old_ids = {stretch["id"] for stretch in old["stretch"]}
        new_ids = {stretch["id"] for stretch in new["stretch"]}
        self.assertTrue(old_ids.isdisjoint(new_ids))

    def test_same_node_link_cannot_hide_a_nonempty_loop(self) -> None:
        places = {"a": (0, 0)}
        links = [
            {"id": "loop", "from": "a", "to": "a", "category": "path", "level": 1, "record": "seed"}
        ]
        with self.assertRaisesRegex(ValueError, "same node"):
            network.make_graph(
                places,
                {},
                links,
                {"loop": [(0, 0), (1, 0), (0, 0)]},
                [],
                (20000, 15000),
                "a" * 64,
                "b" * 64,
            )

    def test_tidal_connector_can_span_water_without_land_link(self) -> None:
        places = {"a": (0, 1), "tide": (2, 0)}
        access = {"tide": ("offshore_at_high_tide", (0, 0))}
        links = [
            {
                "id": "approach",
                "from": "a",
                "to": "tide",
                "category": "path",
                "level": 1,
                "record": "seed",
            }
        ]
        graph = network.make_graph(
            places,
            access,
            links,
            {"approach": [(0, 1), (0, 0)]},
            [],
            (20000, 15000),
            "a" * 64,
            "b" * 64,
        )
        tidal = next(stretch for stretch in graph["stretch"] if stretch["tidal"])
        self.assertEqual(tidal["cells"], [[0, 0], [2, 0]])
        self.assertEqual(tidal["length_m"], network.ground_length([(0, 0), (2, 0)], (20000, 15000)))
        self.assertGreater(tidal["length_m"], 0)
        self.assertNotIn(tidal["id"], [part[0] for part in graph["link"][0]["stretches"]])

    def test_parent_join_at_offshore_place_uses_landing_and_keeps_through_traffic(self) -> None:
        places = {"a": (0, 0), "b": (4, 0), "isle": (2, 1), "child": (1, 1)}
        access = {"isle": ("offshore", (2, 0))}
        links = [
            {
                "id": "parent",
                "from": "a",
                "to": "b",
                "category": "road",
                "level": 1,
                "record": "seed",
            },
            {
                "id": "child",
                "from": "child",
                "to": {"parent": "parent", "cell": [2, 0]},
                "category": "path",
                "level": 1,
                "record": "seed",
            },
        ]
        courses = {"parent": [(0, 0), (1, 0), (2, 0), (3, 0), (4, 0)], "child": [(1, 1), (2, 0)]}
        graph = network.make_graph(
            places, access, links, courses, [], (20000, 15000), "a" * 64, "b" * 64
        )
        landing = next(
            n for n in graph["node"] if n.get("place") == "isle" and n["kind"] == "landing"
        )
        offshore = next(
            n for n in graph["node"] if n.get("place") == "isle" and n["kind"] == "place"
        )
        self.assertEqual(graph["join"][0]["node"], landing["id"])
        self.assertFalse(any(offshore["id"] in (s["from"], s["to"]) for s in graph["stretch"]))
        self.assertEqual(sum(landing["id"] in (s["from"], s["to"]) for s in graph["stretch"]), 3)


class SeedTests(unittest.TestCase):
    def test_import_completes_child_without_changing_parent_and_keeps_evidence(self) -> None:
        land = [[True] * 4 for _ in range(2)]
        links = [
            {"id": "parent", "points": [(3, 0), (2, 1)], "joins": []},
            {"id": "child", "points": [(1, 0), (3, 0)], "joins": [("parent", (3, 0))]},
        ]
        seed = {"parent": [(3, 0), (2, 1)], "child": [(1, 0), (2, 0)]}
        baseline, completions = network.import_seed(links, seed, land)
        self.assertEqual(baseline["parent"]["course"], seed["parent"])
        self.assertEqual(baseline["child"]["course"], [(1, 0), (2, 0), (3, 0)])
        self.assertEqual(completions, [{"link": "child", "from": (2, 0), "added": (3, 0)}])
        self.assertEqual(seed["child"], [(1, 0), (2, 0)])

    def test_singleton_seed_moves_place_to_road_without_a_stretch(self) -> None:
        land = [[True] * 4 for _ in range(2)]
        links = [
            {"id": "parent", "points": [(3, 0), (2, 1)], "joins": []},
            {"id": "child", "points": [(2, 0), (3, 0)], "joins": [("parent", (3, 0))]},
        ]
        seed = {"parent": [(3, 0), (2, 1)], "child": [(2, 0)]}
        baseline, _ = network.import_seed(links, seed, land)
        self.assertEqual(baseline["child"]["course"], [(3, 0)])
        self.assertEqual(baseline["child"]["points"], [(3, 0), (3, 0)])

    def test_index_returns_same_drumragh_crossing_as_polyline(self) -> None:
        import tomllib  # noqa: PLC0415  # This witness loads the shipped river network.

        root = Path(__file__).resolve().parents[1]
        map_dir = root / "assets/map/ireland"
        crop = tomllib.loads((map_dir / "map.toml").read_text())["crop"]
        rivers = tomllib.loads((map_dir / "rivers.toml").read_text())["stretch"]
        drumragh = next(stretch for stretch in rivers if stretch["id"] == "drumragh-01")
        index = network.RiverIndex([drumragh], tuple(crop["origin"]))
        crossings = index.crossings((479, 223), (480, 224))
        self.assertEqual(len(crossings), 1)
        self.assertEqual(crossings[0][0], "drumragh")
        self.assertAlmostEqual(float(crossings[0][2]), 22.6, places=1)

    def test_route_uses_a_lazily_calculated_crossing_charge(self) -> None:
        land = [[True] * 5 for _ in range(3)]
        costs = [[1] * 5 for _ in range(3)]
        seen = []

        def charge(a: tuple[int, int], b: tuple[int, int]) -> int:
            seen.append((a, b))
            return 1_000_000_000 if {a, b} == {(1, 1), (2, 1)} else 0

        path = network.route(land, costs, [(0, 1), (4, 1)], crossing_fn=charge)
        self.assertTrue(seen)
        self.assertNotIn(((1, 1), (2, 1)), list(pairwise(path)))

    def test_crossing_charge_uses_width_and_mockup_weights(self) -> None:
        class Crossing:
            def crossings(
                self, start: tuple[int, int], end: tuple[int, int]
            ) -> list[tuple[str, Fraction, Fraction]]:
                return [("river", Fraction(1, 2), Fraction(20))]

        charge = network.crossing_cost(Crossing(), "2", "0.125")
        self.assertEqual(charge((0, 0), (1, 0)), 9_000_000_000_000)

    def test_seed_waypoints_remain_independent_of_later_hand_edits(self) -> None:
        resolved = [{"id": "road", "points": [(0, 0), (3, 0)], "joins": []}]
        hand_links = [{"id": "road"}]
        seed_links = {"road": {"pins": [[1, 1]]}}
        seed_document = {"approved_points": {"road": [[0, 0], [1, 1], [3, 0]]}}
        points = network.approved_seed_points(seed_document, hand_links, resolved, seed_links)
        baseline, _ = network.import_seed(
            resolved,
            {"road": [(0, 0), (1, 1), (2, 1), (3, 0)]},
            [[True] * 4 for _ in range(2)],
            approved_points=points,
        )
        plan = network.propose_courses(
            resolved, baseline, [[True] * 4 for _ in range(2)], [[1] * 4 for _ in range(2)]
        )
        self.assertIn("road", plan["candidates"])

    def test_seed_preserves_original_parent_after_the_hand_list_changes(self) -> None:
        current = [
            {
                "id": "child",
                "points": [(0, 0), (2, 0)],
                "joins": [("new", (2, 0))],
                "join_ends": [("to", "new", (2, 0))],
            }
        ]
        seed = {"approved_joins": {"child": [{"end": "to", "parent": "old", "cell": [1, 0]}]}}
        resolved = network.seed_resolution(seed, current, {"child": [(0, 0), (1, 0)]})
        self.assertEqual(resolved[0]["join_ends"], [("to", "old", (1, 0))])
        self.assertEqual(resolved[0]["points"], [(0, 0), (1, 0)])


class ReportTests(unittest.TestCase):
    def test_report_uses_stored_stretch_once_and_includes_twenty_metre_crossing(self) -> None:
        class Index:
            def crossings(
                self, start: tuple[int, int], end: tuple[int, int]
            ) -> list[tuple[str, Fraction, Fraction]]:
                return [
                    ("wide", Fraction(1, 2), Fraction(20)),
                    ("narrow", Fraction(1, 3), Fraction(199, 10)),
                ]

        graph = {
            "node": [
                {"id": 1, "kind": "place", "place": "a", "cell": [0, 0]},
                {"id": 2, "kind": "place", "place": "b", "cell": [1, 0]},
            ],
            "stretch": [
                {
                    "id": 1,
                    "from": 1,
                    "to": 2,
                    "cells": [[0, 0], [1, 0]],
                    "length_m": 500,
                    "category": "road",
                    "level": 1,
                    "tidal": False,
                    "crossings": [{"river": "wide", "width_tenths_m": 200, "kind": "ford"}],
                }
            ],
            "link": [
                {
                    "id": "a",
                    "from_node": 1,
                    "to_node": 2,
                    "stretches": [[1, "forward"]],
                    "record": "seed",
                },
                {
                    "id": "b",
                    "from_node": 2,
                    "to_node": 1,
                    "stretches": [[1, "backward"]],
                    "record": "seed",
                },
            ],
            "join": [],
            "road": [],
            "access": [],
        }
        links = [
            {"id": "a", "category": "road", "level": 1},
            {"id": "b", "category": "path", "level": 1},
        ]
        text = network.network_report(
            graph,
            links,
            [],
            Index(),
            (20000, 15000),
            proposed=True,
            crossing_entries=[{"river": "wide", "at": [1, 0], "kind": "ford", "note": "approved"}],
            crossing_hits={1: [{"point": (Fraction(1, 2), Fraction(0))}]},
        )
        self.assertIn("proposed", text.lower())
        self.assertEqual(text.count("wide,"), 1)
        self.assertNotIn("narrow", text)
        self.assertIn("2 links", text)
        self.assertIn("1 stretch", text)

    def test_starting_disagreement_is_read_from_stored_link_records(self) -> None:
        import json  # noqa: PLC0415  # The stored link record is an opaque JSON string.

        class Index:
            def crossings(
                self, start: tuple[int, int], end: tuple[int, int]
            ) -> list[tuple[str, Fraction, Fraction]]:
                return []

        graph = {
            "node": [
                {"id": 1, "kind": "place", "place": "a", "cell": [0, 0]},
                {"id": 2, "kind": "place", "place": "b", "cell": [1, 0]},
            ],
            "stretch": [
                {
                    "id": 1,
                    "from": 1,
                    "to": 2,
                    "cells": [[0, 0], [1, 0]],
                    "length_m": 500,
                    "category": "road",
                    "level": 1,
                    "tidal": False,
                }
            ],
            "link": [
                {
                    "id": "a",
                    "stretches": [[1, "forward"]],
                    "record": json.dumps({"starting_state": ["road", 1]}),
                },
                {
                    "id": "b",
                    "stretches": [[1, "backward"]],
                    "record": json.dumps({"starting_state": ["path", 1]}),
                },
            ],
            "join": [],
            "access": [],
        }
        edited_hand = [
            {"id": "a", "category": "road", "level": 1},
            {"id": "b", "category": "road", "level": 1},
        ]
        text = network.network_report(graph, edited_hand, [], Index(), (20000, 15000))
        self.assertIn("Starting-state disagreements: 1", text)

    def test_river_segment_seam_is_one_physical_crossing(self) -> None:
        class Index:
            def crossings(
                self, start: tuple[int, int], end: tuple[int, int]
            ) -> list[tuple[str, Fraction, Fraction]]:
                return [
                    ("river", Fraction(1, 2), Fraction(20)),
                    ("river", Fraction(1, 2), Fraction(21)),
                ]

        hits, touches = network.group_river_hits([(0, 0), (1, 0)], Index(), (20000, 15000))
        self.assertEqual(len(hits), 1)
        self.assertEqual(hits[0]["width"], 21)
        self.assertEqual(touches, [])

    def test_crossing_at_one_line_endpoint_without_shared_cell_is_reported(self) -> None:
        stretches = [
            {"id": 1, "tidal": False, "cells": [[0, 0], [2, 1]]},
            {"id": 2, "tidal": False, "cells": [[1, 0], [1, 1]]},
            {"id": 3, "tidal": False, "cells": [[2, 0], [2, 2]]},
        ]
        crossings = network.nonconnecting_crossings(stretches)
        pairs = {(a, b) for a, b, _, _ in crossings}
        self.assertIn((1, 2), pairs)
        self.assertIn((1, 3), pairs)


class AcceptanceTests(unittest.TestCase):
    def test_stale_or_blocked_proposal_leaves_all_state_untouched(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            baseline, road, pending, log, hand = [
                root / x
                for x in ("baseline.json", "roads.toml", "pending.json", "log.md", "hand.toml")
            ]
            baseline.write_text("old")
            hand.write_text("hand")
            log.write_text("history")
            files = {"baseline": baseline, "stored": road, "hand": hand}
            payload = {"complete": False, "inputs": network.snapshot(files)}
            pending.write_text(network.json_bytes(payload).decode())
            before = (baseline.read_bytes(), pending.read_bytes(), log.read_bytes())
            with self.assertRaisesRegex(ValueError, "blocked"):
                network.accept_pending(pending, files, root / "report.md", log, "owner record")
            self.assertEqual(
                (baseline.read_bytes(), pending.read_bytes(), log.read_bytes()), before
            )
            payload["complete"] = True
            pending.write_text(network.json_bytes(payload).decode())
            hand.write_text("changed")
            before = (baseline.read_bytes(), pending.read_bytes(), log.read_bytes())
            with self.assertRaisesRegex(ValueError, "changed"):
                network.accept_pending(pending, files, root / "report.md", log, "owner record")
            self.assertEqual(
                (baseline.read_bytes(), pending.read_bytes(), log.read_bytes()), before
            )
            self.assertFalse(road.exists())

    def test_complete_proposal_publishes_all_courses_and_records_acceptance(self) -> None:
        import json  # noqa: PLC0415  # Only the publication witness builds a pending JSON document.
        import tomllib  # noqa: PLC0415  # The witness reads the published TOML.

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            baseline, road, pending, log, hand = [
                root / x
                for x in ("baseline.json", "roads.toml", "pending.json", "log.md", "hand.toml")
            ]
            baseline.write_text("old")
            hand.write_text("hand")
            log.write_text("history")
            files = {"baseline": baseline, "stored": road, "hand": hand}
            graph = {
                "format": 1,
                "hand_list_sha256": "",
                "baseline_sha256": "",
                "next_node_id": 1,
                "next_stretch_id": 1,
                "node": [],
                "stretch": [],
                "link": [
                    {"id": "a", "from_node": 1, "to_node": 1, "stretches": [], "record": "{}"}
                ],
                "join": [],
                "road": [],
                "access": [],
            }
            proposal = {
                "complete": True,
                "inputs": network.snapshot(files),
                "baseline": {"links": {"a": {"course": [[0, 0]]}}},
                "candidates": {"a": [[0, 0]]},
                "graph": graph,
                "report": "# Proposed travel network\n",
            }
            proposal["pictures"] = {}
            proposal["seal"] = network.proposal_seal(proposal)
            log.write_text(f"history\nProposal seal: {proposal['seal']}\n")
            pending.write_bytes(network.json_bytes(proposal))
            network.accept_pending(pending, files, root / "report.md", log, "owner record")
            self.assertFalse(pending.exists())
            self.assertEqual(
                json.loads(baseline.read_bytes())["links"]["a"]["record"], "owner record"
            )
            parsed = tomllib.loads(road.read_text())
            self.assertEqual(
                parsed["baseline_sha256"], network.hashlib.sha256(baseline.read_bytes()).hexdigest()
            )
            self.assertIn("owner record", parsed["link"][0]["record"])
            self.assertIn("Accepted: owner record", log.read_text())

    def test_failed_publication_restores_all_previous_files(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            first, second, pending = root / "first", root / "second", root / "pending"
            first.write_bytes(b"old first")
            second.write_bytes(b"old second")
            pending.write_bytes(b"pending")
            original = Path.replace
            count = 0
            failure_at = 4

            def interrupted(path: Path, target: Path) -> Path:
                nonlocal count
                count += 1
                if count == failure_at:
                    raise OSError("injected write failure")
                return original(path, target)

            with (
                mock.patch.object(Path, "replace", interrupted),
                self.assertRaisesRegex(OSError, "injected"),
            ):
                network.commit_files({first: b"new first", second: b"new second", pending: None})
            self.assertEqual(first.read_bytes(), b"old first")
            self.assertEqual(second.read_bytes(), b"old second")
            self.assertEqual(pending.read_bytes(), b"pending")


class IrelandPreviewTests(unittest.TestCase):
    def test_first_preview_has_six_candidates_and_connected_land(self) -> None:
        import json  # noqa: PLC0415  # This witness reads the committed approved seed.

        root = Path(__file__).resolve().parents[1]
        map_dir = root / "assets/map/ireland"
        scenario = root / "assets/scenarios/ireland-768"
        context = network.load_context(map_dir, scenario)
        seed = json.loads((scenario / "network-seed.json").read_text())
        baseline = network.make_seed_baseline(context, seed)
        preview = network.plan_network(context, baseline, None, "a" * 64)
        self.assertTrue(preview["complete"])
        self.assertEqual(
            set(preview["candidates"]),
            {
                "dala-2",
                "path-iniscealtra",
                "path-ciarraige_seat",
                "path-tory",
                "path-taghmon",
                "path-ardmore",
                "path-connor",
            },
        )
        self.assertEqual(len(baseline["completions"]), 12)
        self.assertEqual(baseline["place_overrides"]["monaincha"]["to"], [419, 593])
        self.assertIn("drumragh, 22.6 m", preview["report"])

    def test_first_report_stays_identical_after_candidate_metadata_is_accepted(self) -> None:
        import json  # noqa: PLC0415  # The witness reads the seed but writes no stored network.

        root = Path(__file__).resolve().parents[1]
        map_dir, scenario = root / "assets/map/ireland", root / "assets/scenarios/ireland-768"
        context = network.load_context(map_dir, scenario)
        baseline = network.make_seed_baseline(
            context, json.loads((scenario / "network-seed.json").read_text())
        )
        preview = network.plan_network(context, baseline, None, "a" * 64)
        future = preview["baseline"]
        for name in preview["candidates"]:
            future["links"][name]["record"] = "fixture approval"
        rebuilt = network.plan_network(context, future, preview["graph"], "a" * 64)
        self.assertEqual(rebuilt["candidates"], {})
        self.assertEqual(
            preview["report"].replace("# Proposed travel network", "# Travel network", 1),
            rebuilt["report"],
        )
        self.assertIn("(superseded join)", rebuilt["report"])
