"""Tests of the generator of scratch scenarios with several copies of one country (CK-648)."""

import contextlib
import importlib.util
import io
import json
import shutil
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path
from types import ModuleType
from typing import Any, ClassVar
from unittest import mock

import numpy as np

HUB = Path(__file__).resolve().parents[1]


def load(root: Path) -> ModuleType:
    spec = importlib.util.spec_from_file_location(
        "scenario_copies", root / "tools/scenario_copies.py"
    )
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


tool = load(HUB)

IRELAND = HUB / "assets/scenarios/ireland-768"
MAP = HUB / "assets/map/ireland"
DOCUMENTS = (
    "scenario.toml",
    "locations.toml",
    "economy.toml",
    "houses.toml",
    "ireland-768.toml",
    "ireland-768-load.toml",
)


class ShippedScenario(unittest.TestCase):
    folder: ClassVar[tempfile.TemporaryDirectory[str]]
    roots: ClassVar[dict[int, Path]]

    @classmethod
    def setUpClass(cls) -> None:
        cls.folder = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.folder.cleanup)
        cls.roots = {copies: Path(cls.folder.name) / str(copies) for copies in (1, 2)}
        for copies, root in cls.roots.items():
            tool.generate(IRELAND, copies, root)

    def document(self, copies: int, name: str) -> dict[str, Any]:
        path = self.roots[copies] / "scenarios/ireland-768" / name
        return tomllib.loads(path.read_text())

    def layer(self, copies: int, name: str) -> Any:  # noqa: ANN401  # Layers differ in shape and type.
        return tool.read_png(self.roots[copies] / name)

    def test_one_copy_is_the_shipped_scenario(self) -> None:
        for name in DOCUMENTS:
            self.assertEqual(self.document(1, name), tool.read_toml(IRELAND / name), name)
        home, chart = self.roots[1] / "scenarios/ireland-768", self.roots[1] / "map/ireland"
        for name in ("map.toml", "rivers.toml", "terrain.toml", "location_kinds.toml"):
            self.assertEqual(tool.read_toml(chart / name), tool.read_toml(MAP / name), name)
        for name in tool.read_toml(MAP / "map.toml")["layers"].values():
            if name.endswith(".png"):
                np.testing.assert_array_equal(
                    tool.read_png(chart / name), tool.read_png(MAP / name)
                )
        # The tool's own writer and count of the waters give the shipped file, save the hashes of the files written anew.
        lines = [
            [line for line in (at / "roads.toml").read_text().splitlines() if "_sha256" not in line]
            for at in (home, IRELAND)
        ]
        self.assertEqual(*lines)

    def test_every_id_is_its_copys_own_and_every_reference_stays_in_its_copy(self) -> None:
        def second(ids: list[str]) -> set[str]:
            self.assertEqual(len(ids), len(set(ids)))
            own = {i for i in ids if i.endswith("_c2")}
            self.assertEqual({i.removesuffix("_c2") for i in own}, set(ids) - own)
            return own

        places = second([p["id"] for p in self.document(2, "locations.toml")["location"]])
        economy = self.document(2, "economy.toml")
        for table in ("places", "nobles", "stone_built", "horses_always"):
            self.assertLessEqual(second(list(economy[table])), places, table)
        contracts = economy["opening_contracts"]
        self.assertEqual(sum(c["place"] in places for c in contracts), len(contracts) // 2)

        houses = self.document(2, "houses.toml")
        own_houses, own_subhouses = second(list(houses["house"])), second(list(houses["subhouse"]))
        for key, subhouse in houses["subhouse"].items():
            self.assertEqual(key in own_subhouses, subhouse["house"] in own_houses)
        load = self.document(2, "ireland-768-load.toml")
        people = second([f["key"] for f in load["figure"] + load["dead_parent"]])
        second([slot["key"] for slot in load["slot"]])
        known = places | own_houses | own_subhouses | people
        for table, name in (
            ("figure", "key"),
            ("dead_parent", "key"),
            ("strand", "a"),
            ("slot", "key"),
        ):
            for item in load[table]:
                for field in {*tool.FIGURE_IDS, "a", "b"} & set(item):
                    if item[field]:
                        copy = item[name].endswith("_c2")
                        self.assertEqual(
                            copy, item[field] in known, f"{table} {item[name]} {field}"
                        )
        researched = self.document(2, "ireland-768.toml")
        self.assertEqual(
            [f["key"] for f in researched["figure"]], [f["key"] for f in load["figure"]]
        )
        for figure in researched["figure"]:
            self.assertEqual(figure["key"] in people, figure["location"] in places)

    def test_the_second_copy_is_the_first_moved_along_its_rows_with_sea_between(self) -> None:
        pitch, width = tool.PITCH_CELLS, tool.read_toml(MAP / "map.toml")["crop"]["width"]
        for name in ("map/ireland/elevation.png", "map/ireland/terrain.png"):
            layer = self.layer(2, name)
            np.testing.assert_array_equal(layer[:, :width], layer[:, pitch:])
        terrain = self.layer(2, "map/ireland/terrain.png")
        sea, _ = tool.sea_and_lake(terrain, tool.read_toml(MAP / "terrain.toml"))
        self.assertTrue(sea[:, width:pitch].all())
        distance = self.layer(2, "scenarios/ireland-768/sea_distance.png")
        furthest = max(boat["reach_m"] for boat in self.document(2, "roads.toml")["water_class"])
        self.assertGreater(distance[:, width - 1 : pitch + 1].min(), furthest)

        places = self.document(2, "locations.toml")["location"]
        half = len(places) // 2
        for first, second in zip(places[:half], places[half:], strict=True):
            self.assertEqual(first["lat"], second["lat"])
            east = np.radians(second["lon"] - first["lon"]) * tool.MERCATOR_RADIUS_METRES
            self.assertAlmostEqual(east / tool.CELL_METRES, pitch, places=6)

    def test_the_networks_of_two_copies_share_no_number_and_no_water(self) -> None:
        graph = self.document(2, "roads.toml")
        shipped = tool.read_toml(IRELAND / "roads.toml")
        pitch = tool.PITCH_CELLS
        nodes = {node["id"]: node["cell"][0] >= pitch for node in graph["node"]}
        self.assertEqual(len(nodes), 2 * len(shipped["node"]))
        for stretch in graph["stretch"]:
            copies = {nodes[stretch["from"]], nodes[stretch["to"]]}
            copies |= {x >= pitch for x, _ in stretch["cells"]}
            self.assertEqual(len(copies), 1, stretch["id"])
        joints = [joint["cell"][0] >= pitch for joint in graph["joint"]]
        for reach in graph["reach"]:
            self.assertEqual(joints[reach["from"]], joints[reach["to"]])
        self.assertEqual(
            [boat["bodies"] for boat in graph["water_class"]],
            [2 * boat["bodies"] for boat in shipped["water_class"]],
        )
        for number in range(len(graph["water_class"])):
            bodies: dict[int, set[bool]] = {}
            for landing in graph["landing"]:
                bodies.setdefault(landing["bodies"][number], set()).add(nodes[landing["node"]])
            bodies.pop(-1, None)
            self.assertTrue(all(len(copies) == 1 for copies in bodies.values()))

    def test_the_record_names_the_source_and_the_size(self) -> None:
        record = json.loads((self.roots[2] / "copies.json").read_text())
        self.assertEqual((record["copies"], record["locations"]), (2, 250))
        self.assertEqual(record["crop"], [tool.PITCH_CELLS + 744, 959])
        locations = tool.sha256((IRELAND / "locations.toml").read_bytes())
        self.assertEqual(record["source_sha256"]["locations.toml"], locations)


class Refusals(unittest.TestCase):
    def test_a_count_the_map_loader_cannot_hold_is_refused_with_the_most_that_fit(self) -> None:
        self.assertEqual(tool.crop_width(744, 8, 1040), 8024)
        for copies, cause in ((9, "at most 8 copies fit"), (0, "at least 1")):
            with tempfile.TemporaryDirectory() as folder:
                out, said = Path(folder) / "new", io.StringIO()
                with contextlib.redirect_stderr(said):
                    status = tool.main(["--copies", str(copies), "--out", str(out)])
                self.assertEqual(status, 1)
                self.assertIn(cause, said.getvalue())
                self.assertFalse(out.exists())

    def test_the_result_goes_to_a_new_folder_in_scratch_and_nowhere_else(self) -> None:
        with tempfile.TemporaryDirectory() as folder:
            home = Path(folder).resolve()
            scratch, project, disk = home / "scratch", home / "project", home / "disk"
            for made in (scratch, project / "assets", project / "saves", disk):
                made.mkdir(parents=True)
            # The project's prepared games lie on another disk, and a scratch folder has a link into the project.
            (project / "prepared").symlink_to(disk)
            (scratch / "link").symlink_to(project)
            before = sorted(home.rglob("*"))
            with mock.patch.object(tool, "scratch_folders", return_value=[scratch]):
                for out in (
                    project / "assets/new",
                    project / "saves/new",
                    project / "prepared/new",
                    disk / "new",
                    scratch / "link/saves/new",
                    scratch / "link/prepared/new",
                    scratch / "../project/saves/new",
                ):
                    said = io.StringIO()
                    with contextlib.redirect_stderr(said):
                        status = tool.main(["--copies", "1", "--out", str(out)])
                    self.assertEqual(status, 1, out)
                    self.assertIn(f"must be a new folder in {scratch}", said.getvalue())
                    self.assertEqual(sorted(home.rglob("*")), before, out)
                with self.assertRaisesRegex(ValueError, "already exists"):
                    tool.generate(IRELAND, 1, scratch)
                self.assertEqual(tool.output_folder(scratch / "deep/new"), scratch / "deep/new")

    def test_scratch_is_the_systems_temporary_directory(self) -> None:
        for folder in (Path(tempfile.gettempdir()), Path("/private/tmp")):
            out = folder / "ck648-never-made" / "new"
            self.assertEqual(tool.output_folder(out), out.resolve())
            self.assertFalse(out.parent.exists())
        with self.assertRaisesRegex(ValueError, "is not scratch"):
            tool.output_folder(Path.home() / "ck648-never-made")

    def test_the_network_tool_is_read_without_leaving_its_bytecode(self) -> None:
        with (
            tempfile.TemporaryDirectory() as folder,
            mock.patch.object(sys, "dont_write_bytecode", False),
            mock.patch.object(sys, "pycache_prefix", None),
        ):
            root = Path(folder)
            for name in ("tools/scenario_copies.py", "assets/map/ireland/network.py"):
                (root / name).parent.mkdir(parents=True)
                shutil.copyfile(HUB / name, root / name)
            fresh = load(root)
            # An ordinary import, as the tool's own just was, does leave it.
            self.assertTrue((root / "tools/__pycache__").is_dir())
            self.assertTrue(callable(fresh.network_tool().dump_roads))
            left = [path.name for path in (root / "assets/map/ireland").iterdir()]
            self.assertEqual(left, ["network.py"])

    def test_a_field_that_may_hold_an_unknown_reference_is_refused(self) -> None:
        graph = tool.read_toml(IRELAND / "roads.toml")
        graph["strait"][0]["ferryman"] = "colman"
        with self.assertRaisesRegex(ValueError, "strait: unknown ferryman"):
            tool.network(graph, 2, tool.PITCH_CELLS)
        with self.assertRaisesRegex(ValueError, "economy.toml: unknown markets"):
            tool.economy({"markets": ["cork"]}, 2)
        with self.assertRaisesRegex(ValueError, "figure: unknown foster_father"):
            tool.figures({"figure": [{"key": "aed", "foster_father": "niall"}]}, 2)

    def test_copies_that_would_overlap_are_refused(self) -> None:
        with self.assertRaisesRegex(ValueError, "overlap"):
            tool.spread(np.zeros((2, 5)), 2, 5)


if __name__ == "__main__":
    unittest.main()
