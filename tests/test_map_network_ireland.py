"""Contract tests for Ireland stored network, fertility courses, shared fixtures and overrides."""

import json
import tempfile
import unittest
from collections import defaultdict
from collections.abc import Sequence
from itertools import pairwise
from pathlib import Path
from typing import Any, ClassVar

from map_network_fix import network


class FertilityKeepsCourseTests(unittest.TestCase):
    """CK-420: a change of fertility alone leaves an approved course as it was approved (owner decision r131)."""

    WIDTH = 5
    HEIGHT = 5
    # Row 1 and row 4 are fertile (cheap) at first, so the approved courses run straight along them.
    BEFORE = (0, 250, 0, 0, 250)
    # Then rows 0 and 3 are fertile instead: a course drawn fresh would swing to them.
    AFTER = (250, 0, 0, 250, 0)

    def fertility_png(self, map_dir: Path, rows: Sequence[int]) -> None:
        from PIL import Image  # noqa: PLC0415  # PNGs are needed only by this fixture.

        image = Image.new("L", (self.WIDTH, self.HEIGHT))
        for y, value in enumerate(rows):
            for x in range(self.WIDTH):
                image.putpixel((x, y), value)
        image.save(map_dir / "fertility.png")

    def make_world(self, root: Path, *, via: str = "") -> tuple[Path, Path]:
        """Two links, `road` along row 1 and `other` along row 4, approved and stored with the fertility of BEFORE."""
        import math  # noqa: PLC0415  # The fixture projects cell centres to scenario coordinates.

        from PIL import Image  # noqa: PLC0415  # PNGs are needed only by this fixture.

        map_dir, scenario = root / "map", root / "scenario"
        map_dir.mkdir()
        scenario.mkdir()
        origin = (22436, 14979)
        (map_dir / "map.toml").write_text(
            f"[crop]\norigin = [22436, 14979]\nwidth = {self.WIDTH}\nheight = {self.HEIGHT}\n"
        )
        (map_dir / "terrain.toml").write_text(
            '[[terrain]]\nname = "pasture"\nkind = "land"\nkey = "010203"\n'
        )
        size = (self.WIDTH, self.HEIGHT)
        Image.new("RGB", size, (1, 2, 3)).save(map_dir / "terrain.png")
        Image.new("I;16", size, 11000).save(map_dir / "elevation.png")
        self.fertility_png(map_dir, self.BEFORE)
        (map_dir / "rivers.toml").write_text("stretch = []\n")
        radius = 6_378_137.0
        half_world = math.pi * radius

        def position(x: int, y: int) -> tuple[float, float]:
            lon = math.degrees(((origin[0] + x + 0.5) * 839 - half_world) / radius)
            lat = math.degrees(
                2 * math.atan(math.exp((half_world - (origin[1] + y + 0.5) * 839) / radius))
                - math.pi / 2
            )
            return lat, lon

        places = {"a": (0, 1), "b": (4, 1), "c": (0, 4), "d": (4, 4)}
        (scenario / "locations.toml").write_text(
            "".join(
                f'[[location]]\nid = "{name}"\nlat = {position(*cell)[0]}\nlon = {position(*cell)[1]}\n\n'
                for name, cell in places.items()
            )
        )
        (scenario / "network.toml").write_text(
            "[costs]\nterrain = { pasture = 1.0 }\nslope = 10.0\nfertile = 0.5\ncrossing_base = 2.0\n"
            'crossing_per_m = 0.125\nreuse = 0.6\n\n[[link]]\nid = "road"\nfrom = "a"\nto = "b"\n'
            f'category = "road"\nlevel = 1\n{via}\n[[link]]\nid = "other"\nfrom = "c"\nto = "d"\n'
            'category = "road"\nlevel = 1\n'
        )

        def row(y: int) -> list[list[int]]:
            return [[x, y] for x in range(self.WIDTH)]

        (scenario / "network-seed.json").write_text(
            json.dumps(
                {
                    "links": [
                        {"id": "road", "cells": row(1), "pins": []},
                        {"id": "other", "cells": row(4), "pins": []},
                    ],
                    "approved_points": {
                        "road": [[0, 1], [4, 1]],
                        "other": [[0, 4], [4, 4]],
                    },
                    "approved_joins": {"road": [], "other": []},
                }
            )
        )
        network.build_network(map_dir, scenario, importing=True)
        self.accept(map_dir, scenario, importing=True)
        return map_dir, scenario

    def accept(self, map_dir: Path, scenario: Path, *, importing: bool = False) -> None:
        network.accept_pending(
            scenario / "courses-pending.json",
            network.input_files(map_dir, scenario, include_seed=importing),
            scenario / "network-report.md",
            scenario / "network-changes.md",
            "fixture approval",
        )

    def files(self, scenario: Path) -> dict[str, bytes]:
        return {
            str(path.relative_to(scenario)): path.read_bytes()
            for path in sorted(scenario.rglob("*"))
            if path.is_file()
        }

    def run_main(self, map_dir: Path, scenario: Path, *arguments: str) -> tuple[int, str]:
        import contextlib  # noqa: PLC0415  # Capture the command's one line of output.
        import io  # noqa: PLC0415  # Capture the command's one line of output.

        out = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
            code = network.main(
                ["--map-dir", str(map_dir), "--scenario", str(scenario), *arguments]
            )
        return code, out.getvalue()

    def baseline_course(self, scenario: Path, link: str) -> list[list[int]]:
        document = json.loads((scenario / "courses-approved.json").read_bytes())
        return list(document["links"][link]["course"])

    def test_a_mark_ignores_fertility_and_keeps_terrain_elevation_and_land(self) -> None:
        def layers(**changes: Any) -> dict[str, Any]:  # noqa: ANN401  # One layer is replaced per case.
            def grid(value: object) -> list[list[Any]]:
                return [[value] * 4 for _ in range(3)]

            base = {
                "terrain": grid(1),
                "land": grid(True),
                "elevation": grid(0),
                "fertility": grid(10),
            }
            return {**base, **changes}

        index = network.RiverIndex([], (22436, 14979))
        course = [(0, 1), (1, 1), (2, 1)]
        original = network.course_ground_mark(course, layers(), index)
        fertile = [[10, 10, 10, 10], [10, 250, 0, 10], [10, 10, 10, 10]]
        self.assertEqual(
            original, network.course_ground_mark(course, layers(fertility=fertile), index)
        )
        under = [[1, 1, 1, 1], [1, 1, 1, 1], [1, 1, 1, 1]]
        under[1][1] = 2
        elevated = [[0] * 4 for _ in range(3)]
        elevated[1][2] = 5
        wet = [[True] * 4 for _ in range(3)]
        wet[1][0] = False
        for name, changed in (("terrain", under), ("elevation", elevated), ("land", wet)):
            with self.subTest(layer=name):
                self.assertNotEqual(
                    original, network.course_ground_mark(course, layers(**{name: changed}), index)
                )

    def test_one_changed_fertility_cell_or_all_of_them_asks_for_nothing(self) -> None:
        for rows in (None, self.AFTER):
            with (
                self.subTest(whole_map=rows is not None),
                tempfile.TemporaryDirectory() as directory,
            ):
                map_dir, scenario = self.make_world(Path(directory))
                before = self.files(scenario)
                if rows is None:
                    from PIL import Image  # noqa: PLC0415  # One cell of the PNG is changed.

                    with Image.open(map_dir / "fertility.png") as image:
                        edited = image.copy()
                    edited.putpixel((2, 1), 7)
                    edited.save(map_dir / "fertility.png")
                else:
                    self.fertility_png(map_dir, rows)
                self.assertEqual(
                    self.run_main(map_dir, scenario, "build"), (0, "network is up to date\n")
                )
                self.assertEqual(self.files(scenario), before)
                self.assertFalse((scenario / "courses-pending.json").exists())
                network.check_network(map_dir, scenario)

    def test_a_fresh_course_uses_the_new_fertility_only_when_asked(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_world(Path(directory))
            approved = self.baseline_course(scenario, "road")
            other = self.baseline_course(scenario, "other")
            self.assertEqual({y for _, y in approved}, {1})
            self.fertility_png(map_dir, self.AFTER)
            before = self.files(scenario)
            self.assertEqual(self.run_main(map_dir, scenario, "build")[0], 0)
            self.assertEqual(self.files(scenario), before)
            # Asked for, the link is calculated with the fertility of the day; a link not named keeps its line.
            plan = network.build_network(map_dir, scenario, recalculate=frozenset({"road"}))
            self.assertEqual(set(plan["candidates"]), {"road"})
            proposed = [list(cell) for cell in plan["candidates"]["road"]]
            self.assertIn(0, {y for _, y in proposed})
            self.assertNotEqual(proposed, approved)
            self.accept(map_dir, scenario)
            self.assertEqual(self.baseline_course(scenario, "road"), proposed)
            self.assertEqual(self.baseline_course(scenario, "other"), other)
            network.check_network(map_dir, scenario)

    def test_a_new_pin_draws_the_course_with_the_new_fertility(self) -> None:
        import math  # noqa: PLC0415  # The pin is given as a latitude and longitude.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_world(Path(directory))
            self.fertility_png(map_dir, self.AFTER)
            radius = 6_378_137.0
            half_world = math.pi * radius
            lon = math.degrees(((22436 + 2 + 0.5) * 839 - half_world) / radius)
            lat = math.degrees(
                2 * math.atan(math.exp((half_world - (14979 + 0 + 0.5) * 839) / radius))
                - math.pi / 2
            )
            hand = (scenario / "network.toml").read_text()
            pinned = hand.replace(
                'to = "b"\n',
                f'to = "b"\nvia = [{{ lat = {lat}, lon = {lon}, note = "a ford" }}]\n',
                1,
            )
            self.assertNotEqual(hand, pinned)
            (scenario / "network.toml").write_text(pinned)
            plan = network.build_network(map_dir, scenario)
            self.assertEqual(set(plan["candidates"]), {"road"})
            proposed = [tuple(cell) for cell in plan["candidates"]["road"]]
            self.assertIn((2, 0), proposed)
            self.assertEqual({y for x, y in proposed if x in (1, 2, 3)}, {0})

    def test_a_proposal_depends_on_the_fertility_it_was_made_with(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_world(Path(directory))
            self.fertility_png(map_dir, self.AFTER)
            network.build_network(map_dir, scenario, recalculate=frozenset({"road"}))
            self.fertility_png(map_dir, self.BEFORE)
            before = self.files(scenario)
            with self.assertRaisesRegex(ValueError, "proposal inputs changed; build again"):
                self.accept(map_dir, scenario)
            self.assertEqual(self.files(scenario), before)

    def test_ground_that_changed_still_asks_for_a_new_course(self) -> None:
        from PIL import Image  # noqa: PLC0415  # One cell of the elevation PNG is changed.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.make_world(Path(directory))
            with Image.open(map_dir / "elevation.png") as image:
                edited = image.copy()
            edited.putpixel((2, 1), 11300)
            edited.save(map_dir / "elevation.png")
            plan = network.build_network(map_dir, scenario)
            self.assertEqual(set(plan["candidates"]), {"road"})

    def test_ireland_passes_check_with_the_restamped_marks(self) -> None:
        root = Path(__file__).resolve().parents[1]
        network.check_network(root / "assets/map/ireland", root / "assets/scenarios/ireland-768")


class SharedFixtureTests(unittest.TestCase):
    def test_import_unchanged_join_and_repeated_build_do_not_duplicate_history(self) -> None:
        import shutil  # noqa: PLC0415  # Work on the shared fixture without changing it.

        fixture = Path(__file__).resolve().parents[1] / "crates/map/tests/network"
        with tempfile.TemporaryDirectory() as directory:
            copy = Path(directory) / "fixture"
            shutil.copytree(fixture / "map", copy / "map")
            shutil.copytree(fixture / "scenarios", copy / "scenarios")
            map_dir, scenario = copy / "map/fixture", copy / "scenarios/fixture"
            (scenario / "roads.toml").unlink()
            (scenario / "courses-approved.json").unlink()
            plan = network.build_network(
                map_dir, scenario, importing=True, recalculate=frozenset({"child"})
            )
            self.assertIn("child", plan["candidates"])
            self.assertNotIn("  - Joins:", (scenario / "network-changes.md").read_text())
            network.build_network(map_dir, scenario, recalculate=frozenset({"child"}))
            log = scenario / "network-changes.md"
            before = log.read_bytes()
            pending = (scenario / "courses-pending.json").read_bytes()
            pictures = {p: p.read_bytes() for p in (scenario / "network-pictures").rglob("*.png")}
            network.build_network(map_dir, scenario, recalculate=frozenset({"child"}))
            self.assertEqual(log.read_bytes(), before)
            self.assertEqual((scenario / "courses-pending.json").read_bytes(), pending)
            self.assertEqual({p: p.read_bytes() for p in pictures}, pictures)

    def test_tool_rebuilds_shared_fixture_byte_for_byte(self) -> None:
        import shutil  # noqa: PLC0415  # The fixture is copied so its committed files stay untouched.
        import tomllib  # noqa: PLC0415  # Check the contract consumed by the Rust slice.

        fixture = Path(__file__).resolve().parents[1] / "crates/map/tests/network"
        with tempfile.TemporaryDirectory() as directory:
            copy = Path(directory) / "fixture"
            shutil.copytree(fixture / "map", copy / "map")
            shutil.copytree(fixture / "scenarios", copy / "scenarios")
            map_dir, scenario = copy / "map/fixture", copy / "scenarios/fixture"
            expected = (scenario / "roads.toml").read_bytes()
            parsed = tomllib.loads(expected.decode())
            self.assertEqual(len(parsed["road"][0]["links"]), 2)
            self.assertTrue(
                any(
                    stretch["tidal"] and len(stretch["cells"]) == 1 for stretch in parsed["stretch"]
                )
            )
            links = {link["id"]: link for link in parsed["link"]}
            singleton = links["singleton"]
            forward = links["parent"]["stretches"]
            backward = links["reverse"]["stretches"]
            self.assertEqual(
                [part[0] for part in forward], [part[0] for part in reversed(backward)]
            )
            self.assertTrue(
                all(a[1] != b[1] for a, b in zip(forward, reversed(backward), strict=True))
            )
            join = next(item for item in parsed["join"] if item["link"] == "singleton")
            self.assertEqual(
                join["along_m"], network.ground_length([(1, 3), (2, 3), (3, 3)], (22436, 14979))
            )
            nodes = {
                (node.get("place"), node["kind"]): node
                for node in parsed["node"]
                if "place" in node
            }
            self.assertEqual(nodes[("shore", "place")]["cell"], nodes[("shore", "landing")]["cell"])
            self.assertNotEqual(
                nodes[("isle", "place")]["cell"], nodes[("isle", "landing")]["cell"]
            )
            self.assertEqual(singleton["from_node"], singleton["to_node"])
            self.assertEqual(singleton["stretches"], [])
            self.assertTrue(
                any(stretch["cells"] == [[1, 5], [3, 6]] for stretch in parsed["stretch"])
            )
            (scenario / "roads.toml").unlink()
            proposal = network.build_network(map_dir, scenario)
            self.assertTrue(proposal["complete"])
            self.assertEqual(proposal["candidates"], {})
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture",
            )
            self.assertEqual((scenario / "roads.toml").read_bytes(), expected)
            network.check_network(map_dir, scenario)

    def test_check_rejects_corrupt_join_distance(self) -> None:
        import re  # noqa: PLC0415  # Mutate a copied fixture's stored join distance.
        import shutil  # noqa: PLC0415  # Preserve the shared fixture.

        fixture = Path(__file__).resolve().parents[1] / "crates/map/tests/network"
        with tempfile.TemporaryDirectory() as directory:
            copy = Path(directory) / "fixture"
            shutil.copytree(fixture / "map", copy / "map")
            shutil.copytree(fixture / "scenarios", copy / "scenarios")
            map_dir, scenario = copy / "map/fixture", copy / "scenarios/fixture"
            roads = scenario / "roads.toml"
            original = roads.read_text()
            roads.write_text(re.sub(r"(?m)^along_m = \d+", "along_m = 0", original, count=1))
            with self.assertRaisesRegex(ValueError, "stored network"):
                network.check_network(map_dir, scenario)

    def test_seed_completion_has_an_individual_review_picture(self) -> None:
        from PIL import (  # noqa: PLC0415  # This witness verifies the generated PNG.
            Image,
            ImageDraw,
        )

        hand = {
            "link": [{"id": "child", "from": "place", "to": {"parent": "parent", "cell": [3, 0]}}]
        }
        baseline = {
            "links": {
                "parent": {"course": [(3, 0), (2, 1)]},
                "child": {
                    "course": [(1, 0), (2, 0), (3, 0)],
                    "joins": [{"end": "to", "parent": "parent", "cell": [3, 0]}],
                },
            },
            "completions": [{"link": "child", "from": (2, 0), "added": (3, 0)}],
        }
        images, records = network.completion_artifacts(
            Image.new("RGB", (4, 4)), ImageDraw, hand, baseline, "test"
        )
        self.assertEqual(len(images), 1)
        self.assertIn("child", records[0])
        self.assertTrue(next(iter(images.values())).startswith(b"\x89PNG"))


class IrelandStoredTests(unittest.TestCase):
    map_dir: ClassVar[Path]
    scenario: ClassVar[Path]
    graph: ClassVar[dict[str, Any]]
    baseline: ClassVar[dict[str, Any]]
    nodes: ClassVar[dict[int, dict[str, Any]]]
    stretches: ClassVar[dict[int, dict[str, Any]]]
    links: ClassVar[dict[str, dict[str, Any]]]

    @classmethod
    def setUpClass(cls) -> None:
        import json  # noqa: PLC0415  # The committed baseline is JSON.
        import tomllib  # noqa: PLC0415  # The stored network is TOML.

        root = Path(__file__).resolve().parents[1]
        cls.map_dir = root / "assets/map/ireland"
        cls.scenario = root / "assets/scenarios/ireland-768"
        cls.graph = tomllib.loads((cls.scenario / "roads.toml").read_text())
        cls.baseline = json.loads((cls.scenario / "courses-approved.json").read_text())
        cls.nodes = {node["id"]: node for node in cls.graph["node"]}
        cls.stretches = {stretch["id"]: stretch for stretch in cls.graph["stretch"]}
        cls.links = {link["id"]: link for link in cls.graph["link"]}

    def reconstructed(self, link: dict[str, Any]) -> list[list[int]]:
        cells: list[list[int]] = []
        for sid, direction in link["stretches"]:
            stretch = self.stretches[sid]
            part = stretch["cells"] if direction == "forward" else stretch["cells"][::-1]
            if cells:
                self.assertEqual(cells[-1], part[0])
                cells.extend(part[1:])
            else:
                cells.extend(part)
        return cells or [self.nodes[link["from_node"]]["cell"]]

    def test_stored_lines_reconstruct_the_baseline_and_are_legal(self) -> None:
        layers = network.read_rasters(self.map_dir)
        self.assertEqual(len(self.links), 123)
        for name, link in self.links.items():
            with self.subTest(link=name):
                course = self.reconstructed(link)
                self.assertEqual(course, self.baseline["links"][name]["course"])
                self.assertTrue(
                    network.legal_course(layers["land"], [tuple(cell) for cell in course])
                )
        for name in ("path-antrim", "path-monaincha"):
            self.assertEqual(self.links[name]["stretches"], [])
            self.assertEqual(self.links[name]["from_node"], self.links[name]["to_node"])
        self.assertEqual(self.baseline["links"]["path-monaincha"]["course"], [[419, 593]])
        self.assertEqual(self.baseline["links"]["path-monaincha"]["original_cell"], [418, 592])

    def test_only_authorized_courses_and_dependent_join_change(self) -> None:
        import json  # noqa: PLC0415  # Compare committed data with the approved seed.

        context = network.load_context(self.map_dir, self.scenario)
        raw = json.loads((self.scenario / "network-seed.json").read_text())
        seed = network.make_seed_baseline(context, raw)
        changed = {
            name
            for name, entry in self.baseline["links"].items()
            if entry["course"] != [list(cell) for cell in seed["links"][name]["course"]]
        }
        self.assertEqual(
            changed,
            {
                "dala-2",
                "path-iniscealtra",
                "path-ciarraige_seat",
                "path-tory",
                "path-taghmon",
                "path-ardmore",
                "path-connor",
                "path-moynagh",
            },
        )
        self.assertEqual(len(seed["completions"]), 12)

    def test_the_moynagh_path_passes_east_of_the_bog(self) -> None:
        runs = [(549, 398, 401), (548, 403, 410), (549, 412, 421), (548, 423, 423), (549, 425, 425)]
        course = [[x, y] for x, first, last in runs for y in range(first, last + 1)]
        link = self.links["path-moynagh"]
        self.assertEqual(
            [self.nodes[link[end]]["place"] for end in ("from_node", "to_node")],
            ["moynagh", "tailtiu"],
        )
        stretch = self.stretches[link["stretches"][0][0]]
        self.assertEqual(len(link["stretches"]), 1)
        self.assertEqual(stretch["cells"], course)
        self.assertEqual((stretch["length_m"], stretch["wades"]), (13_861, []))
        self.assertEqual((stretch["category"], stretch["level"]), ("path", 1))

    def test_new_paths_and_connectivity_without_shannon_crossings(self) -> None:
        import hashlib  # noqa: PLC0415  # Compare the unchanged stored courses.
        import json  # noqa: PLC0415  # Canonicalize their cells for the digest.
        from itertools import pairwise  # noqa: PLC0415  # Traverse stored cell edges.

        other = {
            name: entry["course"]
            for name, entry in self.baseline["links"].items()
            if name not in {"path-taghmon", "path-ardmore"}
        }
        digest = hashlib.sha256(
            json.dumps(other, sort_keys=True, separators=(",", ":")).encode()
        ).hexdigest()
        self.assertEqual(digest, "2d4584228588a8dc3ba79de6568569550df698988520ead2a068b737bcdd883b")
        wide_metres = 20
        context = network.load_context(self.map_dir, self.scenario)
        places = {node["place"]: node for node in self.nodes.values() if node["kind"] == "place"}
        for child, place, parent, old in (
            ("path-taghmon", "taghmon", "chualann-2", "st_mullins"),
            ("path-ardmore", "ardmore", "munster-2", "cloyne"),
        ):
            link = self.links[child]
            join = next(j for j in self.graph["join"] if j["link"] == child)
            self.assertEqual(link["from_node"], places[place]["id"])
            self.assertEqual(join["parent"], parent)
            self.assertEqual(link["to_node"], join["node"])
            self.assertNotEqual(link["to_node"], places[old]["id"])
            self.assertIn(self.nodes[join["node"]]["cell"], self.reconstructed(self.links[parent]))
            course = list(map(tuple, self.reconstructed(link)))
            self.assertFalse(
                [
                    (a, b)
                    for a, b in pairwise(course)
                    if any(width >= wide_metres for _, _, width in context["index"].crossings(a, b))
                ]
            )
        cuts = set()
        for name in ("mor-4", "cut-clonfert-lorrha"):
            for a, b in pairwise(map(tuple, self.reconstructed(self.links[name]))):
                if any(
                    river == "shannon" and width >= wide_metres
                    for river, _, width in context["index"].crossings(a, b)
                ):
                    cuts.add(frozenset((a, b)))
        self.assertEqual(len(cuts), 2)
        adjacent: dict[tuple[int, ...], set[tuple[int, ...]]] = defaultdict(set)
        for stretch in self.stretches.values():
            if not stretch["tidal"]:
                for a, b in pairwise(map(tuple, stretch["cells"])):
                    if frozenset((a, b)) not in cuts:
                        adjacent[a].add(b)
                        adjacent[b].add(a)
        seen = {tuple(places["tara"]["cell"])}
        stack = list(seen)
        while stack:
            new = adjacent[stack.pop()] - seen
            seen.update(new)
            stack.extend(new)
        access = {entry["place"] for entry in self.graph["access"]}
        for name, node in places.items():
            if name not in access:
                self.assertIn(tuple(node["cell"]), seen, name)

    def test_places_and_landings_share_one_land_network(self) -> None:
        place_nodes = {
            node["place"]: node for node in self.nodes.values() if node["kind"] == "place"
        }
        access = {entry["place"]: entry for entry in self.graph["access"]}
        self.assertEqual(len(place_nodes), 125)
        self.assertEqual(len(access), 24)
        self.assertEqual(sum(entry["quality"] == "offshore" for entry in access.values()), 22)
        adjacency: dict[int, set[int]] = defaultdict(set)
        for stretch in self.stretches.values():
            if not stretch["tidal"]:
                adjacency[stretch["from"]].add(stretch["to"])
                adjacency[stretch["to"]].add(stretch["from"])
        seen = {place_nodes["tara"]["id"]}
        stack = list(seen)
        while stack:
            for next_id in adjacency[stack.pop()] - seen:
                seen.add(next_id)
                stack.append(next_id)
        for name, node in place_nodes.items():
            if name in access:
                self.assertIn(access[name]["landing"], seen)
                self.assertNotIn(node["id"], seen)
                self.assertFalse(adjacency[node["id"]])
            else:
                self.assertIn(node["id"], seen)
        tides = [stretch for stretch in self.stretches.values() if stretch["tidal"]]
        self.assertEqual(len(tides), 2)
        self.assertEqual(place_nodes["inishmacsaint"]["cell"], [418, 258])
        self.assertEqual(self.nodes[access["inishmacsaint"]["landing"]]["cell"], [418, 259])

    def test_ireland_report_and_clean_check(self) -> None:
        report = (self.scenario / "network-report.md").read_text()
        self.assertIn("drumragh, 22.6 m", report)
        self.assertIn("path-white_island to on north-1", report)
        self.assertIn("path-iniscealtra", report)
        self.assertFalse((self.scenario / "courses-pending.json").exists())
        network.check_network(self.map_dir, self.scenario)

    def test_three_owner_requested_outcomes_on_stored_lines(self) -> None:
        import math  # noqa: PLC0415  # Only this geographical witness needs distances.
        import tomllib  # noqa: PLC0415  # The witness reads the stored river geometry.

        crop = tomllib.loads((self.map_dir / "map.toml").read_text())["crop"]
        origin = tuple(crop["origin"])
        rivers = tomllib.loads((self.map_dir / "rivers.toml").read_text())["stretch"]

        def hits(link: str, river: str) -> list[tuple[float, float, str]]:
            relevant = [stretch for stretch in rivers if stretch["river"] == river]
            course = [tuple(cell) for cell in self.reconstructed(self.links[link])]
            result = []
            for stretch in relevant:
                index = network.RiverIndex([stretch], origin)
                for a, b in pairwise(course):
                    for _, t, _ in index.crossings(a, b):
                        result.append(
                            (
                                a[0] + float(t) * (b[0] - a[0]),
                                a[1] + float(t) * (b[1] - a[1]),
                                stretch["kind"],
                            )
                        )
            return result

        self.assertEqual(hits("dala-2", "shannon"), [])
        maigue = hits("path-ciarraige_seat", "maigue")
        self.assertEqual(len(maigue), 1)
        adare = network.project_point(52.56, -8.79, origin)
        self.assertLess(
            math.hypot(maigue[0][0] - adare[0] / 1_000_000, maigue[0][1] - adare[1] / 1_000_000)
            * 500,
            1000,
        )
        self.assertTrue(all(kind != "tidal" for _, _, kind in maigue))
        swilly = hits("path-tory", "swilly")
        self.assertTrue(all(kind != "tidal" for _, _, kind in swilly))


class OverrideTests(unittest.TestCase):
    def test_seeded_place_override_does_not_hide_a_later_location_move(self) -> None:
        locations = {"place": (1, 1)}
        overrides = {"place": {"from": [1, 1], "to": [2, 1]}}
        self.assertEqual(network.apply_place_overrides(locations, overrides)["place"], (2, 1))
        self.assertEqual(
            network.apply_place_overrides({"place": (3, 1)}, overrides)["place"], (3, 1)
        )

    def test_change_distance_measures_to_old_segments_not_only_vertices(self) -> None:
        old = [(0, 0), (10, 0)]
        new = [(5, 1)]
        distance, position = network.furthest_from_course(new, old)
        self.assertAlmostEqual(distance, 1.0)
        self.assertEqual(position, (5.0, 1.0))
