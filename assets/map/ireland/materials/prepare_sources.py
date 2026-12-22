"""Prepare the pinned geological extracts from downloaded original datasets.

The input directory contains the unpacked GSI and peat ZIPs and the two GSNI
GeoPackages. This is a one-time source preparation step; derive_materials.py
runs offline using only the resulting committed extracts.

All extracts are prepared in a temporary folder and replace the committed ones only when every one is ready.
split_extract.py stores the Quaternary extract in pieces. Copy the printed hashes into sources.toml by hand.
"""

from __future__ import annotations

import argparse
import math
import tempfile
import tomllib
from pathlib import Path

import geopandas as gpd
import shapely
from pyproj import Transformer
from split_extract import LAYER, replace_extracts

ROOT = Path(__file__).resolve().parent
MAP = ROOT.parent
HALF_WORLD = math.pi * 6_378_137.0

# File names refer to the original unmodified archives, not third-party copies.
SOURCES = (
    (
        "quaternary/IE_GSI_Quaternary_Sediments_50K_IE26_ITM.shp",
        "quaternary",
        ["QSED_CODE", "QSED_TYPE", "LEGENDDESC"],
    ),
    (
        "bedrock/IE_GSI_Bedrock_Geology_100K_IE26_ITM_MS.shp",
        "bedrock",
        ["NEWCODE", "LITHCODE", "DESCRIPT"],
    ),
    (
        "mineral/IE_GSI_Mineral_Locations_IE26_ITM.shp",
        "mineral",
        ["MINLOCNO", "MINERAL", "TOWNLAND", "COUNTY_NAM", "NOTES1", "NOTES2", "NOTES3", "NOTES4"],
    ),
    ("peat/IPSM_shared_june24/vector_dataset/IPSM_MC28.shp", "peat", ["gridcode"]),
    ("ni-bedrock.gpkg", "ni_bedrock", ["LEX_RCS", "RCS_D"]),
    ("ni-superficial.gpkg", "ni_superficial", ["LEX_RCS", "RCS_D"]),
)


def crop_bounds() -> tuple[float, float, float, float]:
    """Translate the game's top-left world grid to EPSG:3857 coordinates."""
    config = tomllib.loads((MAP / "map.toml").read_text())
    x, y = config["crop"]["origin"]
    size = config["cell_metres"]
    west = x * size - HALF_WORLD
    north = HALF_WORLD - y * size
    return (
        west,
        north - config["crop"]["height"] * size,
        west + config["crop"]["width"] * size,
        north,
    )


def prepare(source_dir: Path) -> None:
    """Prepare every extract in a temporary folder, then replace the committed ones together."""
    destination = ROOT / "src"
    destination.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT) as folder:
        outputs = extract(source_dir, Path(folder))
        others = [path for name, path in outputs.items() if name != LAYER]
        print(replace_extracts(outputs[LAYER], others, destination))


def extract(source_dir: Path, folder: Path) -> dict[str, Path]:
    """Reproject, clip and retain only the columns used by the derivation; one file per source."""
    bounds = crop_bounds()
    clip = shapely.box(*bounds)
    outputs = {}
    for relative, name, fields in SOURCES:
        path = source_dir / relative
        info = gpd.read_file(path, rows=1, engine="pyogrio")
        transform = Transformer.from_crs(3857, info.crs, always_xy=True)
        source_bounds = transform.transform_bounds(*bounds, densify_pts=21)
        frame = gpd.read_file(path, bbox=source_bounds, columns=fields, engine="pyogrio")
        frame = frame.to_crs(3857)
        frame = frame.loc[frame.geometry.intersects(clip)].copy()
        invalid = ~frame.geometry.is_valid
        if invalid.any():
            frame.loc[invalid, "geometry"] = frame.geometry[invalid].make_valid()
        frame["geometry"] = frame.geometry.intersection(clip)
        frame = frame.loc[~frame.geometry.is_empty]
        output = folder / f"{name}.gpkg"
        frame.to_file(output, driver="GPKG", layer=name, engine="pyogrio", index=False)
        print(f"{name}: {len(frame)} records")
        outputs[name] = output
    return outputs


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source_dir", type=Path)
    prepare(parser.parse_args().source_dir)
