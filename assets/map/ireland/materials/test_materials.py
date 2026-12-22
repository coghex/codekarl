"""Small deterministic boundary witnesses for material derivation."""

import hashlib
import sqlite3
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path
from types import SimpleNamespace

import numpy as np
import shapely
from PIL import Image
from shapely import Point, box

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from classify_bedrock import choose_fields, classify
from derive_materials import (
    CELL_M,
    HALF_WORLD_M,
    PolygonClasses,
    _report,
    _sample_row,
    apply_bog_deposits,
    apply_edits,
    classify_drainage,
    decode,
    drainage_wet,
    encode,
    ground_scale_for_row,
    iron_lift,
    iron_values,
    piece_paths,
    reach_grids,
    read_iron_sites,
    review_bog_candidates,
    weighted,
)


class MaterialDerivationTests(unittest.TestCase):
    def test_drainage_tiles_cover_the_grid_once_and_match_hashes(self) -> None:
        palette = {
            "white": [255, 255, 255],
            "well": [137, 205, 102],
            "imperfect": [191, 208, 217],
            "poor": [128, 162, 179],
            "very_poor": [32, 91, 121],
            "peat": [168, 112, 0],
            "alluvium": [255, 211, 127],
            "made": [0, 255, 255],
        }
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            tiles = []
            for index, colour in enumerate((palette["very_poor"], palette["white"])):
                path = root / f"{index}.png"
                Image.fromarray(np.full((8, 8, 3), colour, dtype=np.uint8)).save(path)
                tiles.append(
                    {
                        "extract": path.name,
                        "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
                        "cell_range": [index, 0, index + 1, 1],
                    }
                )
            crop = SimpleNamespace(width=2, height=1)
            data = {"palette": palette, "tiles": tiles}
            self.assertEqual(drainage_wet(root, crop, data).tolist(), [[64, 0]])
            with self.assertRaisesRegex(ValueError, "overlap"):
                drainage_wet(root, crop, {**data, "tiles": [tiles[0], tiles[0], tiles[1]]})
            with self.assertRaisesRegex(ValueError, "cover"):
                drainage_wet(root, crop, {**data, "tiles": tiles[:1]})
            with self.assertRaisesRegex(ValueError, "checksum"):
                drainage_wet(root, crop, {**data, "tiles": [{**tiles[0], "sha256": "0"}, tiles[1]]})

    def test_wet_soil_threshold_and_unknown_colour(self) -> None:
        white, well, poor, very_poor, alluvium = (
            (255, 255, 255),
            (137, 205, 102),
            (128, 162, 179),
            (32, 91, 121),
            (255, 211, 127),
        )
        palette = {
            "white": white,
            "well": well,
            "poor": poor,
            "very_poor": very_poor,
            "alluvium": alluvium,
        }
        pixels = np.full((8, 56, 3), 255, dtype=np.uint8)
        pixels[:, :40] = well
        pixels[:4, 8:16] = very_poor
        pixels[:4, 16:24] = very_poor
        pixels[3, 16] = well
        pixels[:, 24:32] = poor
        pixels[:, 32:40] = alluvium
        pixels[:, 40:48] = (226, 37, 132)
        palette["water2"] = (226, 37, 132)
        counts = classify_drainage(pixels, palette, "fixture.png")
        self.assertEqual(counts.tolist(), [[0, 32, 31, 0, 0, 0, 0]])
        land = np.ones((1, 7), dtype=bool)
        empty = np.zeros((1, 7), dtype=np.uint16)
        self.assertEqual(
            iron_values(empty, empty, (~land, land), counts).tolist(),
            [[0, 450, 0, 0, 0, 0, 0]],
        )
        pixels[1, 2] = (154, 191, 173)
        with self.assertRaisesRegex(ValueError, r"fixture.png.*\(2, 1\).*(154, 191, 173)"):
            classify_drainage(pixels, palette, "fixture.png")

    def test_lift_uses_rules_before_deposits_or_edits_and_rejects_zero_counts(self) -> None:
        land = np.ones((1, 10), dtype=bool)
        rules = np.array([[450, 450, 450, 0, 0, 0, 0, 0, 0, 0]], dtype=np.uint16)
        deposits = [(0, 0), (0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0), (7, 0), (8, 0)]
        report, passed = iron_lift(decode(encode(rules)), land, deposits)
        self.assertTrue(passed)
        self.assertEqual(
            (report["land_cells"], report["land_hit"], report["deposits"], report["deposits_hit"]),
            (10, 3, 10, 4),
        )
        self.assertFalse(
            iron_lift(decode(encode(rules)), land, [(0, 0), (1, 0), (2, 0), *deposits[4:]])[1]
        )
        no_ore, passed = iron_lift(np.zeros((1, 10), dtype=np.uint16), land, deposits)
        self.assertFalse(passed)
        self.assertIsNone(no_ore["lift"])
        no_deposits, passed = iron_lift(decode(encode(rules)), land, [])
        self.assertFalse(passed)
        self.assertIsNone(no_deposits["lift"])
        no_land, passed = iron_lift(decode(encode(rules)), np.zeros_like(land), deposits)
        self.assertFalse(passed)
        self.assertIsNone(no_land["lift"])
        self.assertEqual(no_land["land_cells"], 0)

    def test_bog_candidates_match_reviewed_deposits_and_exclusions(self) -> None:
        source = [
            (["1", "PLACE", "bog", "iron ore", "", ""], Point(1, 2)),
            (["2", "FURNACE", "bog-iron brought here", "", "", ""], Point(3, 4)),
            (["3", "MINE", "haematite", "", "", ""], Point(5, 6)),
        ]
        reviews = [
            {"minlocno": 1, "verdict": "deposit", "reason": "in ground"},
            {"minlocno": 2, "verdict": "excluded", "reason": "furnace"},
        ]
        candidates = review_bog_candidates(source, reviews)
        self.assertEqual(
            [(row["id"], row["verdict"]) for row in candidates], [(1, "deposit"), (2, "excluded")]
        )
        with self.assertRaisesRegex(ValueError, "2"):
            review_bog_candidates(source, reviews[:1])
        with self.assertRaisesRegex(ValueError, "3"):
            review_bog_candidates(
                source, [*reviews, {"minlocno": 3, "verdict": "deposit", "reason": "invalid"}]
            )

    def test_edits_replace_values_and_reject_invalid_entries(self) -> None:
        derived = {"iron_ore": np.zeros((1, 2), dtype=np.uint16)}
        land = np.array([[True, False]])
        crop = SimpleNamespace(cell_of=lambda lat, lon: (0, 0))
        edit = {"layer": "iron_ore", "x": 0, "y": 0, "value": 450, "evidence": "excavation"}
        edited, applied = apply_edits(derived, land, crop, [edit])
        self.assertEqual(derived["iron_ore"][0, 0], 0)
        self.assertEqual(int(encode(edited["iron_ore"])[0, 0]), 114)
        self.assertEqual((applied[0]["derived"], applied[0]["edited"]), (0, 450))
        lift, passed = iron_lift(decode(encode(derived["iron_ore"])), land, [(0, 0)])
        self.assertFalse(passed)
        self.assertEqual(lift["land_hit"], 0)
        for bad in ([{**edit, "evidence": ""}], [edit, edit], [{**edit, "x": 1}]):
            with self.assertRaises(ValueError):
                apply_edits(derived, land, crop, bad)

    def test_report_shows_edits_but_history_gate_uses_derived_values(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "assets/map/ireland"
            root.mkdir(parents=True)
            scenario = root.parent.parent / "scenarios/ireland-768"
            scenario.mkdir(parents=True)
            (scenario / "locations.toml").write_text('[[location]]\nkind="cashel"\nlat=0\nlon=0\n')
            (root / "location_kinds.toml").write_text("[[kind]]\ncatchment_m=[2500]\n")
            crop = SimpleNamespace(
                origin=(22436, 14979),
                cell_of=lambda lat, lon: (0, 0),
                centres=lambda: (np.array([[-7.4, -6.4]]), np.array([[53.4, 53.0]])),
            )
            land = np.ones((1, 2), dtype=bool)
            before = {
                "fieldstone": np.full((1, 2), 500, dtype=np.uint16),
                "limestone": np.array([[1000, 0]], dtype=np.uint16),
                "iron_ore": np.zeros((1, 2), dtype=np.uint16),
            }
            edit = {"layer": "iron_ore", "x": 0, "y": 0, "value": 450, "evidence": "excavation"}
            after, applied = apply_edits(before, land, crop, [edit])
            decoded_before = {name: decode(encode(layer)) for name, layer in before.items()}
            decoded_after = {name: decode(encode(layer)) for name, layer in after.items()}
            sites = [
                {"name": name, "latitude": 0, "longitude": 0}
                for name in ("Cush", "Ballyvourney", "Clonfad")
            ]
            report, passed = _report(
                root,
                crop,
                (decoded_before, decoded_after),
                land,
                {
                    "sites": sites,
                    "fallback": np.zeros((1, 2), dtype=np.uint16),
                    "fallback_count": 0,
                    "edits": applied,
                    "coverage": land,
                    "rules_iron": decoded_before["iron_ore"],
                    "deposit_cells": [(0, 0)],
                    "candidates": [],
                },
            )
            self.assertFalse(passed)
            self.assertIn("edit iron_ore (0,0) derived=0 edited=450 evidence=excavation", report)
            self.assertIn("iron lift=undefined", report)
            self.assertIn("iron site=Cush cell=(0,0) reach_2500=False", report)
            self.assertIn("iron=FAIL", report)

    def test_distance_uses_source_row_fixed_point_catchment(self) -> None:
        crop = SimpleNamespace(origin=(22436, 14979))
        centre = (12, 12)
        scale = ground_scale_for_row(crop.origin[1] + centre[1])
        inside = (2500 * 65536) // (839 * scale)
        ore = np.zeros((25, 25), dtype=np.uint16)
        ore[centre[1], centre[0] + inside] = 447
        grids, _ = reach_grids(ore, crop, (2500, 3500, 5000))
        self.assertTrue(grids[0][centre[1], centre[0]])
        ore[centre[1], centre[0] + inside] = 0
        ore[centre[1], centre[0] + inside + 1] = 447
        grids, _ = reach_grids(ore, crop, (2500, 3500, 5000))
        self.assertFalse(grids[0][centre[1], centre[0]])
        self.assertTrue(grids[1][centre[1], centre[0]])
        grids, _ = reach_grids(ore, crop, (3000, 3500, 5000))
        self.assertTrue(grids[0][centre[1], centre[0]])

    def test_deposits_score_derived_not_rules_and_skip_sea(self) -> None:
        crop = SimpleNamespace(origin=(0, 0), width=2, height=1)
        land = np.array([[True, False]])
        rules = np.zeros((1, 2), dtype=np.uint16)
        points = [
            Point(-HALF_WORLD_M + (x + 0.5) * CELL_M, HALF_WORLD_M - 0.5 * CELL_M) for x in (0, 1)
        ]
        candidates = [
            {"id": 1, "point": points[0], "verdict": "deposit"},
            {"id": 2, "point": points[1], "verdict": "deposit"},
            {"id": 3, "point": points[0], "verdict": "excluded"},
        ]
        derived, eligible, rows = apply_bog_deposits(rules, land, crop, candidates)
        self.assertEqual(rules.tolist(), [[0, 0]])
        self.assertEqual(derived.tolist(), [[1000, 0]])
        self.assertEqual(eligible, [(0, 0)])
        self.assertFalse(rows[1]["land"])

    def test_site_extract_requires_both_locators(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "iron_sites.toml"
            path.write_text('[[site]]\niid=1\nname="fixture"\n')
            with self.assertRaisesRegex(ValueError, "fixture.*missing"):
                read_iron_sites(path)

    def test_prepared_lookup_preserves_boundary_and_overlap_rules(self) -> None:
        layer = PolygonClasses.__new__(PolygonClasses)
        layer.scores = np.array([[1], [2]], dtype=np.uint16)
        layer.parents = np.array([0, 1])
        layer.tree = shapely.STRtree([box(0, 0, 2, 2), box(1, 0, 3, 2)])
        shapely.prepare(layer.tree.geometries)
        points = shapely.points([0, 0.5, 1.5, 2.5, 3], [1, 1, 1, 1, 1])
        self.assertEqual(layer.lookup(points).tolist(), [-1, 0, 0, 1, -1])

    def test_the_first_piece_in_the_manifest_wins_an_overlap(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            pieces = []
            for code, shape in (("low", box(0, 0, 2, 2)), ("high", box(1, 0, 3, 2))):
                with sqlite3.connect(root / f"{code}.gpkg") as database:
                    database.execute(
                        "CREATE TABLE gpkg_geometry_columns (table_name TEXT, column_name TEXT)"
                    )
                    database.execute("INSERT INTO gpkg_geometry_columns VALUES ('data', 'geom')")
                    database.execute("CREATE TABLE data (fid INTEGER PRIMARY KEY, code, geom)")
                    blob = b"GP\x00\x01\x00\x00\x00\x00" + shapely.to_wkb(shape)
                    database.execute("INSERT INTO data VALUES (1, ?, ?)", (code, blob))
                database.close()
                pieces.append({"extract": f"{code}.gpkg"})
            points = shapely.points([0.5, 1.5, 2.5], [1, 1, 1])
            for order, expected in ((pieces, [1, 1, 2]), (pieces[::-1], [1, 2, 2])):
                manifest = {"source": [{"id": "other"}, {"id": "quaternary", "piece": order}]}
                paths = piece_paths(root, manifest, "quaternary")
                layer = PolygonClasses(paths, ["code"], {"low": [1], "high": [2]}, 1)
                self.assertEqual(layer.scores[layer.lookup(points), 0].tolist(), expected)

    def test_lithology_mixtures_and_lexicon_precedence(self) -> None:
        self.assertEqual(
            classify("sandstone with subordinate argillaceous rocks and limestone")[0], [600, 333]
        )
        self.assertEqual(classify("chalk and sandstone")[0], [700, 500])
        self.assertEqual(classify("limestone and bauxite-clay")[0], [400, 500])
        self.assertEqual(classify("paragneiss and pebble beds")[0], [300, 0])
        self.assertEqual(classify("massive nodular carbonate")[0], [800, 1000])
        self.assertEqual(classify("metagabbro and orthogneiss")[0], [300, 0])
        self.assertEqual(choose_fields("Sandstone and Shale", "Sandstone", "")[0], [500, 0])
        self.assertEqual(choose_fields("", "Limestone", "")[0], [800, 1000])
        self.assertEqual(classify("volcanic/pyroclastic rock")[0], [400, 0])

    def test_lacustrine_and_tidal_deposits_use_the_specified_classes(self) -> None:
        path = Path(__file__).with_name("classes.toml")
        classes = tomllib.loads(path.read_text())
        self.assertEqual(classes["quaternary"]["TdlMr"][:2], [950, 50])
        self.assertEqual(classes["quaternary"]["Ls"][:2], [100, 50])
        self.assertEqual(classes["ni_superficial"]["ALV-XSZ"][:2], [950, 50])
        self.assertEqual(classes["quaternary"]["GlMar"][:2], [950, 400])
        self.assertEqual(classes["quaternary"]["Mrl"][:2], [100, 50])
        self.assertEqual(classes["quaternary"]["Lc"][3], 0)
        self.assertEqual(classes["ni_superficial"]["ALV-XSZ"][3], 1)

    def test_each_source_class_has_its_own_floored_share(self) -> None:
        scores = np.full((1, 256), 1000, dtype=np.uint16)
        classes = np.full((1, 256), 2, dtype=np.int32)
        classes[0, 0] = 1
        self.assertEqual(weighted(scores, classes).tolist(), [999])

    def test_unknown_source_class_is_an_error(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "source.gpkg"
            with sqlite3.connect(path) as database:
                database.execute(
                    "CREATE TABLE gpkg_geometry_columns (table_name TEXT, column_name TEXT)"
                )
                database.execute("INSERT INTO gpkg_geometry_columns VALUES ('data', 'geom')")
                database.execute("CREATE TABLE data (code TEXT, geom BLOB)")
                blob = b"GP\x00\x01\x00\x00\x00\x00" + shapely.to_wkb(Point(0, 0))
                database.execute("INSERT INTO data VALUES (?, ?)", ("new-class", blob))
            database.close()
            with self.assertRaisesRegex(ValueError, "new-class"):
                PolygonClasses(path, ["code"], {}, 1)

    def test_boundary_encoding_is_the_runtime_threshold(self) -> None:
        byte = encode(np.array([450, 449, 445, 1000]))
        self.assertEqual(byte.tolist(), [114, 114, 113, 255])
        self.assertEqual(decode(byte).tolist(), [447, 447, 443, 1000])

    def test_peat_edge_and_till_neighbour(self) -> None:
        peat = np.array([[0, 0, 0], [0, 1000, 0], [0, 0, 0]])
        till = np.array([[0, 1000, 0], [0, 0, 0], [0, 0, 0]])
        land = np.ones((3, 3), dtype=bool)
        empty = np.zeros((3, 3), dtype=bool)
        values = iron_values(peat, till, (empty, land))
        self.assertEqual(values[1, 1], 900)
        self.assertEqual(values[0, 1], 0)
        till[0, 0] = 1000
        self.assertEqual(iron_values(peat, till, (empty, land))[0, 0], 0)
        all_peat = np.full((3, 3), 1000, dtype=np.uint16)
        self.assertEqual(iron_values(all_peat, till, (empty, land))[1, 1], 600)
        self.assertEqual(int(encode(np.array([600]))[0]), 153)

    def test_marsh_and_peat_interior_keep_their_independent_maxima(self) -> None:
        land = np.ones((3, 3), dtype=bool)
        peat = np.full((3, 3), 1000, dtype=np.uint16)
        till = np.zeros((3, 3), dtype=np.uint16)
        marsh = np.zeros((3, 3), dtype=bool)
        wet = np.zeros((3, 3), dtype=np.uint8)
        wet[1, 1] = 32
        self.assertEqual(iron_values(peat, till, (marsh, land), wet)[1, 1], 600)
        peat[0, 0] = 0
        till[0, 0] = 1000
        marsh[0, 0] = True
        self.assertEqual(iron_values(peat, till, (marsh, land), wet)[0, 0], 900)

    def test_ni_bedrock_without_superficial_is_exposed(self) -> None:
        class Layer:
            def __init__(self, found: bool, scores: list[int]) -> None:
                self.found = found
                self.scores = np.asarray([scores], dtype=np.uint16)
                self.groups = np.array([1], dtype=np.int32)
                self.group_count = 2
                self.keys = np.array(["fixture"])

            def lookup(self, points: np.ndarray) -> np.ndarray:
                return np.full(len(points), 0 if self.found else -1)

        layers = {
            "q": Layer(False, [0, 0, 0, 0, 0]),
            "nq": Layer(False, [0, 0, 0, 0, 0]),
            "b": Layer(False, [0, 0]),
            "nb": Layer(True, [800, 1000]),
            "peat": Layer(False, [0]),
        }
        classes = {"ni_superficial": {"NO_SUPERFICIAL": [50, 1000, 1, 0, 0]}}
        crop = SimpleNamespace(origin=(22436, 14979))
        actual = _sample_row(layers, classes, np.array([0]), 0, crop)
        self.assertEqual([item[0] for item in actual], [50, 1000, 800, 1000, 0, 0, 0])
        layers["nq"] = Layer(True, [0, 50, 0, 0, 1])
        ni_peat = _sample_row(layers, classes, np.array([0]), 0, crop)[5][0]
        peat = np.array([[ni_peat, 0]], dtype=np.uint16)
        self.assertEqual(
            iron_values(
                peat,
                np.zeros_like(peat),
                (np.zeros_like(peat, dtype=bool), np.ones_like(peat, dtype=bool)),
                peat * 0,
            )[0, 0],
            900,
        )
        # The Peat Soils Map takes precedence when it explicitly classifies the same sample as non-peat.
        layers["peat"] = Layer(True, [0])
        self.assertEqual(_sample_row(layers, classes, np.array([0]), 0, crop)[5][0], 0)
        layers["peat"] = Layer(False, [0])
        layers["nq"] = Layer(False, [0, 0, 0, 0, 0])
        classes["unclassified_bedrock"] = {"gsni:fixture": True}
        with_fallback = _sample_row(layers, classes, np.array([0]), 0, crop)
        self.assertEqual(with_fallback[6][0], 1000)

    def test_exposure_is_applied_to_each_rock_sample(self) -> None:
        class Layer:
            def __init__(self, scores: list[list[int]], sampled: list[int]) -> None:
                self.scores = np.asarray(scores, dtype=np.uint16)
                self.sampled = np.asarray(sampled, dtype=np.int32)
                self.groups = np.arange(1, len(scores) + 1, dtype=np.int32)
                self.group_count = len(scores) + 1
                self.keys = np.array([str(i) for i in range(len(scores))])

            def lookup(self, points: np.ndarray) -> np.ndarray:
                assert len(points) == len(self.sampled)
                return self.sampled

        split = [0] * 128 + [1] * 128
        absent = [-1] * 256
        layers = {
            "q": Layer([[50, 1000, 1, 0, 0], [450, 400, 0, 1, 0]], split),
            "nq": Layer([[0, 0, 0, 0, 0]], absent),
            "b": Layer([[800, 1000], [900, 0]], split),
            "nb": Layer([[0, 0]], absent),
            "peat": Layer([[0]], absent),
        }
        classes = {"ni_superficial": {"NO_SUPERFICIAL": [50, 1000, 1, 0, 0]}}
        values = _sample_row(
            layers, classes, np.array([0]), 0, SimpleNamespace(origin=(22436, 14979))
        )
        self.assertEqual(tuple(value[0] for value in values[:4]), (250, 700, 400, 500))


if __name__ == "__main__":
    unittest.main()
