"""Contract tests for the stored Ireland water network and roadside report."""

import tempfile
import tomllib
import unittest
from collections import defaultdict
from fractions import Fraction
from pathlib import Path
from typing import Any, ClassVar

from map_network_fix import (
    BARGE_REACH_M as _BARGE_REACH_M,
)
from map_network_fix import (
    CURRACH_REACH_M as _CURRACH_REACH_M,
)
from map_network_fix import (
    LAYER_LAND as _LAYER_LAND,
)
from map_network_fix import (
    STRAIT_M as _STRAIT_M,
)
from map_network_fix import (
    WITHIN_CELLS as _WITHIN_CELLS,
)
from map_network_fix import (
    Node as _Node,
)
from map_network_fix import (
    network,
    survey,
    water_context,
    water_graph,
    work_water,
)


class IrelandWaterTests(unittest.TestCase):
    """The statements of "It passes when", counted on the stored network of Ireland."""

    root: ClassVar[Path]
    graph: ClassVar[dict[str, Any]]
    layer: ClassVar[list[list[int]]]
    kinds: ClassVar[list[list[str]]]

    @classmethod
    def setUpClass(cls) -> None:
        cls.root = Path(__file__).resolve().parents[1]
        scenario = cls.root / "assets/scenarios/ireland-768"
        cls.graph = tomllib.loads((scenario / "roads.toml").read_text())
        cls.kinds = network.read_rasters(cls.root / "assets/map/ireland")["kind"]
        data = (scenario / "sea_distance.png").read_bytes()
        cls.layer = network.read_sea_distance(data, len(cls.kinds[0]), len(cls.kinds))

    def landings_of(self, place: str, kind: str) -> list[dict[str, Any]]:
        nodes = [n["id"] for n in self.graph["node"] if n["kind"] == kind and n["place"] == place]
        return [x for x in self.graph["landing"] if x["node"] in nodes]

    def bodies(self, place: str, kind: str, number: int) -> set[int]:
        return {
            x["bodies"][number] for x in self.landings_of(place, kind) if x["bodies"][number] >= 0
        }

    def test_check_names_a_join_changed_between_a_cell_and_the_next_reach_and_does_not_crash(
        self,
    ) -> None:
        # The identity of a join holds its reach, the reach it runs on to and its cell, one of the last two absent. A join to a cell
        # changed into one to a reach (and back) leaves the two kinds of identity to be put in order together.
        import contextlib  # noqa: PLC0415  # Read what the command prints.
        import io  # noqa: PLC0415  # Catch the command's output.
        import shutil  # noqa: PLC0415  # Work on a copy of the shipped scenario.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = Path(directory) / "map", Path(directory) / "scenario"
            shutil.copytree(
                self.root / "assets/map/ireland",
                map_dir,
                ignore=shutil.ignore_patterns("__pycache__"),
            )
            shutil.copytree(self.root / "assets/scenarios/ireland-768", scenario)
            original = (scenario / "roads.toml").read_text()

            def checked() -> tuple[int, str]:
                errors = io.StringIO()
                with contextlib.redirect_stderr(errors), contextlib.redirect_stdout(io.StringIO()):
                    code = network.main(
                        ["--map-dir", str(map_dir), "--scenario", str(scenario), "check"]
                    )
                return code, errors.getvalue()

            self.assertEqual(checked(), (0, ""))
            graph = tomllib.loads(original)
            joins = graph["water_join"]
            to_cell = next(item for item in joins if "cell" in item)
            to_reach = next(item for item in joins if "to_reach" in item)
            for changed, other in ((to_cell, "to_reach"), (to_reach, "cell")):
                tampered = tomllib.loads(original)
                item = tampered["water_join"][joins.index(changed)]
                if other == "to_reach":
                    del item["cell"]
                    item["to_reach"] = item["reach"]
                else:
                    del item["to_reach"]
                    item["cell"] = [1, 1]
                (scenario / "roads.toml").write_text(network.dump_roads(tampered))
                code, errors = checked()
                self.assertEqual(code, 1, errors)
                self.assertRegex(errors, r"network: stored network water_join .* differs")
            (scenario / "roads.toml").write_text(original)
            self.assertEqual(checked(), (0, ""))

    def test_check_names_a_stored_identity_of_the_wrong_type_and_does_not_crash(self) -> None:
        # A table entry whose identity holds a string where the others hold a number is a difference to name, not a traceback.
        import contextlib  # noqa: PLC0415  # Read what the command prints.
        import io  # noqa: PLC0415  # Catch the command's output.
        import re  # noqa: PLC0415  # Edit the stored text of one entry.
        import shutil  # noqa: PLC0415  # Work on a copy of the shipped scenario.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = Path(directory) / "map", Path(directory) / "scenario"
            shutil.copytree(
                self.root / "assets/map/ireland",
                map_dir,
                ignore=shutil.ignore_patterns("__pycache__"),
            )
            shutil.copytree(self.root / "assets/scenarios/ireland-768", scenario)
            original = (scenario / "roads.toml").read_text()

            def checked() -> tuple[int, str]:
                errors = io.StringIO()
                with contextlib.redirect_stderr(errors), contextlib.redirect_stdout(io.StringIO()):
                    code = network.main(
                        ["--map-dir", str(map_dir), "--scenario", str(scenario), "check"]
                    )
                return code, errors.getvalue()

            self.assertEqual(checked(), (0, ""))
            for table, field in (("water_join", "reach"), ("landing", "id"), ("reach", "id")):
                # The text is edited, not the table: the tool's own writer would sort the entries and refuse the mix.
                tampered, count = re.subn(
                    rf"(\[\[{table}\]\]\n(?:[^\[]*?\n)?){field} = [^\n]+",
                    rf'\g<1>{field} = "broken"',
                    original,
                    count=1,
                )
                self.assertEqual(count, 1, (table, field))
                (scenario / "roads.toml").write_text(tampered)
                code, errors = checked()
                self.assertEqual(code, 1, (table, errors))
                self.assertRegex(
                    errors,
                    rf"network: stored network {table}\b.*(differs|malformed|not an integer)",
                )
                self.assertNotIn("Traceback", errors)
            (scenario / "roads.toml").write_text(original)
            self.assertEqual(checked(), (0, ""))

    def test_check_names_each_stored_id_or_counter_that_is_not_a_plain_integer(self) -> None:
        import contextlib  # noqa: PLC0415  # Read what the command prints.
        import io  # noqa: PLC0415  # Catch the command's output.
        import re  # noqa: PLC0415  # Edit the stored text of one entry.
        import shutil  # noqa: PLC0415  # Work on a copy of the shipped scenario.

        with tempfile.TemporaryDirectory() as directory:
            map_dir, scenario = Path(directory) / "map", Path(directory) / "scenario"
            shutil.copytree(
                self.root / "assets/map/ireland",
                map_dir,
                ignore=shutil.ignore_patterns("__pycache__"),
            )
            shutil.copytree(self.root / "assets/scenarios/ireland-768", scenario)
            original = (scenario / "roads.toml").read_text()

            def checked() -> tuple[int, str]:
                output = io.StringIO()
                with contextlib.redirect_stderr(output), contextlib.redirect_stdout(io.StringIO()):
                    code = network.main(
                        ["--map-dir", str(map_dir), "--scenario", str(scenario), "check"]
                    )
                return code, output.getvalue()

            # The unchanged file passes; each change below is named by the table, the entry and the field with its type.
            self.assertEqual(checked(), (0, ""))
            graph = tomllib.loads(original)

            def edit(
                table: str,
                field: str,
                value: str,
                *,
                new_field: str | None = None,
                keep: bool = False,
            ) -> tuple[str, int]:
                """The stored text with the first entry of `table` that has `field` holding `value` (under `new_field`, and
                beside the old line when `keep`), and that entry's number."""
                number = next(i for i, item in enumerate(graph[table]) if field in item)
                lines, seen, found = original.split("\n"), -1, False
                for at, line in enumerate(lines):
                    if line == f"[[{table}]]":
                        seen += 1
                    elif seen == number and line.startswith(f"{field} = "):
                        new_line = f"{new_field or field} = {value}"
                        lines[at] = f"{line}\n{new_line}" if keep else new_line
                        found = True
                        break
                self.assertTrue(found, (table, field))
                return "\n".join(lines), number

            # Every case is a change to the stored text; the message names the table, the entry, the field and the type found.
            def case(  # noqa: PLR0913  # A case names its table, field, value and message, and may rename the key or keep the old line.
                table: str,
                field: str,
                value: str,
                message: str,
                new_field: str | None = None,
                keep: bool = False,
            ) -> tuple[str, str, str, str, str | None, bool]:
                return table, field, value, message, new_field, keep

            cases = [
                case("landing", "id", "[1]", "id is list, not an integer"),
                # A number the loader's type cannot hold: negative where it is unsigned, or past the width of its type.
                case("landing", "id", "-1", "id is -1, not an unsigned 64-bit integer"),
                case("node", "id", "-5", "id is -5, not an unsigned 64-bit integer"),
                case("stretch", "level", "256", "level is 256, not an unsigned 8-bit integer"),
                case(
                    "reach",
                    "begin",
                    "4294967296",
                    "begin is 4294967296, not an unsigned 32-bit integer",
                ),
                case("landing", "run", "-1", "run is -1, not an unsigned 32-bit integer"),
                case(
                    "joint",
                    "cell",
                    "[4294967296, 0]",
                    "cell[0] is 4294967296, not a signed 32-bit integer",
                ),
                case(
                    "landing",
                    "bodies",
                    "[0, 9223372036854775808]",
                    "bodies[1] is 9223372036854775808, not a signed 64-bit integer",
                ),
                case("landing", "id", "{ invalid = 1 }", "id is dict, not an integer"),
                case("landing", "id", '"broken"', "id is str, not an integer"),
                case("landing", "run", "[0]", "run is list, not an integer"),
                case("reach", "length_mm", "2026-01-01", "length_mm is date, not an integer"),
                case("reach", "length_mm", "1.5", "length_mm is float, not an integer"),
                case("reach", "usable", "1", "usable is int, not a boolean"),
                case("water_join", "reach", "1.0", "reach is float, not an integer"),
                case("joint", "cell", "[1]", "cell is list, not a list of 2"),
                case("stretch", "cells", "[[1, 2], [3]]", "cells[1] is list, not a list of 2"),
                case("stretch", "length_m", "true", "length_m is bool, not an integer"),
                case("strait", "classes", "[1]", "classes[0] is int, not a string"),
                case(
                    "link",
                    "stretches",
                    '[[[3], "forward"]]',
                    "stretches[0][0] is list, not an integer",
                ),
                case("link", "stretches", "[[3, 4]]", "stretches[0][1] is int, not a string"),
                # An unexpected key is refused by name, a date under it or not: the schema is the loader's, which rejects any other field.
                case(
                    "reach",
                    "length_mm",
                    "2026-01-01",
                    "length_mmm is not a stored field",
                    "length_mmm",
                    False,
                ),
                case(
                    "reach",
                    "length_mm",
                    "2026-01-01",
                    "surveyed_at is not a stored field",
                    "surveyed_at",
                    True,
                ),
                case(
                    "reach",
                    "length_mm",
                    "1",
                    "surveyed_at is not a stored field",
                    "surveyed_at",
                    True,
                ),
                case("landing", "id", "07:30:00", "extra is not a stored field", "extra", True),
            ]
            for table, field, value, message, new_field, keep in cases:
                tampered, number = edit(table, field, value, new_field=new_field, keep=keep)
                (scenario / "roads.toml").write_text(tampered)
                for command in ("check", "build"):
                    output = io.StringIO()
                    with (
                        contextlib.redirect_stderr(output),
                        contextlib.redirect_stdout(io.StringIO()),
                    ):
                        code = network.main(
                            ["--map-dir", str(map_dir), "--scenario", str(scenario), command]
                        )
                    self.assertEqual(code, 1, (command, table, field, output.getvalue()))
                    self.assertIn(
                        f"network: stored network {table} entry {number}: {message}",
                        output.getvalue(),
                    )
                    self.assertNotIn("Traceback", output.getvalue())
                    # A refused build leaves the stored file as it was changed, not repaired.
                    self.assertEqual((scenario / "roads.toml").read_text(), tampered)
            for field, value, message in (
                ("next_landing_id", '"broken"', "next_landing_id is str, not an integer"),
                ("next_landing_id", "100000.0", "next_landing_id is float, not an integer"),
                ("next_node_id", "true", "next_node_id is bool, not an integer"),
            ):
                tampered = re.sub(
                    rf"^{field} = .*$", f"{field} = {value}", original, count=1, flags=re.M
                )
                self.assertNotEqual(tampered, original)
                (scenario / "roads.toml").write_text(tampered)
                code, errors = checked()
                self.assertEqual(code, 1, (field, errors))
                self.assertIn(f"network: stored network {message}", errors)
                self.assertNotIn("Traceback", errors)
            (scenario / "roads.toml").write_text(original)
            self.assertEqual(checked(), (0, ""))

    def test_the_report_names_the_places_each_class_joins_and_those_it_does_not(self) -> None:
        report = (self.root / "assets/scenarios/ireland-768/network-report.md").read_text()
        self.assertIn("## Shores refused\n- none\n", report)
        self.assertIn(
            "bank node 268: landing 214, crossing stretch 260 from end, right bank, shore (379, 522), approach 0 m; barge 20, currach 14",
            report,
        )
        self.assertIn("stretch 260: landings 214, 163; barge crosses; currach crosses", report)
        self.assertEqual(len(self.graph["landing"]), 213)
        self.assertEqual(self.graph["next_landing_id"], 215)
        section = report.split("## Places joined by land and water\n")[1]
        lines = section.splitlines()
        self.assertEqual(lines[0], "- barge: 118 of 125 places")
        self.assertTrue(lines[1].startswith("  - joined: aghaboe, ahenny, "))
        self.assertEqual(
            lines[2],
            "  - not joined: inishbofin, inishkea_north, inishmurray, killeany, rechru, "
            "skellig_michael, tory",
        )
        self.assertEqual(lines[3], "- currach: 125 of 125 places")
        self.assertEqual(lines[5], "  - not joined: none")
        # Every joined place is a scenario id and the two lists together are the 125 places.
        places = {n["place"] for n in self.graph["node"] if n["kind"] == "place"}
        for joined, missing in ((lines[1], lines[2]), (lines[4], lines[5])):
            ids = set(joined.split(": ", 1)[1].split(", "))
            ids |= set(missing.split(": ", 1)[1].split(", ")) - {"none"}
            self.assertEqual(ids, places)

    def test_the_stored_network_is_format_4_and_binds_the_files_it_was_built_from(self) -> None:
        import hashlib  # noqa: PLC0415  # The recorded hashes are of the files themselves.

        scenario = self.root / "assets/scenarios/ireland-768"
        for field, path in (
            ("terrain_sha256", self.root / "assets/map/ireland/terrain.png"),
            ("rivers_sha256", self.root / "assets/map/ireland/rivers.toml"),
            ("sea_distance_sha256", scenario / "sea_distance.png"),
        ):
            self.assertEqual(self.graph[field], hashlib.sha256(path.read_bytes()).hexdigest())
        self.assertEqual(self.graph["format"], 4)
        self.assertEqual([c["id"] for c in self.graph["water_class"]], ["barge", "currach"])
        self.assertEqual([b["name"] for b in self.graph["river_break"]], ["Assaroe", "Doonass"])
        self.assertEqual(self.graph.get("mark", []), [])

    def dry_adjacency(self, tidal: bool) -> defaultdict[_Node, set[_Node]]:
        """The nodes joined by land: stretches that need no boat (a ford at each wide crossing), tidal ones only when `tidal`."""
        adjacency: defaultdict[_Node, set[_Node]] = defaultdict(set)
        for stretch in self.graph["stretch"]:
            by_land = all(c["kind"] == "ford" for c in stretch.get("crossings", []))
            if by_land and (tidal or not stretch["tidal"]):
                adjacency[stretch["from"]].add(stretch["to"])
                adjacency[stretch["to"]].add(stretch["from"])
        return adjacency

    @staticmethod
    def reached(adjacency: defaultdict[_Node, set[_Node]], start: _Node) -> set[_Node]:
        seen, todo = {start}, [start]
        while todo:
            for nxt in adjacency[todo.pop()] - seen:
                seen.add(nxt)
                todo.append(nxt)
        return seen

    def places(self) -> dict[str, int]:
        return {n["place"]: n["id"] for n in self.graph["node"] if n["kind"] == "place"}

    def joined_places(self, number: int) -> set[str]:
        """The places joined to the mainland's largest piece of land by land, then by water for one class (counted afresh)."""
        adjacency = self.dry_adjacency(tidal=True)
        for landing in self.graph["landing"]:
            if landing["bodies"][number] >= 0:
                adjacency[landing["node"]].add(("body", landing["bodies"][number]))
                adjacency[("body", landing["bodies"][number])].add(landing["node"])
        boat = self.graph["water_class"][number]["id"]
        for strait in self.graph["strait"]:
            if boat in strait["classes"]:
                adjacency[strait["from"]].add(strait["to"])
                adjacency[strait["to"]].add(strait["from"])
        places = self.places()
        mainland = self.reached(adjacency, places["armagh"])
        return {place for place, node in places.items() if node in mainland}

    def test_all_125_places_are_joined_for_the_currach_and_the_barge_leaves_seven_out(self) -> None:
        places = self.places()
        self.assertEqual(len(places), 125)
        barge, currach = self.joined_places(0), self.joined_places(1)
        self.assertEqual(
            sorted(set(places) - barge),
            [
                "inishbofin",
                "inishkea_north",
                "inishmurray",
                "killeany",
                "rechru",
                "skellig_michael",
                "tory",
            ],
        )
        self.assertEqual((len(currach), len(barge)), (125, 118))
        # The committed report says the same.
        report = (self.root / "assets/scenarios/ireland-768/network-report.md").read_text()
        self.assertIn("- currach: 125 of 125 places", report)
        self.assertIn("- barge: 118 of 125 places", report)

    def test_by_land_alone_every_offshore_place_is_cut_off_and_only_the_tidal_stretches_join_two(
        self,
    ) -> None:
        places = self.places()
        access = {a["place"]: a for a in self.graph["access"]}
        offshore = {p for p, a in access.items() if a["quality"] == "offshore"}
        tidal_places = set(access) - offshore
        self.assertEqual(
            (len(offshore), sorted(tidal_places)), (22, ["illaunloughan", "inishkeel"])
        )
        armagh = places["armagh"]
        with_tidal = self.reached(self.dry_adjacency(tidal=True), armagh)
        without = self.reached(self.dry_adjacency(tidal=False), armagh)
        self.assertFalse({places[p] for p in offshore} & with_tidal)
        for place in tidal_places:
            self.assertIn(places[place], with_tidal, place)
            self.assertNotIn(places[place], without, place)

    def test_killeanys_road_reaches_its_landing_node_whose_currach_sea_landing_shares_its_body(
        self,
    ) -> None:
        places = self.places()
        access = {a["place"]: a for a in self.graph["access"]}
        landing_node = access["killeany"]["landing"]
        node = next(n for n in self.graph["node"] if n["id"] == landing_node)
        self.assertEqual(node["cell"], [163, 531])
        self.assertIn(landing_node, self.reached(self.dry_adjacency(tidal=True), places["armagh"]))
        currach_bodies = self.bodies("killeany", "place", 1)
        self.assertTrue(
            any(
                x.get("cell") is not None
                and self.kinds[x["cell"][1]][x["cell"][0]] == "sea"
                and x["bodies"][1] in currach_bodies
                for x in self.graph["landing"]
                if x["node"] == landing_node
            )
        )

    def test_ten_places_have_a_strait_and_no_other_place_has_one(self) -> None:
        self.assertEqual(
            sorted(s["place"] for s in self.graph["strait"]),
            [
                "church_island_currane",
                "church_island_valentia",
                "devenish",
                "hare_island",
                "illaunloughan",
                "inisfallen",
                "inishkeel",
                "inishmacsaint",
                "nendrum",
                "scattery",
            ],
        )
        self.assertTrue(
            all(
                s["length_m"] == _STRAIT_M and s["classes"] == ["barge", "currach"]
                for s in self.graph["strait"]
            )
        )

    def test_each_of_the_24_mainland_landing_nodes_has_a_landing_or_a_strait(self) -> None:
        straits = {s["place"] for s in self.graph["strait"]}
        landing_nodes = {x["node"] for x in self.graph["landing"]}
        self.assertEqual(len(self.graph["access"]), 24)
        for access in self.graph["access"]:
            self.assertTrue(
                access["landing"] in landing_nodes or access["place"] in straits, access["place"]
            )
        marsh = {
            "church_island_valentia",
            "inis_patraic",
            "inishkeel",
            "inishmurray",
            "killeany",
            "nendrum",
            "rechru",
            "spike_island",
            "tory",
        }
        by_place = {a["place"]: a["landing"] for a in self.graph["access"]}
        self.assertTrue(marsh <= set(by_place))
        for place in marsh - {"inishkeel", "nendrum", "church_island_valentia"}:
            self.assertIn(by_place[place], landing_nodes, place)

    def test_seven_island_places_share_a_barge_body_with_their_mainland_landing_and_seven_do_not(
        self,
    ) -> None:
        joined = [
            "white_island",
            "iniscealtra",
            "inchbofin",
            "inchcleraun",
            "inis_patraic",
            "spike_island",
            "inishglora",
        ]
        apart = [
            "inishkea_north",
            "rechru",
            "inishbofin",
            "inishmurray",
            "tory",
            "skellig_michael",
            "killeany",
        ]
        for place in joined:
            self.assertTrue(
                self.bodies(place, "place", 0) & self.bodies(place, "landing", 0), place
            )
        for place in apart:
            self.assertFalse(
                self.bodies(place, "place", 0) & self.bodies(place, "landing", 0), place
            )

    def test_the_barges_sea_is_11285_cells_in_23_pieces_and_the_largest_is_10416(self) -> None:
        sea = {
            (x, y)
            for y, row in enumerate(self.layer)
            for x, value in enumerate(row)
            if value <= _BARGE_REACH_M and self.kinds[y][x] == "sea"
        }
        self.assertEqual(len(sea), 11_285)
        pieces = self.pieces(sea)
        self.assertEqual((len(pieces), max(map(len, pieces))), (23, 10_416))
        self.assertEqual(
            sum(1 for row in self.layer for v in row if v <= _CURRACH_REACH_M and v != _LAYER_LAND),
            52_693,
        )

    @staticmethod
    def pieces(cells: set[tuple[int, int]]) -> list[set[tuple[int, int]]]:
        seen: set[tuple[int, int]] = set()
        result = []
        for start in sorted(cells):
            if start in seen:
                continue
            piece, stack = {start}, [start]
            seen.add(start)
            while stack:
                x, y = stack.pop()
                for nxt in ((x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)):
                    if nxt in cells and nxt not in seen:
                        seen.add(nxt)
                        piece.add(nxt)
                        stack.append(nxt)
            result.append(piece)
        return result

    def test_the_largest_piece_is_a_ring_round_the_island_and_holds_twelve_cells_apart(  # noqa: PLR0912  # The ring, its winding and the twelve removals are one statement.
        self,
    ) -> None:
        usable = {
            (x, y)
            for y, row in enumerate(self.layer)
            for x, value in enumerate(row)
            if self.kinds[y][x] == "lake" or (self.kinds[y][x] == "sea" and value <= _BARGE_REACH_M)
        }

        def moves(cell: tuple[int, int], within: set[tuple[int, int]]) -> list[tuple[int, int]]:
            x, y = cell
            found = [c for c in ((x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)) if c in within]
            found += [
                (x + dx, y + dy)
                for dx, dy in ((1, 1), (1, -1), (-1, 1), (-1, -1))
                if (x + dx, y + dy) in within and (x + dx, y) in within and (x, y + dy) in within
            ]
            return found

        seen: set[tuple[int, int]] = set()
        big: set[tuple[int, int]] = set()
        for start in sorted(usable):
            if start in seen:
                continue
            piece, stack = {start}, [start]
            seen.add(start)
            while stack:
                for nxt in moves(stack.pop(), usable):
                    if nxt not in seen:
                        seen.add(nxt)
                        piece.add(nxt)
                        stack.append(nxt)
            if len(piece) > len(big):
                big = piece
        self.assertEqual(len(big & {c for c in usable if self.kinds[c[1]][c[0]] == "sea"}), 10_416)
        centre = (Fraction(400) + Fraction(1, 2), Fraction(530) + Fraction(1, 2))
        ray = centre[1] + Fraction(1, 4)

        def crossing(a: tuple[int, int], b: tuple[int, int]) -> int:
            ya, yb = a[1] + Fraction(1, 2), b[1] + Fraction(1, 2)
            if (ya < ray) == (yb < ray):
                return 0
            x = a[0] + Fraction(1, 2) + (ray - ya) / (yb - ya) * (b[0] - a[0])
            return 0 if x <= centre[0] else (1 if yb > ya else -1)

        start = min(big)
        seen_states = {(start, 0)}
        stack2 = [(start, 0)]
        winding = 0
        while stack2 and not winding:
            cell, turns = stack2.pop()
            for nxt in moves(cell, big):
                state = (nxt, turns + crossing(cell, nxt))
                if state not in seen_states:
                    seen_states.add(state)
                    stack2.append(state)
                    if nxt == start and state[1]:
                        winding = state[1]
        self.assertNotEqual(winding, 0)
        witnesses = (
            (476, 37),
            (649, 88),
            (663, 338),
            (646, 567),
            (603, 761),
            (405, 825),
            (183, 923),
            (37, 790),
            (115, 496),
            (86, 364),
            (135, 283),
            (290, 182),
        )
        for cell in witnesses:
            self.assertIn(cell, big)
        # With the piece's cells within six cells of any one of them taken away, the other eleven are still joined: by distance in
        # a circle and in a square, the spec saying "within six cells" of a cell and not which.
        for witness in witnesses:
            others = [cell for cell in witnesses if cell != witness]
            for square in (False, True):
                near = {
                    cell
                    for cell in big
                    if (
                        max(abs(cell[0] - witness[0]), abs(cell[1] - witness[1])) <= _WITHIN_CELLS
                        if square
                        else (cell[0] - witness[0]) ** 2 + (cell[1] - witness[1]) ** 2
                        <= _WITHIN_CELLS**2
                    )
                }
                rest = big - near
                joined = {others[0]}
                todo = [others[0]]
                while todo:
                    for nxt in moves(todo.pop(), rest):
                        if nxt not in joined:
                            joined.add(nxt)
                            todo.append(nxt)
                self.assertTrue(set(others) <= joined, (witness, square))

    def test_the_erne_and_the_shannon_are_different_bodies_above_and_below_their_breaks(
        self,
    ) -> None:
        cells = len(self.kinds) * len(self.kinds[0])
        width = len(self.kinds[0])
        joints, reaches = self.graph["joint"], {r["id"]: r for r in self.graph["reach"]}
        for number, item in enumerate(self.graph["water_class"]):
            sets = network._Sets(cells + len(joints))

            def open_cell(x: int, y: int, reach: int = item["reach_m"]) -> bool:
                return (
                    0 <= y < len(self.kinds)
                    and 0 <= x < width
                    and (
                        self.kinds[y][x] == "lake"
                        or (self.kinds[y][x] == "sea" and self.layer[y][x] <= reach)
                    )
                )

            for y in range(len(self.kinds)):
                for x in range(width):
                    if open_cell(x, y):
                        if open_cell(x + 1, y):
                            sets.union(y * width + x, y * width + x + 1)
                        if open_cell(x, y + 1):
                            sets.union(y * width + x, (y + 1) * width + x)
            for reach in self.graph["reach"]:
                if reach["usable"]:
                    sets.union(cells + reach["from"], cells + reach["to"])
            for join in self.graph["water_join"]:
                if "to_reach" in join:
                    sets.union(
                        cells + reaches[join["reach"]]["to"],
                        cells + reaches[join["to_reach"]]["from"],
                    )
                elif item["id"] in join["classes"]:
                    sets.union(
                        cells + reaches[join["reach"]]["from"],
                        join["cell"][1] * width + join["cell"][0],
                    )
            for item_break in self.graph["river_break"]:
                self.assertNotEqual(
                    sets.find(cells + item_break["above"]),
                    sets.find(cells + item_break["below"]),
                    (number, item_break),
                )


class RoadsideReportTests(unittest.TestCase):
    """Rule 22: the road stretches beside usable water at an allowed shore away from any node, where nothing can embark."""

    @staticmethod
    def gap(
        rows: list[str],
        rivers: list[dict[str, Any]],
        *,
        node_cells: tuple[tuple[int, int], tuple[int, int]] = ((0, 1), (2, 1)),
        tidal: bool = False,
    ) -> list[str]:
        cells = [(node_cells[0][0], 1), (1, 1), (node_cells[1][0], 1)]
        graph = water_graph(
            [(1, "junction", node_cells[0], None), (2, "junction", node_cells[1], None)],
            stretches=[
                {
                    "id": 10,
                    "from": 1,
                    "to": 2,
                    "tidal": tidal,
                    "cells": [list(c) for c in cells],
                }
            ],
        )
        graph, plan = work_water(water_context(rows, rivers), graph)
        report = network.water_report(graph, plan)
        start = report.index("## Roads beside usable water with no node") + 1
        end = next((i for i in range(start, len(report)) if not report[i]), len(report))
        section: list[str] = report[start:end]
        return section

    def test_an_allowed_lakeside_is_listed(self) -> None:
        self.assertEqual(self.gap([".l.", "...", "..."], []), ["- stretch 10: cell (1, 1)"])

    def test_a_usable_river_run_in_the_middle_cell_is_listed(self) -> None:
        river = survey("r-1", [(1.1, 1.25), (1.9, 1.25)])
        self.assertEqual(self.gap(["...", "...", "..."], [river]), ["- stretch 10: cell (1, 1)"])

    def test_a_marsh_shore_is_not_listed(self) -> None:
        self.assertEqual(self.gap([".l.", ".m.", "..."], []), ["- none"])

    def test_a_high_shore_is_not_listed(self) -> None:
        self.assertEqual(self.gap([".l.", ".h.", "..."], []), ["- none"])

    def test_a_marsh_cell_with_a_river_run_is_not_listed(self) -> None:
        river = survey("r-1", [(1.1, 1.25), (1.9, 1.25)])
        self.assertEqual(self.gap(["...", ".m.", "..."], [river]), ["- none"])

    def test_the_cell_of_a_node_and_a_tidal_stretch_are_not_listed(self) -> None:
        self.assertEqual(
            self.gap([".l.", "...", "..."], [], node_cells=((1, 1), (2, 1))), ["- none"]
        )
        self.assertEqual(self.gap([".l.", "...", "..."], [], tidal=True), ["- none"])
