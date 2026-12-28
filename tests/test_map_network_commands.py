"""Contract tests for the travel network CLI commands."""

import tempfile
import tomllib
import unittest
from pathlib import Path

from map_network_fix import make_network_fixture, network


class CommandTests(unittest.TestCase):
    def make_fixture(self, root: Path) -> tuple[Path, Path]:
        return make_network_fixture(root)

    def test_first_empty_proposal_accept_unchanged_build_and_check(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            plan = network.build_network(map_dir, scenario, importing=True)
            self.assertTrue(plan["complete"])
            self.assertEqual(plan["candidates"], {})
            self.assertFalse((scenario / "roads.toml").exists())
            pending = scenario / "courses-pending.json"
            network.accept_pending(
                pending,
                network.input_files(map_dir, scenario, include_seed=True),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture approval",
            )
            self.assertTrue((scenario / "roads.toml").exists())
            before = (scenario / "roads.toml").read_bytes()
            log = (scenario / "network-changes.md").read_bytes()
            network.build_network(map_dir, scenario)
            self.assertEqual((scenario / "roads.toml").read_bytes(), before)
            self.assertEqual((scenario / "network-changes.md").read_bytes(), log)
            network.check_network(map_dir, scenario)
            roads = scenario / "roads.toml"
            graph = tomllib.loads(before.decode())
            self.assertEqual(graph["cell_side_mm"], network.cell_side_lengths_mm(14979, 3))
            for table in (
                graph["cell_side_mm"][:-1],
                [graph["cell_side_mm"][0] + 1, *graph["cell_side_mm"][1:]],
            ):
                changed = dict(graph, cell_side_mm=table)
                roads.write_text(network.dump_roads(changed))
                with self.assertRaisesRegex(ValueError, "cell_side_mm"):
                    network.check_network(map_dir, scenario)
            roads.write_bytes(before)

    def test_removing_highest_stretch_never_reuses_its_id(self) -> None:
        import tomllib  # noqa: PLC0415  # Inspect the stored IDs in the disposable fixture.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            network.build_network(map_dir, scenario, importing=True)
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario, include_seed=True),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture",
            )
            original = tomllib.loads((scenario / "roads.toml").read_text())
            old_id = max(s["id"] for s in original["stretch"])
            hand_path = scenario / "network.toml"
            original_hand = hand_path.read_text()
            hand_path.write_text(original_hand.split("[[link]]")[0])
            network.build_network(map_dir, scenario)
            network.check_network(map_dir, scenario)
            hand_path.write_text(original_hand.replace('id = "road"', 'id = "new-road"'))
            plan = network.build_network(map_dir, scenario)
            self.assertIn("new-road", plan["candidates"])
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture new",
            )
            updated = tomllib.loads((scenario / "roads.toml").read_text())
            self.assertGreater(min(s["id"] for s in updated["stretch"]), old_id)
            network.check_network(map_dir, scenario)

    def test_hand_list_rejects_invalid_references_and_keys_with_context(self) -> None:
        land = [[True, False, True], [True, True, True]]
        locations = {"a": (0, 0), "b": (2, 0)}
        link = {"id": "route", "from": "a", "to": "b", "category": "road", "level": 1}
        cases = [
            ({"link": [link, link]}, "link route: repeated"),
            ({"link": [{**link, "from": "missing"}]}, "link route: unknown place"),
            ({"link": [{**link, "road": "missing"}]}, "link route: unknown road"),
            ({"link": [{**link, "category": "boat"}]}, "link route: unknown category"),
            (
                {"link": [{**link, "to": {"parent": "later", "cell": [0, 0]}}]},
                "link route: unknown or later parent",
            ),
            ({"link": [{**link, "via": ["missing"]}]}, "link route: unknown place"),
            ({"access": [{"place": "a", "quality": "boat"}]}, "access a: unknown quality"),
            ({"landing": [{"place": "a", "cell": [0, 0]}]}, "landing a: repeated or no access"),
            ({"road": [{"id": "r", "name": "R"}, {"id": "r", "name": "R"}]}, "road r: repeated"),
        ]
        for document, message in cases:
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                network.validate_hand_list(document, locations, land)

    def test_tampered_pending_proposal_is_refused_without_publication(self) -> None:
        import json  # noqa: PLC0415  # This witness mutates a pending JSON document.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            network.build_network(map_dir, scenario, importing=True)
            pending = scenario / "courses-pending.json"
            proposal = json.loads(pending.read_text())
            proposal["graph"]["node"][0]["cell"] = [99, 99]
            pending.write_bytes(network.json_bytes(proposal))
            with self.assertRaisesRegex(ValueError, "seal"):
                network.accept_pending(
                    pending,
                    network.input_files(map_dir, scenario, include_seed=True),
                    scenario / "network-report.md",
                    scenario / "network-changes.md",
                    "fixture",
                )
            self.assertFalse((scenario / "roads.toml").exists())

    def test_blocked_first_import_recovers_after_person_moves_join(self) -> None:
        import json  # noqa: PLC0415  # This fixture amends the seed JSON.
        import math  # noqa: PLC0415  # Project fixture cell centres to scenario coordinates.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            radius = 6_378_137.0
            half = math.pi * radius

            def position(x: int, y: int) -> tuple[float, float]:
                lon = math.degrees(((22436 + x + 0.5) * 839 - half) / radius)
                lat = math.degrees(
                    2 * math.atan(math.exp((half - (14979 + y + 0.5) * 839) / radius)) - math.pi / 2
                )
                return lat, lon

            c = position(3, 1)
            with (scenario / "locations.toml").open("a") as stream:
                stream.write(f'\n[[location]]\nid = "c"\nlat = {c[0]}\nlon = {c[1]}\n')
            lat, lon = position(0, 2)
            hand = scenario / "network.toml"
            text = hand.read_text().replace(
                'to = "b"', f'to = "b"\nvia = [{{ lat = {lat}, lon = {lon}, note = "move road" }}]'
            )
            text += '\n[[link]]\nid = "child"\nfrom = "c"\nto = { parent = "road", cell = [1, 0] }\ncategory = "path"\nlevel = 1\n'
            hand.write_text(text)
            seed_path = scenario / "network-seed.json"
            seed = json.loads(seed_path.read_text())
            seed["links"].append({"id": "child", "cells": [[3, 1], [1, 0]], "pins": []})
            seed["approved_points"]["child"] = [[3, 1], [1, 0]]
            seed["approved_joins"]["child"] = [{"end": "to", "parent": "road", "cell": [1, 0]}]
            seed_path.write_text(json.dumps(seed))
            first = network.build_network(map_dir, scenario, importing=True)
            self.assertFalse(first["complete"])
            self.assertIn("child", first["blocked"])
            parent = first["candidates"]["road"]
            pending = scenario / "courses-pending.json"
            with self.assertRaisesRegex(ValueError, "blocked"):
                network.accept_pending(
                    pending,
                    network.input_files(map_dir, scenario, include_seed=True),
                    scenario / "network-report.md",
                    scenario / "network-changes.md",
                    "fixture",
                )
            repeated = network.build_network(map_dir, scenario)
            self.assertFalse(repeated["complete"])
            self.assertEqual(repeated["candidates"]["road"], parent)
            self.assertIn("child", repeated["blocked"])
            selected = parent[len(parent) // 2]
            hand.write_text(
                hand.read_text().replace("cell = [1, 0]", f"cell = [{selected[0]}, {selected[1]}]")
            )
            second = network.build_network(map_dir, scenario)
            self.assertTrue(second["complete"])
            self.assertEqual(second["candidates"]["road"], parent)
            self.assertIn("child", second["candidates"])
            self.assertFalse((scenario / "network-report.md").exists())
            network.accept_pending(
                pending,
                network.input_files(map_dir, scenario),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture",
            )
            network.build_network(map_dir, scenario)
            network.check_network(map_dir, scenario)

    def test_seeded_invalid_diagonal_is_retained_for_a_replacement(self) -> None:
        land = [[True, False], [True, True]]
        links = [{"id": "road", "points": [(0, 0), (1, 1)], "joins": []}]
        baseline, _ = network.import_seed(links, {"road": [(0, 0), (1, 1)]}, land)
        proposal = network.propose_courses(links, baseline, land, [[1, 1], [1, 1]])
        self.assertEqual(baseline["road"]["course"], [(0, 0), (1, 1)])
        self.assertEqual(proposal["candidates"]["road"], [(0, 0), (0, 1), (1, 1)])

    def test_check_rejects_stored_length_counter_and_hand_edits(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            network.build_network(map_dir, scenario, importing=True)
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario, include_seed=True),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture",
            )
            road = scenario / "roads.toml"
            original = road.read_text()
            hand = scenario / "network.toml"
            hand_original = hand.read_text()
            import re  # noqa: PLC0415  # Change just the selected serialized numeric field.

            for field in ("length_m", "next_stretch_id"):
                with self.subTest(field=field):
                    road.write_text(
                        re.sub(rf"(?m)^{field} = \d+", f"{field} = 0", original, count=1)
                    )
                    with self.assertRaises(ValueError):
                        network.check_network(map_dir, scenario)
                    road.write_text(original)
            hand.write_text(hand_original.replace("level = 1", "level = 2"))
            with self.assertRaises(ValueError):
                network.check_network(map_dir, scenario)
            hand.write_text(hand_original)
            network.check_network(map_dir, scenario)

    def test_every_first_proposal_input_is_bound_before_acceptance(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            network.build_network(map_dir, scenario, importing=True)
            files = network.input_files(map_dir, scenario, include_seed=True)
            pending, log = scenario / "courses-pending.json", scenario / "network-changes.md"
            for name, path in files.items():
                with self.subTest(input=name):
                    original = path.read_bytes() if path.exists() else None
                    original_baseline, original_pending, original_log = (
                        files["baseline"].read_bytes(),
                        pending.read_bytes(),
                        log.read_bytes(),
                    )
                    path.write_bytes((original or b"") + b"changed")
                    with self.assertRaisesRegex(ValueError, "changed"):
                        network.accept_pending(
                            pending, files, scenario / "network-report.md", log, "fixture"
                        )
                    self.assertEqual(pending.read_bytes(), original_pending)
                    self.assertEqual(log.read_bytes(), original_log)
                    if name != "baseline":
                        self.assertEqual(files["baseline"].read_bytes(), original_baseline)
                    if original is None:
                        path.unlink()
                    else:
                        path.write_bytes(original)

    def test_report_command_reads_the_stored_report(self) -> None:
        import contextlib  # noqa: PLC0415  # Capture command output in this witness.
        import io  # noqa: PLC0415  # The output is kept in memory.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                self.assertEqual(
                    network.main(
                        ["--map-dir", str(map_dir), "--scenario", str(scenario), "report"]
                    ),
                    1,
                )
            network.build_network(map_dir, scenario, importing=True)
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario, include_seed=True),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture",
            )
            with contextlib.redirect_stdout(output):
                self.assertEqual(
                    network.main(
                        ["--map-dir", str(map_dir), "--scenario", str(scenario), "report"]
                    ),
                    0,
                )
            self.assertIn("# Travel network", output.getvalue())

    def test_cost_change_is_passive_until_explicit_recalculation(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            network.build_network(map_dir, scenario, importing=True)
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario, include_seed=True),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture",
            )
            hand = scenario / "network.toml"
            hand.write_text(hand.read_text().replace("pasture = 1.0", "pasture = 1.5"))
            history = (scenario / "network-changes.md").read_bytes()
            plan = network.build_network(map_dir, scenario)
            self.assertEqual(plan["candidates"], {})
            self.assertEqual((scenario / "network-changes.md").read_bytes(), history)
            plan = network.build_network(map_dir, scenario, recalculate=frozenset({"road"}))
            self.assertEqual(set(plan["candidates"]), {"road"})
            self.assertIn("recalculation requested", plan["reasons"]["road"])
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture recalc",
            )
            network.build_network(map_dir, scenario)
            network.check_network(map_dir, scenario)

    def test_changed_preview_picture_is_refused(self) -> None:
        import json  # noqa: PLC0415  # Read the generated preview's picture inventory.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            network.build_network(map_dir, scenario, importing=True)
            pending = scenario / "courses-pending.json"
            proposal = json.loads(pending.read_text())
            picture = scenario / next(iter(proposal["pictures"]))
            picture.write_bytes(picture.read_bytes() + b"changed")
            with self.assertRaisesRegex(ValueError, "picture changed"):
                network.accept_pending(
                    pending,
                    network.input_files(map_dir, scenario, include_seed=True),
                    scenario / "network-report.md",
                    scenario / "network-changes.md",
                    "fixture",
                )
            self.assertFalse((scenario / "roads.toml").exists())

    def test_check_rejects_a_different_legal_stored_line(self) -> None:
        import re  # noqa: PLC0415  # Edit only the disposable stored graph's line and length.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            network.build_network(map_dir, scenario, importing=True)
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario, include_seed=True),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture",
            )
            road = scenario / "roads.toml"
            original = road.read_text()
            replacement = "cells = [[0, 0], [1, 1], [2, 1], [3, 0]]"
            changed = re.sub(r"(?m)^cells = .*", replacement, original, count=1)
            length = network.ground_length([(0, 0), (1, 1), (2, 1), (3, 0)], (22436, 14979))
            changed = re.sub(r"(?m)^length_m = \d+", f"length_m = {length}", changed, count=1)
            self.assertNotEqual(changed, original)
            road.write_text(changed)
            with self.assertRaisesRegex(ValueError, "stored network link road"):
                network.check_network(map_dir, scenario)

    def test_impossible_course_refuses_without_writing_any_output(self) -> None:
        from PIL import Image  # noqa: PLC0415  # Paint the disposable map's impassable barrier.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            with (map_dir / "terrain.toml").open("a") as stream:
                stream.write('\n[[terrain]]\nname = "lake"\nkind = "lake"\nkey = "040506"\n')
            terrain_path = map_dir / "terrain.png"
            image = Image.open(terrain_path).convert("RGB")
            for row in range(3):
                image.putpixel((1, row), (4, 5, 6))
            image.save(terrain_path)
            with self.assertRaisesRegex(ValueError, "link road: no course"):
                network.build_network(map_dir, scenario, importing=True)
            for name in (
                "courses-approved.json",
                "courses-pending.json",
                "roads.toml",
                "network-changes.md",
                "network-report.md",
            ):
                self.assertFalse((scenario / name).exists())

    def test_two_recalculated_links_are_accepted_together(self) -> None:
        import json  # noqa: PLC0415  # Add a second seed link to the disposable fixture.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            hand = scenario / "network.toml"
            with hand.open("a") as stream:
                stream.write(
                    '\n[[link]]\nid = "back"\nfrom = "b"\nto = "a"\ncategory = "path"\nlevel = 1\n'
                )
            seed = scenario / "network-seed.json"
            document = json.loads(seed.read_text())
            document["links"].append(
                {"id": "back", "cells": [[3, 0], [2, 0], [1, 0], [0, 0]], "pins": []}
            )
            document["approved_points"]["back"] = [[3, 0], [0, 0]]
            document["approved_joins"]["back"] = []
            seed.write_text(json.dumps(document))
            network.build_network(map_dir, scenario, importing=True)
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario, include_seed=True),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture",
            )
            plan = network.build_network(map_dir, scenario, recalculate=frozenset({"road", "back"}))
            self.assertEqual(set(plan["candidates"]), {"road", "back"})
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "both",
            )
            accepted = json.loads((scenario / "courses-approved.json").read_text())["links"]
            self.assertEqual(accepted["road"]["record"], "both")
            self.assertEqual(accepted["back"]["record"], "both")
            network.check_network(map_dir, scenario)

    def test_map_change_outside_and_under_a_course_is_incremental(self) -> None:
        from PIL import Image  # noqa: PLC0415  # Paint the disposable fixture's terrain.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            with (map_dir / "terrain.toml").open("a") as stream:
                stream.write('\n[[terrain]]\nname = "lake"\nkind = "lake"\nkey = "040506"\n')
            network.build_network(map_dir, scenario, importing=True)
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario, include_seed=True),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture",
            )
            terrain_path = map_dir / "terrain.png"
            image = Image.open(terrain_path).convert("RGB")
            image.putpixel((3, 2), (4, 5, 6))
            image.save(terrain_path)
            self.assertEqual(network.build_network(map_dir, scenario)["candidates"], {})
            image.putpixel((1, 0), (4, 5, 6))
            image.save(terrain_path)
            plan = network.build_network(map_dir, scenario)
            self.assertEqual(set(plan["candidates"]), {"road"})
            self.assertNotIn((1, 0), plan["candidates"]["road"])
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture reroute",
            )
            network.build_network(map_dir, scenario)
            network.check_network(map_dir, scenario)

    def test_flooded_diagonal_support_is_replaced_then_check_passes(self) -> None:
        import json  # noqa: PLC0415  # Set a diagonal approved seed in the disposable fixture.

        from PIL import Image  # noqa: PLC0415  # Flood one support cell after approval.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            with (map_dir / "terrain.toml").open("a") as stream:
                stream.write('\n[[terrain]]\nname = "lake"\nkind = "lake"\nkey = "040506"\n')
            seed = scenario / "network-seed.json"
            data = json.loads(seed.read_text())
            data["links"][0]["cells"] = [[0, 0], [1, 1], [2, 1], [3, 0]]
            seed.write_text(json.dumps(data))
            network.build_network(map_dir, scenario, importing=True)
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario, include_seed=True),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture",
            )
            terrain_path = map_dir / "terrain.png"
            image = Image.open(terrain_path).convert("RGB")
            image.putpixel((1, 0), (4, 5, 6))
            image.save(terrain_path)
            plan = network.build_network(map_dir, scenario)
            self.assertIn("road", plan["candidates"])
            self.assertTrue(
                network.legal_course(
                    network.read_rasters(map_dir)["land"], plan["candidates"]["road"]
                )
            )
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture reroute",
            )
            network.build_network(map_dir, scenario)
            network.check_network(map_dir, scenario)

    def test_first_proposal_keeps_one_step_completion_with_no_reroute(self) -> None:
        import json  # noqa: PLC0415  # Add a seed child to the disposable fixture.
        import math  # noqa: PLC0415  # Project the child's cell centre.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            radius = 6_378_137.0
            half = math.pi * radius
            lon = math.degrees(((22436 + 3.5) * 839 - half) / radius)
            lat = math.degrees(
                2 * math.atan(math.exp((half - (14979 + 1.5) * 839) / radius)) - math.pi / 2
            )
            with (scenario / "locations.toml").open("a") as stream:
                stream.write(f'\n[[location]]\nid = "c"\nlat = {lat}\nlon = {lon}\n')
            with (scenario / "network.toml").open("a") as stream:
                stream.write(
                    '\n[[link]]\nid = "child"\nfrom = "c"\nto = { parent = "road", cell = [2, 1] }\ncategory = "path"\nlevel = 1\n'
                )
            seed_path = scenario / "network-seed.json"
            seed = json.loads(seed_path.read_text())
            seed["links"][0]["cells"] = [[0, 0], [1, 0], [2, 1], [3, 0]]
            seed["links"].append({"id": "child", "cells": [[3, 1], [2, 0]], "pins": []})
            seed["approved_points"]["child"] = [[3, 1], [2, 1]]
            seed["approved_joins"]["child"] = [{"end": "to", "parent": "road", "cell": [2, 1]}]
            seed_path.write_text(json.dumps(seed))
            plan = network.build_network(map_dir, scenario, importing=True)
            self.assertTrue(plan["complete"])
            self.assertEqual(plan["candidates"], {})
            self.assertIn("child: [2, 0] to [2, 1]", plan["report"])
            self.assertFalse((scenario / "roads.toml").exists())
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario, include_seed=True),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture",
            )
            network.build_network(map_dir, scenario)
            network.check_network(map_dir, scenario)

    def test_new_link_can_be_proposed_during_first_import(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            with (scenario / "network.toml").open("a") as stream:
                stream.write(
                    '\n[[link]]\nid = "new"\nfrom = "b"\nto = "a"\ncategory = "path"\nlevel = 1\n'
                )
            plan = network.build_network(map_dir, scenario, importing=True)
            self.assertTrue(plan["complete"])
            self.assertEqual(set(plan["candidates"]), {"new"})
            self.assertFalse((scenario / "roads.toml").exists())

    def test_cli_recalculate_all_requires_explicit_recalculation(self) -> None:
        import contextlib  # noqa: PLC0415  # Capture the expected proposal and refusal messages.
        import io  # noqa: PLC0415  # Keep command messages in memory.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            network.build_network(map_dir, scenario, importing=True)
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario, include_seed=True),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture",
            )
            prefix = ["--map-dir", str(map_dir), "--scenario", str(scenario)]
            with contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(network.main([*prefix, "build", "--all"]), 1)
                self.assertFalse((scenario / "courses-pending.json").exists())
                self.assertEqual(network.main([*prefix, "build", "--recalculate", "--all"]), 1)
            self.assertTrue((scenario / "courses-pending.json").exists())

    def test_level_change_keeps_course_and_stretch_id(self) -> None:
        import json  # noqa: PLC0415  # Compare the baseline before and after a state-only edit.
        import tomllib  # noqa: PLC0415  # Read the stored stretch IDs and levels.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            network.build_network(map_dir, scenario, importing=True)
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario, include_seed=True),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture",
            )
            before = tomllib.loads((scenario / "roads.toml").read_text())
            baseline = json.loads((scenario / "courses-approved.json").read_text())
            hand = scenario / "network.toml"
            hand.write_text(hand.read_text().replace("level = 1", "level = 2"))
            plan = network.build_network(map_dir, scenario)
            after = tomllib.loads((scenario / "roads.toml").read_text())
            self.assertEqual(plan["candidates"], {})
            self.assertEqual(json.loads((scenario / "courses-approved.json").read_text()), baseline)
            self.assertEqual(
                [s["id"] for s in before["stretch"]], [s["id"] for s in after["stretch"]]
            )
            self.assertEqual({s["level"] for s in after["stretch"]}, {2})
            network.check_network(map_dir, scenario)

    def test_water_overlay_is_not_an_input_to_preview_or_acceptance(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_fixture(Path(directory))
            network.build_network(map_dir, scenario, importing=True)
            (map_dir / "water.png").write_bytes(b"irrelevant overlay")
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario, include_seed=True),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture",
            )
            network.check_network(map_dir, scenario)
