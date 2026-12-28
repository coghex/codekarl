"""Contract tests verifying committed Rust water fixtures match the travel network tool."""

import json
import tempfile
import tomllib
import unittest
from fractions import Fraction
from pathlib import Path
from typing import Any, ClassVar

from map_network_fix import (
    CROSSING_END_ROAD,
    CROSSING_END_ROWS,
    crossing_stretches,
    crossing_world,
    make_network_fixture,
    network,
    spans,
    survey,
    water_context,
    water_graph,
    work_water,
)
from map_network_fix import (
    ORIGIN as _ORIGIN,
)

_RIVER_CASES: dict[str, tuple[list[str], dict[str, Any]]] = {
    "narrowing": (["....", ".l..", "...."], survey("r-1", [(0, 1.5), (3, 1.5)], width=(21, 19))),
    "widening": (["....", ".l..", "...."], survey("r-1", [(0, 1.5), (3, 1.5)], width=(19, 21))),
    "three_lakes": (["......", ".lll..", "......"], survey("r-1", [(0, 1.5), (6, 1.5)])),
    # A river widening from 19 m so that it reaches 20 m a thousandth of the stretch (997/3000 of it) before the lake cell it then
    # enters (the entry is at a third of the stretch), and one a thousandth after the entry (1003/3000), inside the cell.
    "usable_just_before": (
        ["....", ".l..", "...."],
        survey("r-1", [(0, 1.5), (3, 1.5)], width=(19.0, 22.00902708124373)),
    ),
    "usable_just_after": (
        ["....", ".l..", "...."],
        survey("r-1", [(0, 1.5), (3, 1.5)], width=(19.0, 21.99102691924227)),
    ),
}

_CROSSING_BREAK_RIVER = survey("r-1", [(2.2, 1.001684), (2.2, 3)])
_CROSSING_BREAK = [{"stretch": "r-1", "cell": [2, 1], "name": "Falls"}]


def crossing_break_case() -> tuple[str, str]:
    """The stored network for slice 3a's four-cell road over a river 0.4 m below a break, and the world it was made for."""
    _, graph, plan = crossing_world(
        CROSSING_END_ROWS,
        [_CROSSING_BREAK_RIVER],
        CROSSING_END_ROAD,
        [("r", (2, 1), "none")],
        extra={"river_break": _CROSSING_BREAK},
    )
    graph.update({"format": 3, "hand_list_sha256": "x", "baseline_sha256": "x"})
    # The road's one link runs over its three stretches, the crossing between two banks among them.
    graph["link"] = [
        {
            "id": "x",
            "from_node": 1,
            "to_node": 2,
            "stretches": [[stretch["id"], "forward"] for stretch in graph["stretch"]],
            "record": "{}",
        }
    ]
    points = [(round(x * 32768), round(y * 32768)) for x, y in plan["lines"]["r-1"].line.points]
    layer = [value for row in plan["layer_values"] for value in row]
    world = (
        f"rows = [{', '.join(json.dumps(row) for row in CROSSING_END_ROWS)}]\n"
        f'layer = {layer}\nriver = "r-1"\npoints = {[list(point) for point in points]}\n'
    )
    return network.dump_roads(graph), world


def river_case(name: str) -> tuple[str, str]:
    """The stored network the tool makes for one small river world, and the world it was made for (rows, layer, line)."""
    rows, river = _RIVER_CASES[name]
    context = water_context(rows, [river])
    graph, plan = work_water(context)
    graph.update({"format": 3, "hand_list_sha256": "x", "baseline_sha256": "x"})
    points = [(round(x * 32768), round(y * 32768)) for x, y in plan["lines"]["r-1"].line.points]
    layer = [value for row in plan["layer_values"] for value in row]
    world = (
        f"rows = [{', '.join(json.dumps(row) for row in rows)}]\n"
        f'layer = {layer}\nriver = "r-1"\npoints = {[list(point) for point in points]}\n'
    )
    return network.dump_roads(graph), world


class RustRiverCaseTests(unittest.TestCase):
    """The river cases of the spec that the Rust loader's tests read are the tool's own output, stored."""

    ROOT: ClassVar[Path] = Path(__file__).resolve().parents[1]

    def test_the_committed_river_worlds_are_what_the_tool_makes(self) -> None:
        for name in _RIVER_CASES:
            roads, world = river_case(name)
            directory = self.ROOT / "crates/map/tests/water"
            self.assertEqual((directory / f"{name}.toml").read_text(), roads, name)
            self.assertEqual((directory / f"{name}.world.toml").read_text(), world, name)

    def test_the_tool_stores_each_case_as_the_loader_tests_assume(self) -> None:
        # The literals of the loader's tests, read from the tool's own graph: joints by cell, reaches by beginning, end and use, joins.
        expected = {
            "narrowing": (
                [[0, 1], [1, 1], [1, 1], [2, 1]],
                [(0, 333_333, True), (333_333, 500_000, True), (500_000, 1_000_000, False)],
                [(1, [1, 1])],
            ),
            "widening": (
                None,
                [(0, 500_000, False), (500_000, 1_000_000, True)],
                [(1, [1, 1])],
            ),
            "three_lakes": (
                None,
                [
                    (0, 166_667, True),
                    (166_667, 333_333, True),
                    (333_333, 500_000, True),
                    (500_000, 1_000_000, True),
                ],
                [(1, [1, 1]), (2, [2, 1]), (3, [3, 1])],
            ),
            "usable_just_before": (
                [[0, 1], [0, 1], [1, 1], [2, 1]],
                [(0, 332_333, False), (332_333, 333_333, True), (333_333, 1_000_000, True)],
                [(2, [1, 1])],
            ),
            "usable_just_after": (
                [[0, 1], [1, 1], [2, 1]],
                [(0, 334_333, False), (334_333, 1_000_000, True)],
                [(1, [1, 1])],
            ),
        }
        for name, (joint_cells, reach_spans, joins) in expected.items():
            graph = tomllib.loads(river_case(name)[0])
            if joint_cells is not None:
                self.assertEqual([j["cell"] for j in graph["joint"]], joint_cells, name)
            self.assertEqual(spans(graph, "r-1"), reach_spans, name)
            self.assertEqual([(j["reach"], j["cell"]) for j in graph["water_join"]], joins, name)

    def test_a_threshold_a_thousandth_from_a_joint_builds_reaches_of_some_length_and_one_body(
        self,
    ) -> None:
        for name in ("usable_just_before", "usable_just_after"):
            roads, _ = river_case(name)
            graph = tomllib.loads(roads)
            self.assertTrue(all(r["length_mm"] > 0 for r in graph["reach"]), name)
            self.assertEqual([c["bodies"] for c in graph["water_class"]], [1, 1], name)
            # Built again from the same inputs, the tool stores the same bytes, as `check` compares them.
            self.assertEqual(river_case(name)[0], roads, name)
        before = tomllib.loads(river_case("usable_just_before")[0])
        # The joint where the river becomes usable and the one at the lake cell's entry are a thousandth of the stretch apart (1,000
        # millionths):
        # two joints, 1,424 mm between them.
        self.assertEqual([r["length_mm"] for r in before["reach"]][1], 1424)

    def command_fixture(self, root: Path, name: str) -> tuple[Path, Path]:
        """The command fixture with the river case's lake cell and river in its map, ready for build, accept and check."""
        from PIL import Image  # noqa: I001, PLC0415  # Paint the lake cell into the disposable fixture's terrain.

        map_dir, scenario = make_network_fixture(root)
        with (map_dir / "terrain.toml").open("a") as stream:
            stream.write('[[terrain]]\nname = "lake"\nkind = "lake"\nkey = "040506"\n')
        terrain = Image.new("RGB", (4, 3), (1, 2, 3))
        terrain.putpixel((1, 1), (4, 5, 6))
        terrain.save(map_dir / "terrain.png")
        river = _RIVER_CASES[name][1]
        points = ", ".join(f"[{lat!r}, {lon!r}]" for lat, lon in river["points"])
        (map_dir / "rivers.toml").write_text(
            f'stretch = [{{ id = "r-1", river = "r", kind = "river", width_m = {river["width_m"]}, '
            f'ends = "sea", points = [{points}] }}]\n'
        )
        with (scenario / "network.toml").open("a") as stream:
            stream.write(
                "\n[water]\nriver_width_m = 20\nshore_height_m = 10\nstrait_m = 500\n"
                '\n[[water_class]]\nid = "barge"\nreach_m = 1000\nsea_going = false\n'
                '\n[[water_class]]\nid = "currach"\nreach_m = 5000\nsea_going = true\n'
            )
        return map_dir, scenario

    def test_the_near_joint_rivers_are_built_stored_checked_and_loaded_to_the_same_graph(
        self,
    ) -> None:
        expected = {
            "usable_just_before": [
                (0, 332_333, False),
                (332_333, 333_333, True),
                (333_333, 1_000_000, True),
            ],
            "usable_just_after": [(0, 334_333, False), (334_333, 1_000_000, True)],
        }
        for name, spans_expected in expected.items():
            with tempfile.TemporaryDirectory() as directory:
                map_dir, scenario = self.command_fixture(Path(directory), name)
                network.build_network(map_dir, scenario, importing=True)
                network.accept_pending(
                    scenario / "courses-pending.json",
                    network.input_files(map_dir, scenario, include_seed=True),
                    scenario / "network-report.md",
                    scenario / "network-changes.md",
                    "fixture approval",
                )
                stored = tomllib.loads((scenario / "roads.toml").read_text())
                # Built by the tool from the survey and the terrain, the river stores the literal reaches the Rust tests read.
                self.assertEqual(spans(stored, "r-1"), spans_expected, name)
                self.assertTrue(all(r["length_mm"] > 0 for r in stored["reach"]), name)
                network.build_network(map_dir, scenario)
                # The normal stored-network check passes on the stored file...
                network.check_network(map_dir, scenario)
                # ...and refuses it with one reach changed, naming the reach.
                original = (scenario / "roads.toml").read_text()
                tampered = tomllib.loads(original)
                tampered["reach"][1]["length_mm"] += 1
                (scenario / "roads.toml").write_text(network.dump_roads(tampered))
                with self.assertRaisesRegex(ValueError, r"stored network reach \d+ differs"):
                    network.check_network(map_dir, scenario)
                (scenario / "roads.toml").write_text(original)
                network.check_network(map_dir, scenario)

    def test_an_id_counter_at_the_end_of_u64_refuses_the_build_naming_the_counter(self) -> None:
        import re  # noqa: PLC0415  # Edit the stored counter and entry.

        largest = 2**64 - 1
        # Every allocator names its own counter and refuses the id after the last one the loader can read.
        for counter in ("next_node_id", "next_stretch_id", "next_landing_id"):
            with self.assertRaisesRegex(
                ValueError, rf"{counter} is {largest}: the next id would leave"
            ):
                network.allocate_ids([("a",)], {}, largest, counter)
            ids, following = network.allocate_ids([("a",)], {}, largest - 1, counter)
            self.assertEqual((ids, following), ({("a",): largest - 1}, largest))
        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.command_fixture(Path(directory), "usable_just_before")
            network.build_network(map_dir, scenario, importing=True)
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario, include_seed=True),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture approval",
            )
            stored = (scenario / "roads.toml").read_text()
            # A stored network that has lost a landing must hand out a new one: at the last counter it refuses, and writes nothing.
            without = re.sub(r"\[\[landing\]\]\n(?:(?!\[\[)[^\n]*\n)*", "", stored, count=1)
            self.assertNotEqual(without, stored)
            at_end = re.sub(r"next_landing_id = \d+", f"next_landing_id = {largest}", without)
            (scenario / "roads.toml").write_text(at_end)
            before = {p: p.read_bytes() for p in scenario.iterdir() if p.is_file()}
            with self.assertRaisesRegex(ValueError, "next_landing_id is 18446744073709551615"):
                network.build_network(map_dir, scenario)
            self.assertEqual({p: p.read_bytes() for p in scenario.iterdir() if p.is_file()}, before)
            # One before the end it builds, and the counter it writes is the last one the loader reads.
            almost = re.sub(r"next_landing_id = \d+", f"next_landing_id = {largest - 1}", without)
            (scenario / "roads.toml").write_text(almost)
            network.build_network(map_dir, scenario)
            self.assertIn(f"next_landing_id = {largest}\n", (scenario / "roads.toml").read_text())

    def test_a_node_id_near_the_end_of_u64_builds_and_checks_and_joins_places_by_node_count(
        self,
    ) -> None:
        import re  # noqa: PLC0415  # Rewrite one node's id wherever the stored network names it.

        largest = 2**64 - 1
        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = self.command_fixture(Path(directory), "usable_just_before")
            network.build_network(map_dir, scenario, importing=True)
            network.accept_pending(
                scenario / "courses-pending.json",
                network.input_files(map_dir, scenario, include_seed=True),
                scenario / "network-report.md",
                scenario / "network-changes.md",
                "fixture approval",
            )
            stored = (scenario / "roads.toml").read_text()
            graph = tomllib.loads(stored)
            old = max(node["id"] for node in graph["node"])
            new = largest - 1
            # The same network with its highest node numbered as the loader's u64 allows: the node's own entry, and every stretch end
            # and landing that names it.
            fields = {
                "node": ("id",),
                "stretch": ("from", "to"),
                "link": ("from_node", "to_node"),
                "landing": ("node",),
                "access": ("landing",),
                "strait": ("from", "to"),
            }
            table, lines = "", []
            for line in stored.split("\n"):
                header = re.match(r"^\[\[(\w+)\]\]$", line)
                if header:
                    table = header.group(1)
                field = re.match(r"^(\w+) = (\d+)$", line)
                renumbered = (
                    field and field.group(1) in fields.get(table, ()) and int(field.group(2)) == old
                )
                lines.append(f"{field.group(1)} = {new}" if renumbered and field else line)
            text = "\n".join(lines)
            text = re.sub(r"next_node_id = \d+", f"next_node_id = {largest}", text)
            self.assertNotEqual(text, stored)
            sparse = tomllib.loads(text)
            self.assertIn(new, [node["id"] for node in sparse["node"]])
            (scenario / "roads.toml").write_text(text)
            # Both commands read it, and the report joins the places as it did: connectivity is bounded by the node count.
            network.check_network(map_dir, scenario)
            network.build_network(map_dir, scenario)
            self.assertEqual((scenario / "roads.toml").read_text(), text)

            def joined_lines(document: dict[str, Any]) -> list[str]:
                full = {"strait": [], "landing": [], "stretch": [], **document}
                nodes = {node["id"]: node for node in full["node"]}
                joined: list[str] = network.joined_places(
                    full, {"names": ["barge", "currach"]}, nodes
                )
                return joined

            joined, dense = joined_lines(sparse), joined_lines(graph)
            self.assertEqual(joined, dense)

    def test_the_crossing_0_4_metres_from_a_break_lands_at_one_joint_with_a_400_mm_reach_to_the_break(
        self,
    ) -> None:
        graph = tomllib.loads(crossing_break_case()[0])
        [cut] = graph["river_break"]
        [crossing] = crossing_stretches(graph)
        ends = {x["end"]: x for x in graph["landing"] if x.get("crossing") == crossing["id"]}
        # Both ends land at joint 1; the reach from it to the break's upstream joint is 0.4 m, stored as 400 mm.
        self.assertEqual((ends["from"]["joint"], ends["to"]["joint"]), (1, 1))
        self.assertEqual((cut["above"], cut["below"]), (2, 3))
        [short] = [r for r in graph["reach"] if r["to"] == cut["above"]]
        self.assertEqual((short["from"], short["length_mm"], short["usable"]), (1, 400, True))
        self.assertEqual((short["begin"], short["end"]), (249_368, 249_789))
        self.assertEqual(ends["from"]["bodies"], ends["to"]["bodies"])

    def test_the_committed_crossing_break_world_is_what_the_tool_makes(self) -> None:
        roads, world = crossing_break_case()
        directory = self.ROOT / "crates/map/tests/water"
        self.assertEqual((directory / "crossing_break.toml").read_text(), roads)
        self.assertEqual((directory / "crossing_break.world.toml").read_text(), world)

    def test_a_reach_0_4_metres_long_between_two_joints_is_stored_as_400_mm_and_found_by_the_loader(
        self,
    ) -> None:
        import re  # noqa: PLC0415  # Read the stored numbers out of the Rust test's source.

        context = water_context(["..."], [survey("r-1", [(0, 0.5), (3, 0.5)])])
        line = network.WaterLine(
            network.RiverLine(context["rivers"][0], _ORIGIN), network.Fraction(20), []
        )
        side = network.cell_side_um(0, _ORIGIN) / 1e6
        start = network.Fraction(1_000_000)
        end = start + network.Fraction(0.4 / side * 1_000_000)
        graph = network.build_river_graph(
            {"r-1": line}, context["layers"]["kind"], _ORIGIN, {("r-1", start, 0), ("r-1", end, 0)}
        )
        # Four joints (the two ends of the stretch and the two near each other) and so three reaches, the middle one of 400 mm.
        self.assertEqual(len(graph["joints"]), 4)
        middle = graph["reaches"][1]
        self.assertEqual([r["length_mm"] for r in graph["reaches"]], [474_590, 400, 948_779])
        self.assertEqual(
            (middle["length_mm"], middle["from"], middle["to"], middle["usable"]),
            (400, 1, 2, True),
        )
        total = Fraction(line.line.total)
        begin, finish = (network._micro(start, total), network._micro(end, total))
        source = (self.ROOT / "crates/map/src/water_tests.rs").read_text()
        found = re.search(r"const NEAR_CUT: \[u32; 2\] = \[([\d_]+), ([\d_]+)\];", source)
        assert found is not None
        self.assertEqual(
            [int(found.group(1).replace("_", "")), int(found.group(2).replace("_", ""))],
            [begin, finish],
        )
        self.assertEqual((middle["begin"], middle["end"]), (begin, finish))


class RustWaterWorldTests(unittest.TestCase):
    """The stored world that the Rust loader's tests read is the one the tool makes."""

    ROOT: ClassVar[Path] = Path(__file__).resolve().parents[1]

    @staticmethod
    def world() -> tuple[str, dict[str, Any], dict[str, Any]]:
        rows = ["~~~~~~~~~~", "~........~", "~..l.....~", "~........~", "~........~", "~~~~~~~~~~"]
        river = survey("r-1", [(3.2, 1.2), (3.2, 4.8)], width=(30, 30))
        cells = [(1, 3), (2, 3), (3, 3), (4, 3), (5, 3), (6, 3)]
        breaks = [{"stretch": "r-1", "cell": [3, 4], "name": "Falls"}]
        context = water_context(
            rows, [river], extra={"river_break": breaks, "mark": [{"place": "isle"}]}
        )
        graph = water_graph(
            [
                (1, "place", cells[0], "a"),
                (2, "place", cells[-1], "b"),
                (3, "place", (7, 1), "isle"),
                (4, "landing", (8, 1), "isle"),
            ],
            [("isle", "offshore", 4)],
            stretches=[
                {
                    "id": 3,
                    "from": 1,
                    "to": 2,
                    "cells": [list(c) for c in cells],
                    "length_m": 3000,
                    "category": "road",
                    "level": 1,
                    "tidal": False,
                }
            ],
        )
        graph["link"] = [
            {"id": "x", "from_node": 1, "to_node": 2, "stretches": [[3, "forward"]], "record": "{}"}
        ]
        entries = [{"river": "r", "at": [3, 3], "kind": "none", "note": "t"}]
        hits = network.apply_crossings(graph, context["index"], entries, _ORIGIN, {"r"})
        graph, plan = work_water(context, graph, hits)
        graph.update({"format": 3, "hand_list_sha256": "x", "baseline_sha256": "x"})
        return network.dump_roads(graph), plan, graph

    def test_the_committed_stored_world_is_what_the_tool_makes(self) -> None:
        text, _, _ = self.world()
        self.assertEqual((self.ROOT / "crates/map/tests/water/world.toml").read_text(), text)

    def test_the_layer_and_the_river_in_the_rust_tests_are_the_tools_own(self) -> None:
        import re  # noqa: PLC0415  # Read the constants out of the Rust test's source.

        _, plan, _ = self.world()
        source = (self.ROOT / "crates/map/src/water_tests.rs").read_text()
        layer = re.search(r"const LAYER: \[u16; \d+\] = \[(.*?)\];", source, re.S)
        river = re.search(r"const RIVER: \[\(i32, i32\); \d+\] = \[(.*?)\];", source, re.S)
        assert layer is not None
        assert river is not None
        self.assertEqual(
            [int(v) for v in re.findall(r"\d+", layer.group(1))],
            [v for row in plan["layer_values"] for v in row],
        )
        points = [(round(x * 32768), round(y * 32768)) for x, y in plan["lines"]["r-1"].line.points]
        self.assertEqual(
            [int(v.replace("_", "")) for v in re.findall(r"[\d_]+", river.group(1))],
            [c for point in points for c in point],
        )
