"""CK-348: Ireland water import tooling tests for reports, location impact, PNG encoding, masks, and surveys."""

import hashlib
import importlib
import json
import struct
import sys
import tempfile
import unittest
import zipfile
import zlib
from pathlib import Path
from typing import Any, ClassVar
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
from map_waters_fix import (
    CROP,
    RIVER_GML,
    WATER_GML,
    Dyn,
    W,
    centre,
    terrain_rows,
)


class Reports(unittest.TestCase):
    """Rule 11: the report names the cells, not only their number."""

    def test_the_report_lists_each_cell_with_its_terrain_and_its_lough_or_estuary(self) -> None:
        rows = terrain_rows(lakes=((1, 1), (2, 1), (3, 1), (4, 1), (5, 1)))
        rows[20][30] = W.SEA  # a pool cut off from the open sea
        rows[1][0] = (
            W.BOG
        )  # the land the cell given back would take: the first nearest in row order is (0, 0), pasture
        grid = W.MapGrid(CROP, rows, [[10.0] * 64 for _ in range(32)])

        def ring(c0: float, r0: float, c1: float, r1: float) -> list[tuple[float, float]]:
            return [CROP.latlon_at(c, r) for c, r in ((c0, r0), (c1, r0), (c1, r1), (c0, r1))]

        surveys = W.Surveys(
            lakes=[W.Outline("A", "Alpha", 0.5, ([ring(1.0, 1.0, 5.0, 2.0)],), "epa")],
            tidal=[
                W.Outline("T1", "Joined Bay", 1.0, ([ring(46.0, 5.0, 48.0, 6.0)],), "epa"),
                W.Outline("T2", "Pond Estuary", 1.0, ([ring(20.0, 20.0, 22.0, 21.0)],), "epa"),
            ],
        )
        waters = W.parse_waters('[[lough]]\nname = "Alpha"\nsource = "A"\nmode = "redrawn"\n')
        plan_report = W.build_waters(waters, surveys, grid).report
        self.assertIn("cells and the terrain they were: 46,5=pasture 47,5=pasture", plan_report)
        self.assertIn("- Pond Estuary: 20,20 21,20", plan_report)
        self.assertIn("cells: 30,20", plan_report)
        self.assertIn("returned cells and the land each takes: 5,1=pasture", plan_report)
        shrunk = W.Surveys(
            lakes=[W.Outline("A", "Alpha", 0.5, ([ring(1.0, 1.0, 4.0, 2.0)],), "epa")],
            tidal=surveys.tidal,
        )
        report = W.build_waters(waters, shrunk, grid).report
        self.assertIn("returned cells and the land each takes: 4,1=pasture 5,1=pasture", report)
        grown = W.Surveys(
            lakes=[W.Outline("A", "Alpha", 0.5, ([ring(1.0, 1.0, 4.0, 3.0)],), "epa")]
        )
        added = W.build_waters(waters, grown, grid).report
        self.assertIn("cells that become lough: 1,2 2,2 3,2", added)


class LocationImpact(unittest.TestCase):
    """Review 3, F2-R3: a location is reported as saved from flooding only where the mask would have flooded the cell."""

    def report(self, locations: Dyn, tidal_cells: tuple[float, float, float, float]) -> str:
        c0, r0, c1, r1 = tidal_cells
        ring = [CROP.latlon_at(c, r) for c, r in ((c0, r0), (c1, r0), (c1, r1), (c0, r1))]
        surveys = W.Surveys(tidal=[W.Outline("T", "Some Estuary", 1.0, ([ring],), "epa")])
        grid = W.MapGrid(CROP, terrain_rows(), [[10.0] * 64 for _ in range(32)])
        text: str = W.build_waters(W.Waters(), surveys, grid, locations).report
        return text

    def test_a_location_on_a_tidal_cell_joined_to_the_sea_is_reported(self) -> None:
        # cells (46..47, 5): (47, 5) touches the sea at column 48, and (46, 5) is joined through it
        report = self.report({"Joined": centre(46, 5)}, (46.0, 5.0, 48.0, 6.0))
        self.assertIn("Joined stands on a cell that would have become water", report)
        self.assertIn("location Joined (would have become sea)", report)

    def test_a_location_on_a_disconnected_tidal_cell_is_not(self) -> None:
        report = self.report({"Inland": centre(20, 20)}, (20.0, 20.0, 22.0, 21.0))
        self.assertIn(
            "- Some Estuary: 21,20", report
        )  # the kept cell is the location's; the other is left as river
        self.assertNotIn("Inland stands on a cell that would have become water", report)
        self.assertNotIn("would have become sea", report)
        plain = self.report({}, (20.0, 20.0, 22.0, 21.0))
        self.assertIn(
            "- Some Estuary: 20,20 21,20", plain
        )  # the mask puts water on neither cell with or without the location

    def test_a_location_behind_an_independent_keep_is_not_blamed_for_the_flooding(self) -> None:
        """Review 4, F3-R4: a [[keep]] at (47, 5) blocks the strip's only way to the sea, with or without the location."""
        ring = [
            CROP.latlon_at(c, r) for c, r in ((44.0, 5.0), (48.0, 5.0), (48.0, 6.0), (44.0, 6.0))
        ]
        surveys = W.Surveys(tidal=[W.Outline("T", "Some Estuary", 1.0, ([ring],), "epa")])
        grid = W.MapGrid(CROP, terrain_rows(), [[10.0] * 64 for _ in range(32)])
        point = centre(47, 5)
        waters = W.parse_waters(
            f'[[keep]]\nid = "k"\nreason = "owner"\npoint = [{point[0]}, {point[1]}]\n'
        )
        with_location = W.build_waters(waters, surveys, grid, {"Behind": centre(46, 5)})
        without = W.build_waters(waters, surveys, grid)
        self.assertEqual(
            with_location.water, without.water
        )  # the mask is the same, and (46, 5) is not water
        self.assertEqual(with_location.water[5][46], W.UNCHANGED)
        self.assertNotIn(
            "Behind stands on a cell that would have become water", with_location.report
        )
        self.assertNotIn("location Behind", with_location.report)
        self.assertIn(
            "keep k (would have become sea)", with_location.report
        )  # the keep itself would have flooded

    def test_a_location_sharing_a_cell_with_a_keep_is_not_reported_as_flooded(self) -> None:
        """Review 5, F1-R5: the [[keep]] holds the cell (it takes the label), so removing the location changes nothing."""
        point = centre(47, 5)
        for text, ring, words in (
            (
                f'[[keep]]\nid = "k"\nreason = "owner"\npoint = [{point[0]}, {point[1]}]\n',
                (46.0, 5.0, 48.0, 6.0),
                "sea",
            ),
            (
                f'[[lough]]\nname = "L"\nsource = "L1"\nmode = "added"\n\n[[keep]]\nid = "k"\nreason = "owner"\npoint = [{point[0]}, {point[1]}]\n',
                None,
                "lough",
            ),
        ):
            with self.subTest(words):
                lake = [
                    CROP.latlon_at(c, r)
                    for c, r in ((46.0, 5.0), (48.0, 5.0), (48.0, 6.0), (46.0, 6.0))
                ]
                tidal = (
                    [
                        W.Outline(
                            "T",
                            "Some Estuary",
                            1.0,
                            (
                                [
                                    [
                                        CROP.latlon_at(c, r)
                                        for c, r in (
                                            (46.0, 5.0),
                                            (48.0, 5.0),
                                            (48.0, 6.0),
                                            (46.0, 6.0),
                                        )
                                    ]
                                ],
                            ),
                            "epa",
                        )
                    ]
                    if ring
                    else []
                )
                lakes = [] if ring else [W.Outline("L1", "L", 0.5, ([lake],), "epa")]
                surveys = W.Surveys(tidal=tidal, lakes=lakes)
                grid = W.MapGrid(CROP, terrain_rows(), [[10.0] * 64 for _ in range(32)])
                waters = W.parse_waters(text)
                with_location = W.build_waters(waters, surveys, grid, {"Shared": centre(47, 5)})
                without = W.build_waters(waters, surveys, grid)
                self.assertEqual(
                    with_location.water, without.water
                )  # the keep holds (47, 5) either way
                self.assertNotIn(
                    "Shared stands on a cell that would have become water", with_location.report
                )
                self.assertIn("keep k (would have become", with_location.report)

    def test_the_location_makes_the_difference_only_at_the_exception(self) -> None:
        # a joined strip with the location in its middle: the cells beyond it are reached only through the kept cell
        report = self.report({"Mid": centre(46, 5)}, (44.0, 5.0, 48.0, 6.0))
        self.assertIn("location Mid (would have become sea)", report)


class PngEncoding(unittest.TestCase):
    """Rule 6: `water.png` has one specified encoding, tested here without Pillow or the zlib compressor."""

    KEYS: ClassVar[dict[str, tuple[int, int, int]]] = {
        "sea": (10, 26, 51),
        "lake": (47, 111, 184),
        "pasture": (160, 137, 68),
        "forest": (54, 117, 52),
        "bog": (44, 76, 45),
        "marsh": (92, 62, 37),
        "mountain": (127, 129, 135),
    }
    GOLDEN = (
        "89504e470d0a1a0a0000000d49484452000000030000000204030000006f5a7b2900000018504c54450000000a1a332f6fb8a089443675342c4c2d5c3e257f8187"
        "bd050e3100000011494441547801010600f9ff000120003070015b00c261c48d010000000049454e44ae426082"
    )

    def test_a_small_image_has_exactly_these_bytes(self) -> None:
        rows = [[W.UNCHANGED, W.SEA, W.LAKE], [W.PASTURE, W.UNCHANGED, W.MOUNTAIN]]
        data = W.png_bytes(rows, self.KEYS)
        self.assertEqual(data.hex(), self.GOLDEN)
        self.assertEqual(
            hashlib.sha256(data).hexdigest(),
            "01a5fab4d77a3dfc77a2e49b3a9a34fc0bd525dfa96feaf103a91ca71394fc89",
        )

    def chunks(self, data: bytes) -> list[tuple[bytes, bytes]]:
        self.assertEqual(data[:8], b"\x89PNG\r\n\x1a\n")
        found, position = [], 8
        while position < len(data):
            (length,) = struct.unpack(">I", data[position : position + 4])
            kind, body = (
                data[position + 4 : position + 8],
                data[position + 8 : position + 8 + length],
            )
            (crc,) = struct.unpack(">I", data[position + 8 + length : position + 12 + length])
            self.assertEqual(crc, zlib.crc32(kind + body))
            found.append((kind, body))
            position += 12 + length
        return found

    def test_a_large_image_uses_stored_blocks_that_decode_to_its_cells(self) -> None:
        width, height = (
            401,
            400,
        )  # odd width: each row is padded to whole bytes; 80,400 bytes: two stored blocks
        rows = [[(r * 7 + c * 3) % 8 - 1 for c in range(width)] for r in range(height)]
        data = W.png_bytes(rows, self.KEYS)
        kinds = [kind for kind, _ in self.chunks(data)]
        self.assertEqual(kinds, [b"IHDR", b"PLTE", b"IDAT", b"IEND"])
        header = dict(self.chunks(data))[b"IHDR"]
        self.assertEqual(struct.unpack(">IIBBBBB", header), (width, height, 4, 3, 0, 0, 0))
        stream = dict(self.chunks(data))[b"IDAT"]
        self.assertEqual(stream[:2], b"\x78\x01")
        self.assertEqual(
            (stream[2], stream[2 + 5 + 65_535]), (0, 1)
        )  # a stored block, then the final stored block
        raw = zlib.decompress(stream)
        stride = 1 + (width + 1) // 2
        self.assertEqual(len(raw), stride * height)
        for r in (0, 1, 200, 399):
            line = raw[r * stride : (r + 1) * stride]
            self.assertEqual(line[0], 0)  # filter type 0
            cells = []
            for byte in line[1:]:
                cells += [byte >> 4, byte & 15]
            self.assertEqual(cells[:width], [value + 1 for value in rows[r]])
        self.assertEqual(data, W.png_bytes(rows, self.KEYS))

    def test_a_png_reader_sees_the_same_pixels(self) -> None:
        try:
            image_module = importlib.import_module("PIL.Image")
        except ImportError:
            self.skipTest(
                "Pillow is not installed in this Python; the decoding above does not need it"
            )
        import io  # noqa: PLC0415  # only this test needs it

        rows = [[W.UNCHANGED, W.SEA, W.LAKE], [W.PASTURE, W.UNCHANGED, W.MOUNTAIN]]
        with image_module.open(io.BytesIO(W.png_bytes(rows, self.KEYS))) as image:
            pixels = list(image.convert("RGB").getdata())
        self.assertEqual(pixels[1], self.KEYS["sea"])
        self.assertEqual(pixels[4], (0, 0, 0))


class Mask(unittest.TestCase):
    KEYS: ClassVar[dict[str, tuple[int, int, int]]] = {
        "sea": (10, 26, 51),
        "lake": (47, 111, 184),
        "pasture": (160, 137, 68),
        "forest": (54, 117, 52),
    }

    def test_each_key_is_selected_only_by_the_edit_that_paints_it(self) -> None:
        black = (0, 0, 0)
        pixels = [
            [black, self.KEYS["sea"], self.KEYS["lake"]],
            [self.KEYS["pasture"], self.KEYS["forest"], black],
        ]
        for paint, expected in (
            ("sea", [[False, True, False], [False, False, False]]),
            ("lake", [[False, False, True], [False, False, False]]),
            ("pasture", [[False, False, False], [True, False, False]]),
            ("forest", [[False, False, False], [False, True, False]]),
        ):
            self.assertEqual(W.mask_cells(pixels, self.KEYS, paint, (3, 2)), expected)

    def test_a_wrong_size_or_a_stray_colour_is_refused(self) -> None:
        with self.assertRaises(W.WatersError) as raised:
            W.mask_cells([[(0, 0, 0)] * 3] * 2, self.KEYS, "sea", (4, 2))
        self.assertIn("3 x 2", str(raised.exception))
        with self.assertRaises(W.WatersError) as raised:
            W.mask_cells([[(0, 0, 0), (1, 2, 3)]], self.KEYS, "sea", (2, 1))
        self.assertIn("(1, 2, 3)", str(raised.exception))
        with self.assertRaises(W.WatersError):
            W.mask_cells([[(0, 0, 0)]], {**self.KEYS, "mountain": (0, 0, 0)}, "sea")

    def test_water_png_rows_use_the_new_class_and_black_elsewhere(self) -> None:
        plan = W.WaterPlan(change={(1, 0): W.SEA, (0, 1): W.PASTURE})
        self.assertEqual(
            W.water_rows([[2, 2], [1, 2]], plan), [[W.UNCHANGED, W.SEA], [W.PASTURE, W.UNCHANGED]]
        )


class Surveys(unittest.TestCase):
    def collection(self) -> dict[str, Any]:
        return {
            "features": [
                {
                    "properties": {
                        "Segment_Code": "01_1",
                        "EPA_Name": "Suir",
                        "ORDER_": 5,
                        "Continua": "L",
                        "Lake_Waterbody_Code": "IE_X",
                    },
                    "geometry": {
                        "type": "MultiLineString",
                        "coordinates": [[[-7.5, 52.4], [-7.4, 52.5]], [[-7.4, 52.5], [-7.3, 52.6]]],
                    },
                }
            ]
        }

    def test_epa_and_northern_ireland_segments_and_outlines_are_read(self) -> None:
        segments = W.epa_segments(self.collection())
        self.assertEqual([s.code for s in segments], ["01_1#1", "01_1#2"])
        self.assertEqual(
            (segments[0].name, segments[0].order, segments[0].continua, segments[0].lake_code),
            ("Suir", 5, "L", "IE_X"),
        )
        self.assertEqual(segments[0].points[0], (52.4, -7.5))  # GeoJSON is longitude, latitude
        ni = W.ni_segments(
            {
                "features": [
                    {
                        "id": 3,
                        "properties": {"OBJECTID": 3, "RWB_CD": "UKGBNI1", "STRAHLER": 6},
                        "geometry": {
                            "type": "LineString",
                            "coordinates": [[-6.5, 54.5], [-6.4, 54.6]],
                        },
                    }
                ]
            }
        )
        self.assertEqual(
            (ni[0].code, ni[0].water_body, ni[0].order, ni[0].name),
            ("UKGBNI1.3", "UKGBNI1", 6, None),
        )
        polygon = {
            "type": "MultiPolygon",
            "coordinates": [[[[-7.0, 52.0], [-7.0, 52.1], [-6.9, 52.1], [-7.0, 52.0]]]],
        }
        found = W.outlines(
            {
                "features": [
                    {
                        "properties": {"EU_CD": "T1", "NAME": "Bay", "AreaKm2": 2.5},
                        "geometry": polygon,
                    }
                ]
            },
            "epa",
            "EU_CD",
            "NAME",
            lambda p: float(p["AreaKm2"]),
        )
        self.assertEqual((found[0].code, found[0].name, found[0].area_km2), ("T1", "Bay", 2.5))

    def test_the_layers_in_use_each_carry_their_licence_evidence(self) -> None:
        used = [layer for layer in W.LAYERS if layer.confirmed]
        self.assertEqual(
            {layer.key for layer in used},
            {
                "epa-rivers",
                "epa-lakes",
                "epa-tidal",
                "epa-coastal",
                "ni-rivers",
                "ni-lakes",
                "ni-tidal",
            },
        )
        for layer in used:
            self.assertTrue(
                layer.evidence
                and layer.attribution
                and layer.licence.startswith(("Creative Commons", "UK Open Government")),
                layer.key,
            )
            self.assertRegex(layer.evidence, "read 2026-11-1[69]", layer.key)
        by_key = {layer.key: layer for layer in W.LAYERS}
        for key in (
            "ni-rivers",
            "ni-tidal",
        ):  # the services carry no licence text: only the downloads the publisher's page names are used
            self.assertTrue(by_key[key].archive and by_key[key].url.endswith(".zip"), key)
            self.assertNotIn("FeatureServer", by_key[key].url)
            self.assertIn("carries no licence text", by_key[key].evidence)
            self.assertIn("daera-ni.gov.uk/articles/wmu-spatial-datasets", by_key[key].evidence)
        self.assertNotIn("openstreetmap", " ".join(layer.url for layer in W.LAYERS).lower())

    def archive(self, directory: Path, name: str, gml: str) -> None:
        with zipfile.ZipFile(directory / name, "w") as bundle:
            bundle.writestr("data.gml", gml)

    def test_fetch_writes_a_manifest_leaves_out_an_unconfirmed_layer_and_converts_a_download(
        self,
    ) -> None:
        def stored(url: str, path: Path) -> dict[str, Any]:
            body = {
                "type": "FeatureCollection",
                "features": [{"id": 1, "properties": {}}],
                "numberMatched": 1,
            }
            path.write_text(json.dumps(body), encoding="utf-8")
            return body

        def download(url: str, path: Path) -> None:
            self.archive(path.parent, path.name, RIVER_GML if "river" in url else WATER_GML)

        unconfirmed = W.Layer(
            "x-extra",
            "An extra layer",
            "https://example.invalid/x",
            "not confirmed",
            "",
            "no licence text found",
            confirmed=False,
        )
        with tempfile.TemporaryDirectory(prefix="ck348-fetch-") as directory:
            source = Path(directory) / "cache"
            with (
                mock.patch.object(W.surveys, "_stored", stored),
                mock.patch.object(W.surveys, "_download", download),
                mock.patch.object(W.surveys, "LAYERS", (*W.LAYERS, unconfirmed)),
            ):
                manifest = W.fetch(source, force=False, today="2026-11-16")
                self.assertEqual(
                    sorted(entry["key"] for entry in manifest["layers"]),
                    [
                        "epa-coastal",
                        "epa-lakes",
                        "epa-rivers",
                        "epa-tidal",
                        "ni-lakes",
                        "ni-rivers",
                        "ni-tidal",
                    ],
                )
                self.assertEqual([entry["key"] for entry in manifest["left_out"]], ["x-extra"])
                self.assertIn("no licence text found", manifest["left_out"][0]["reason"])
                entry = next(e for e in manifest["layers"] if e["key"] == "epa-rivers")
                self.assertEqual((entry["day"], entry["features"]), ("2026-11-16", 1))
                self.assertEqual(
                    entry["sha256"],
                    hashlib.sha256((source / "epa-rivers.json").read_bytes()).hexdigest(),
                )
                self.assertTrue(entry["addresses"][0].startswith("https://"))
                self.assertFalse((source / "x-extra.json").exists())
                rivers = next(e for e in manifest["layers"] if e["key"] == "ni-rivers")
                self.assertEqual(rivers["features"], 1)  # the second segment is stream order 2
                self.assertEqual(
                    rivers["archive_sha256"],
                    hashlib.sha256((source / "ni-rivers.zip").read_bytes()).hexdigest(),
                )
                with self.assertRaises(W.WatersError) as raised:
                    W.fetch(source, force=False)
                self.assertIn("epa-rivers.json", str(raised.exception))
                W.fetch(source, force=True, today="2026-11-17")
                surveys = W.load_surveys(source)
            self.assertEqual([s.order for s in surveys.rivers if s.source == "ni"], [4])
            self.assertEqual([o.name for o in surveys.tidal if o.source == "ni"], ["Bann Estuary"])
            self.assertTrue(any("river names" in line for line in surveys.missing))
            self.assertFalse(any("tidal outlines" in line for line in surveys.missing))
            self.assertEqual(len(surveys.layers), 7)

    def test_irish_grid_agrees_with_the_epas_own_reprojection_to_a_centimetre(self) -> None:
        for (easting, northing), (latitude, longitude) in (
            ((189381.6903, 400454.2952), (54.85174094, -8.16606215)),
            ((111620.0, 65872.5193), (51.83864672, -9.28297508)),
            ((112115.9095, 65856.1755), (51.83857808, -9.27577802)),
        ):
            got = W.irish_grid_to_wgs84(easting, northing)
            self.assertAlmostEqual(got[0], latitude, places=6)
            self.assertAlmostEqual(got[1], longitude, places=6)

    def test_gml_downloads_are_read_as_geojson_in_longitude_and_latitude(self) -> None:
        rivers = W.gml_collection(RIVER_GML.encode(), min_order=4)
        self.assertEqual(len(rivers["features"]), 1)
        feature = rivers["features"][0]
        self.assertEqual(
            (
                feature["properties"]["RWB_CD"],
                feature["properties"]["STRAHLER"],
                feature["properties"]["OBJECTID"],
            ),
            ("UKGBNI1NW393901002", 4, 1),
        )
        self.assertAlmostEqual(
            feature["geometry"]["coordinates"][0][0][1], 54.85174094, places=6
        )  # latitude second, as GeoJSON
        segments = W.ni_segments(rivers)
        self.assertEqual(
            (segments[0].code, segments[0].order, segments[0].water_body),
            ("UKGBNI1NW393901002.1", 4, "UKGBNI1NW393901002"),
        )
        self.assertEqual(len(W.gml_collection(RIVER_GML.encode())["features"]), 2)
        water = W.gml_collection(WATER_GML.encode())
        outline = W.outlines(water, "ni", "EU_CD", "NAME", lambda p: float(p["Shape_Area"]) / 1e6)[
            0
        ]
        self.assertEqual(
            (outline.code, outline.name, len(outline.polygons), len(outline.polygons[0])),
            ("UKGBNI5NB010010", "Bann Estuary", 1, 2),
        )
        with self.assertRaises(W.WatersError):
            W.gml_collection(RIVER_GML.replace("EPSG:29902", "EPSG:2157").encode())

    def test_nothing_downloads_unless_fetch_runs(self) -> None:
        with mock.patch("urllib.request.urlopen", side_effect=AssertionError("a test downloaded")):
            W.parse_waters("")
            W.build_waters(
                W.Waters(),
                W.Surveys(),
                W.MapGrid(CROP, terrain_rows(), [[1.0] * 64 for _ in range(32)]),
            )


if __name__ == "__main__":
    unittest.main()
