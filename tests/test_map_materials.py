"""Contracts for committed material data without the offline GIS dependencies."""

import hashlib
import importlib.util
import sqlite3
import sys
import tempfile
import tomllib
import unittest
from contextlib import closing
from pathlib import Path

from PIL import Image

MAP = Path(__file__).resolve().parents[1] / "assets/map/ireland"
MATERIALS = MAP / "materials"
SPEC = importlib.util.spec_from_file_location("classify_bedrock", MATERIALS / "classify_bedrock.py")
assert SPEC is not None and SPEC.loader is not None
classifier = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(classifier)
SPLIT_SPEC = importlib.util.spec_from_file_location("split_extract", MATERIALS / "split_extract.py")
assert SPLIT_SPEC is not None and SPLIT_SPEC.loader is not None
splitter = importlib.util.module_from_spec(SPLIT_SPEC)
sys.modules["split_extract"] = splitter  # its dataclasses look their module up by name
SPLIT_SPEC.loader.exec_module(splitter)


def extract_paths(name: str) -> list[Path]:
    """The committed files of one source: its single extract, or its pieces in order."""
    manifest = tomllib.loads((MATERIALS / "sources.toml").read_text())
    source = next(source for source in manifest["source"] if source["id"] == name)
    return [MATERIALS / file["extract"] for file in source.get("piece", [source])]


class MaterialDataTests(unittest.TestCase):
    def test_explicit_surface_and_bedrock_class_values(self) -> None:
        classes = tomllib.loads((MATERIALS / "classes.toml").read_text())
        self.assertEqual(classes["quaternary"]["GlMar"][:2], [950, 400])
        self.assertEqual(classes["quaternary"]["Mrl"][:2], [100, 50])
        self.assertEqual(classes["quaternary"]["TdlMr"][:2], [950, 50])
        self.assertEqual(classes["quaternary"]["Lc"][3], 0)
        self.assertEqual(classes["quaternary"]["KaRck"][2], 1)
        self.assertEqual(classes["ni_superficial"]["SLIP-UKNOWN"][:3], [450, 400, 0])
        self.assertEqual(classes["ni_superficial"]["ALV-XSZ"][3], 1)
        for code, expected in {
            "CNNAM|": [500, 0],
            "CTRACH|": [500, 0],
            "ICDERC|": [900, 0],
            "LTGRIT|pg": [900, 0],
            "DUSCGW1|": [800, 1000],
            "IILNAC|": [300, 0],
            "MRCASH|": [300, 0],
            "LPALUND|": [300, 0],
            "MRATTY|": [300, 0],
        }.items():
            with self.subTest(code=code):
                self.assertEqual(classes["bedrock"][code], expected)
        for code, expected in {
            "BYSI-MCGB": [500, 0],
            "DAOF-DOLMST": [800, 1000],
            "BLE-BUXCLY": [0, 0],
        }.items():
            with self.subTest(code=code):
                self.assertEqual(classes["ni_bedrock"][code], expected)
        self.assertEqual(classifier.classify("paragneiss and pebble beds")[0], [300, 0])
        self.assertEqual(classifier.classify("chalk and sandstone")[0], [700, 500])
        self.assertEqual(
            classifier.choose_fields("Sandstone and Shale", "Sandstone", "")[0], [500, 0]
        )

    def test_every_mapped_source_code_has_an_explicit_class(self) -> None:
        classes = tomllib.loads((MATERIALS / "classes.toml").read_text())
        sources = (
            ("quaternary", ("QSED_CODE",)),
            ("ni_superficial", ("LEX_RCS",)),
            ("bedrock", ("NEWCODE", "LITHCODE")),
            ("ni_bedrock", ("LEX_RCS",)),
        )
        files = [(name, fields, path) for name, fields in sources for path in extract_paths(name)]
        for name, fields, path in files:
            with self.subTest(source=path.name), closing(sqlite3.connect(path)) as db:
                rows = db.execute(f"SELECT DISTINCT {', '.join(fields)} FROM {name}")
                keys = {
                    "|".join(str(value) if value is not None else "" for value in row)
                    for row in rows
                }
                self.assertFalse(keys - classes[name].keys())

    def test_extracts_match_the_manifest(self) -> None:
        manifest = tomllib.loads((MATERIALS / "sources.toml").read_text())
        entries = [
            entry for source in manifest["source"] for entry in source.get("piece", [source])
        ]
        for entry in entries:
            with (
                self.subTest(extract=entry["extract"]),
                (MATERIALS / entry["extract"]).open("rb") as file,
            ):
                digest = hashlib.file_digest(file, "sha256")
                self.assertEqual(digest.hexdigest(), entry["sha256"])

    def test_the_quaternary_pieces_hold_every_row_once_in_order(self) -> None:
        manifest = tomllib.loads((MATERIALS / "sources.toml").read_text())
        source = next(source for source in manifest["source"] if source["id"] == "quaternary")
        paths = extract_paths("quaternary")
        self.assertEqual(sorted(paths), sorted((MATERIALS / "src").glob("quaternary*.gpkg")))
        following = 1
        for piece, path in zip(source["piece"], paths, strict=True):
            with self.subTest(piece=path.name), closing(sqlite3.connect(path)) as db:
                self.assertLessEqual(path.stat().st_size, 75_000_000)
                self.assertEqual(piece["first_fid"], following)
                fids = [(fid,) for fid in range(piece["first_fid"], piece["last_fid"] + 1)]
                query = "SELECT fid FROM quaternary ORDER BY fid"
                self.assertEqual(db.execute(query).fetchall(), fids)
                index = "SELECT id FROM rtree_quaternary_geom ORDER BY id"
                self.assertEqual(db.execute(index).fetchall(), fids)
                count = db.execute("SELECT feature_count FROM gpkg_ogr_contents").fetchall()
                self.assertEqual(count, [(len(fids),)])
            following = piece["last_fid"] + 1
        self.assertEqual((following - 1, source["rows"]), (206_335, 206_335))
        self.assertEqual(splitter.rows_digest(paths), (source["rows"], source["rows_sha256"]))

    def test_ore_sources_are_pinned_and_reviewed(self) -> None:
        manifest = tomllib.loads((MATERIALS / "sources.toml").read_text())
        drainage = manifest["drainage"]
        self.assertEqual(len(drainage["tiles"]), 12)
        for tile in drainage["tiles"]:
            with (
                self.subTest(tile=tile["extract"]),
                (MATERIALS / tile["extract"]).open("rb") as file,
            ):
                self.assertEqual(hashlib.file_digest(file, "sha256").hexdigest(), tile["sha256"])
        for name in ("iron_site_extract", "bog_ore_verdicts"):
            source = manifest[name]
            with self.subTest(source=name), (MATERIALS / source["extract"]).open("rb") as file:
                self.assertEqual(hashlib.file_digest(file, "sha256").hexdigest(), source["sha256"])
        sites = tomllib.loads((MATERIALS / "iron_sites.toml").read_text())["site"]
        self.assertEqual(len(sites), 38)
        self.assertEqual(sum(site["county"] != "Antrim" for site in sites), 37)
        records = tomllib.loads((MATERIALS / "bog_ore_records.toml").read_text())["record"]
        self.assertEqual(len(records), 44)
        self.assertEqual(sum(row["verdict"] == "deposit" for row in records), 41)
        self.assertEqual(
            {row["minlocno"] for row in records if row["verdict"] == "excluded"}, {1279, 1456, 3954}
        )

    def test_reviewed_iron_overlap_cells_keep_the_larger_rule(self) -> None:
        with Image.open(MAP / "material_iron_ore.png") as image:
            self.assertEqual(image.getpixel((472, 46)), 229)
            self.assertEqual(image.getpixel((397, 220)), 153)

    def test_five_committed_layers_match_the_map_grid(self) -> None:
        config = tomllib.loads((MAP / "map.toml").read_text())
        size = config["crop"]["width"], config["crop"]["height"]
        for layer in ("clay", "fieldstone", "quality_stone", "limestone", "iron_ore"):
            with (
                self.subTest(layer=layer),
                Image.open(MAP / config["layers"][f"material_{layer}"]) as image,
            ):
                self.assertEqual(image.size, size)
                self.assertEqual(image.mode, "L")


class SplitExtractTests(unittest.TestCase):
    """The splitter on small made-up extracts: ten rows of 300 geometry bytes."""

    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.stage, self.destination = Path(folder.name) / "stage", Path(folder.name) / "src"
        self.stage.mkdir()
        self.destination.mkdir()
        self.whole = self.stage / "quaternary.gpkg"
        with closing(sqlite3.connect(self.whole)) as db, db:
            db.execute(
                "CREATE TABLE quaternary (fid INTEGER PRIMARY KEY, geom, QSED_TYPE, QSED_CODE, LEGENDDESC)"
            )
            for fid in range(1, 11):
                row = (fid, bytes([fid]) * 300, "é", "code", None)
                db.execute("INSERT INTO quaternary VALUES (?, ?, ?, ?, ?)", row)
        self.other = self.stage / "peat.gpkg"
        self.other.write_bytes(b"new")
        for name in ("quaternary.gpkg", "quaternary-1.gpkg", "quaternary-9.gpkg", "peat.gpkg"):
            (self.destination / name).write_bytes(b"old")

    def committed(self) -> dict[str, bytes]:
        return {path.name: path.read_bytes() for path in self.destination.iterdir()}

    def replace(self, payload: int, file: int) -> str:
        limits = splitter.Limits(payload, file)
        printed = splitter.replace_extracts(self.whole, [self.other], self.destination, limits)
        assert isinstance(printed, str)
        return printed

    def test_the_pieces_hold_the_same_rows_and_replace_the_old_files(self) -> None:
        printed = self.replace(1_000, 75_000)
        names = [f"quaternary-{number}.gpkg" for number in range(1, 5)]
        self.assertEqual(sorted(self.committed()), ["peat.gpkg", *names])
        self.assertEqual(self.committed()["peat.gpkg"], b"new")
        pieces = [self.destination / name for name in names]
        self.assertEqual(splitter.rows_digest(pieces), splitter.rows_digest([self.whole]))
        entries = tomllib.loads(printed.split("\npeat.gpkg")[0].replace("source.piece", "piece"))
        runs = [(piece["first_fid"], piece["last_fid"]) for piece in entries["piece"]]
        self.assertEqual(runs, [(1, 3), (4, 6), (7, 9), (10, 10)])
        self.assertEqual(entries["rows"], 10)

    def test_a_failure_leaves_every_old_file_as_it_was(self) -> None:
        before = self.committed()
        for payload, file, message in (
            (200, 75_000, "row 1 has"),  # a row too big for any piece
            (1_000, 5, "quaternary-1.gpkg"),  # an oversized finished piece
        ):
            with self.subTest(message), self.assertRaisesRegex(ValueError, message):
                self.replace(payload, file)
            self.assertEqual(self.committed(), before)
        self.other.write_bytes(bytes(75_001))
        with self.assertRaisesRegex(ValueError, "peat.gpkg: 75001 bytes"):
            self.replace(1_000, 75_000)
        self.assertEqual(self.committed(), before)
