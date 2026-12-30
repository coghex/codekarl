"""Irish Grid projection, GML parsing, remote survey fetching, PNG I/O, and CLI entry point."""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import struct
import tomllib
import urllib.parse
import zipfile
import zlib
from collections.abc import Callable, Iterable, Sequence
from dataclasses import dataclass
from datetime import date
from pathlib import Path
from typing import TYPE_CHECKING, Any
from xml.etree import ElementTree

from .drainage import MapGrid, Surveys
from .features import epa_segments, ni_segments, outlines
from .model import BLACK, HERE, MIN_ORDER, NAMES, RGB, UNCHANGED, Crop, LatLon, WatersError
from .reports import build_waters, propose_waters
from .schema import parse_waters

if TYPE_CHECKING:
    from PIL import Image

AIRY_A, AIRY_B = 6_377_340.189, 6_356_034.447938534

WGS_A, WGS_F = 6_378_137.0, 1 / 298.257223563

GRID_LAT0, GRID_LON0, GRID_K0, GRID_EAST0, GRID_NORTH0 = (
    math.radians(53.5),
    math.radians(-8.0),
    1.000035,
    200_000.0,
    250_000.0,
)

# OSi's seven parameters, TM65 to WGS84: translations (m), rotations (arc-seconds), scale (ppm).
HELMERT = (482.5, -130.6, 564.6, -1.042, -0.214, -0.631, 8.15)


def _meridian_arc(phi: float) -> float:
    n = (AIRY_A - AIRY_B) / (AIRY_A + AIRY_B)
    d_phi, s_phi = phi - GRID_LAT0, phi + GRID_LAT0
    return (
        AIRY_B
        * GRID_K0
        * (
            (1 + n + 5 / 4 * n**2 + 5 / 4 * n**3) * d_phi
            - (3 * n + 3 * n**2 + 21 / 8 * n**3) * math.sin(d_phi) * math.cos(s_phi)
            + (15 / 8 * n**2 + 15 / 8 * n**3) * math.sin(2 * d_phi) * math.cos(2 * s_phi)
            - 35 / 24 * n**3 * math.sin(3 * d_phi) * math.cos(3 * s_phi)
        )
    )


def irish_grid_to_wgs84(easting: float, northing: float) -> LatLon:
    """EPSG:29902 (TM65 / Irish Grid) to WGS84 latitude and longitude: the inverse transverse Mercator on the Airy Modified
    ellipsoid, then the seven-parameter shift. The EPA's own reprojection (served as EPSG:4326) agrees to under a metre."""
    ee = (AIRY_A**2 - AIRY_B**2) / AIRY_A**2
    phi = GRID_LAT0 + (northing - GRID_NORTH0) / (AIRY_A * GRID_K0)
    for _ in range(50):
        step = northing - GRID_NORTH0 - _meridian_arc(phi)
        phi += step / (AIRY_A * GRID_K0)
        if abs(step) < 1e-5:  # noqa: PLR2004
            break
    sin, cos, tan = math.sin(phi), math.cos(phi), math.tan(phi)
    nu = AIRY_A * GRID_K0 / math.sqrt(1 - ee * sin * sin)
    rho = AIRY_A * GRID_K0 * (1 - ee) / (1 - ee * sin * sin) ** 1.5
    eta = nu / rho - 1
    d_e = easting - GRID_EAST0
    lat = (
        phi
        - tan / (2 * rho * nu) * d_e**2
        + tan / (24 * rho * nu**3) * (5 + 3 * tan**2 + eta - 9 * tan**2 * eta) * d_e**4
        - tan / (720 * rho * nu**5) * (61 + 90 * tan**2 + 45 * tan**4) * d_e**6
    )
    lon = (
        GRID_LON0
        + d_e / (cos * nu)
        - (nu / rho + 2 * tan**2) / (6 * cos * nu**3) * d_e**3
        + (5 + 28 * tan**2 + 24 * tan**4) / (120 * cos * nu**5) * d_e**5
        - (61 + 662 * tan**2 + 1320 * tan**4 + 720 * tan**6) / (5040 * cos * nu**7) * d_e**7
    )
    nu_airy = AIRY_A / math.sqrt(1 - ee * math.sin(lat) ** 2)
    x, y, z = (
        nu_airy * math.cos(lat) * math.cos(lon),
        nu_airy * math.cos(lat) * math.sin(lon),
        nu_airy * (1 - ee) * math.sin(lat),
    )
    d_x, d_y, d_z, r_x, r_y, r_z, scale = HELMERT
    r_x, r_y, r_z = (math.radians(v / 3600) for v in (r_x, r_y, r_z))
    factor = 1 + scale * 1e-6
    x2 = d_x + factor * (x - r_z * y + r_y * z)
    y2 = d_y + factor * (r_z * x + y - r_x * z)
    z2 = d_z + factor * (-r_y * x + r_x * y + z)
    e2 = WGS_F * (2 - WGS_F)
    radius = math.hypot(x2, y2)
    latitude = math.atan2(z2, radius * (1 - e2))
    for _ in range(10):
        latitude = math.atan2(
            z2 + e2 * WGS_A / math.sqrt(1 - e2 * math.sin(latitude) ** 2) * math.sin(latitude),
            radius,
        )
    return math.degrees(latitude), math.degrees(math.atan2(y2, x2))


def _grid_pairs(text: str, *, comma: bool) -> list[list[float]]:
    """GeoJSON positions (longitude, latitude) from GML coordinates in Irish Grid: `x y x y` or `x,y x,y`."""
    if comma:
        pairs = [tuple(float(v) for v in item.split(",")[:2]) for item in text.split()]
    else:
        numbers = [float(v) for v in text.split()]
        pairs = list(zip(numbers[0::2], numbers[1::2], strict=True))
    result = []
    for easting, northing in pairs:
        latitude, longitude = irish_grid_to_wgs84(easting, northing)
        result.append([round(longitude, 7), round(latitude, 7)])
    return result


def _local(tag: str) -> str:
    return tag.rsplit("}", 1)[-1]


def gml_collection(data: bytes, min_order: int | None = None) -> dict[str, Any]:
    """A GML feature collection in Irish Grid (DAERA's river segments and transitional waters downloads) as GeoJSON in
    longitude and latitude, with each feature's plain text properties. Lines and polygons only; with `min_order` only the
    features whose STRAHLER is at least that."""
    root = ElementTree.fromstring(data)
    features = []
    for member in root:
        if _local(member.tag) != "featureMember":
            continue
        feature = member[0]
        props: dict[str, Any] = {
            _local(c.tag): (c.text or "").strip() for c in feature if len(c) == 0
        }
        if min_order is not None and int(props.get("STRAHLER") or 0) < min_order:
            continue
        if props.get("STRAHLER"):
            props["STRAHLER"] = int(props["STRAHLER"])
        if "OBJECTID" in props:
            props["OBJECTID"] = int(props["OBJECTID"])
        polygons, lines = [], []
        for node in feature.iter():
            tag = _local(node.tag)
            if node.get("srsName", "EPSG:29902") != "EPSG:29902":
                message = f"GML feature in {node.get('srsName')}, not Irish Grid (EPSG:29902)"
                raise WatersError(message)
            if tag == "LineString":
                lines.append(
                    _grid_pairs(
                        next(c for c in node if _local(c.tag) in ("posList", "coordinates")).text
                        or "",
                        comma=False,
                    )
                )
            elif tag == "Polygon":
                rings = [
                    _grid_pairs(ring.text or "", comma=True)
                    for ring in node.iter()
                    if _local(ring.tag) == "coordinates"
                ]
                polygons.append(rings)
        if lines:
            geometry: dict[str, Any] = {"type": "MultiLineString", "coordinates": lines}
        elif polygons:
            geometry = {"type": "MultiPolygon", "coordinates": polygons}
        else:
            message = f"GML feature {props.get('OBJECTID', props.get('EU_CD', '?'))} has no line or polygon"
            raise WatersError(message)
        features.append({"type": "Feature", "properties": props, "geometry": geometry})
    return {"type": "FeatureCollection", "features": features}


def gml_from_archive(archive: Path, min_order: int | None = None) -> dict[str, Any]:
    """The one .gml in a downloaded zip, as `gml_collection` reads it."""
    with zipfile.ZipFile(archive) as bundle:
        names = [n for n in bundle.namelist() if n.lower().endswith(".gml")]
        if len(names) != 1:
            message = f"{archive.name} holds {len(names)} .gml files, not one"
            raise WatersError(message)
        return gml_collection(bundle.read(names[0]), min_order)


EPA_OWS = "https://gis.epa.ie/geoserver/EPA/ows"

NI_SERVICES = "https://services-eu1.arcgis.com/kswen6BYexuc1SUk/arcgis/rest/services"

PAGE_SIZE = 1500

MANIFEST = "waters-manifest.json"

EPA_LICENCE = "Creative Commons CC BY 4.0 (<https://creativecommons.org/licenses/by/4.0/>)"

EPA_ATTRIBUTION = (
    "Contains Environmental Protection Agency (Ireland) data licensed under CC BY 4.0."
)

OGL_LICENCE = "UK Open Government Licence v3.0 (<https://www.nationalarchives.gov.uk/doc/open-government-licence/version/3/>)"


@dataclass(frozen=True)
class Layer:
    """A survey layer: where it is, and the evidence for its licence (rule 3). Only a confirmed layer is fetched or used."""

    key: str
    title: str
    url: str
    licence: str
    attribution: str
    evidence: str
    confirmed: bool = True
    pages: Callable[[int], str] | None = None  # an ArcGIS layer, one page of features at an offset
    archive: bool = False  # a zip of GML in Irish Grid, converted when fetched
    min_order: int | None = (
        None  # for the river segments of an archive: the least stream order kept
    )


def wfs_url(type_name: str, cql: str | None = None) -> str:
    """A WFS request for a whole layer as GeoJSON in latitude and longitude."""
    url = f"{EPA_OWS}?service=WFS&version=2.0.0&request=GetFeature&typeNames=EPA:{type_name}&outputFormat=application/json&srsName=EPSG:4326"
    return url + (f"&cql_filter={urllib.parse.quote(cql)}" if cql else "")


def arcgis_url(service: str, layer: int, where: str, offset: int = 0, size: int = PAGE_SIZE) -> str:
    """One page of an ArcGIS feature service layer as GeoJSON, in a stable order."""
    query = urllib.parse.urlencode(
        {
            "where": where,
            "outFields": "*",
            "outSR": 4326,
            "orderByFields": "OBJECTID",
            "resultOffset": offset,
            "resultRecordCount": size,
            "f": "geojson",
        }
    )
    return f"{NI_SERVICES}/{service}/FeatureServer/{layer}/query?{query}"


EPA_EVIDENCE = 'the EPA\'s own catalogue record (<https://gis.epa.ie/geonetwork/srv/api/records/{record}/formatters/xml>, linked from the WFS capabilities) says "Data is for public use under Creative Commons CC-By 4.0" and links the licence; read 2026-11-16'

DAERA_PAGE = "<https://www.daera-ni.gov.uk/articles/wmu-spatial-datasets>"

NOT_SERVICE = "The same dataset's ArcGIS service ({service}) carries no licence text of its own and is not used; the download is an older edition, so its features differ from the service's."

LAYERS = (
    Layer(
        "epa-rivers",
        "Irish EPA river network routes (EPA:WATER_RIVNETROUTES, stream order 4 and above, and every line through a lough or tidal water)",
        wfs_url("WATER_RIVNETROUTES", "ORDER_>=4 OR Continua IN ('L','T','C')"),
        EPA_LICENCE,
        EPA_ATTRIBUTION,
        EPA_EVIDENCE.format(record="c4043e19-38ec-4120-a588-8cd01ac94a9c"),
    ),
    Layer(
        "epa-lakes",
        "Irish EPA lake water bodies (EPA:WFD_LAKEWATERBODIES_CYCLE3)",
        wfs_url("WFD_LAKEWATERBODIES_CYCLE3"),
        EPA_LICENCE,
        EPA_ATTRIBUTION,
        EPA_EVIDENCE.format(record="00e92dc9-cb26-4858-889c-0b9b6ea9c9be"),
    ),
    Layer(
        "epa-tidal",
        "Irish EPA transitional water bodies (EPA:WFD_TRANSITIONALWATERBODIES_CYCLE3)",
        wfs_url("WFD_TRANSITIONALWATERBODIES_CYCLE3"),
        EPA_LICENCE,
        EPA_ATTRIBUTION,
        EPA_EVIDENCE.format(record="5b3cd1d5-b2d7-4210-a821-0f6231129d58"),
    ),
    Layer(
        "epa-coastal",
        "Irish EPA coastal water bodies (EPA:WFD_COASTALWATERBODIES_CYCLE3), the outlines a [[sea]] entry may take",
        wfs_url("WFD_COASTALWATERBODIES_CYCLE3"),
        EPA_LICENCE,
        EPA_ATTRIBUTION,
        EPA_EVIDENCE.format(record="0b6c2e90-e56f-4cce-927e-57e86e9a60a3").replace(
            "read 2026-11-16", "read 2026-11-19"
        ),
    ),
    Layer(
        "ni-rivers",
        "DAERA Northern Ireland River Segments (OpenDataNI download riversegmentgml.zip, stream order 4 and above)",
        "https://www.daera-ni.gov.uk/sites/default/files/publications/doe/riversegmentgml.zip",
        OGL_LICENCE,
        "Contains public sector information licensed under the Open Government Licence v3.0. Source: Northern Ireland Environment Agency Water Management Unit, DAERA.",
        f"DAERA's own page {DAERA_PAGE} links 'Northern Ireland River Segments' to NIEA Water Management Unit's OpenDataNI record (<https://www.opendatani.gov.uk/@northern-ireland-environment-agency-water-management-unit/https-www-daera-ni-gov-uk-sites-default-files-publications-doe-riversegmentgml-zip>), whose licence is the UK Open Government Licence, and whose files are this download; read 2026-11-16. "
        + NOT_SERVICE.format(service="RiverSegments"),
        archive=True,
        min_order=MIN_ORDER,
    ),
    Layer(
        "ni-lakes",
        "DAERA Lakes of Northern Ireland (Lakes_of_Northern_Ireland)",
        arcgis_url("Lakes_of_Northern_Ireland", 0, "1=1"),
        OGL_LICENCE,
        "DAERA NIEA, contains OSNI information licensed under OGL v3.0.",
        "the publisher's ArcGIS item 5acc99bfd09e432a9db6d72272b96174 (owner DAERA_OpenContent) names this exact service and states the Open Government Licence v3.0, crediting DAERA/NIEA and OSNI; DAERA's Water Management Unit datasets page links the same record. Found by ck-reviewer-1, read 2026-11-16 (a copy of the item is kept with the CK-348 spec reviews, sha256 26e341c2...)",
        pages=lambda offset: arcgis_url("Lakes_of_Northern_Ireland", 0, "1=1", offset),
    ),
    Layer(
        "ni-tidal",
        "DAERA Northern Ireland Transitional Waters 2009-2015 (OpenDataNI download transitionalwaterbodiesgml.zip)",
        "https://admin.opendatani.gov.uk/dataset/42e0d654-e973-4c45-83a4-c19c57b33a90/resource/3dbb9f72-79db-41ee-afd5-cb5b935914db/download/transitionalwaterbodiesgml.zip",
        OGL_LICENCE,
        "Contains public sector information licensed under the Open Government Licence v3.0. Source: Northern Ireland Environment Agency, DAERA.",
        f"DAERA's own page {DAERA_PAGE} links 'Northern Ireland Transitional Waters (2009 - 2015)' to the OpenDataNI record (<https://www.opendatani.gov.uk/@northern-ireland-environment-agency-water-management-unit/norther>), whose licence is the UK Open Government Licence, and whose files include this download; read 2026-11-16. "
        + NOT_SERVICE.format(service="TransitionalWaterBodiesNewURLs layer 1"),
        archive=True,
    ),
)


def _download(url: str, path: Path) -> None:
    from ireland_grid import download  # noqa: PLC0415 -- needs numpy, which only `fetch` borrows

    download(url, path)


def _stored(url: str, path: Path) -> dict[str, Any]:
    _download(url, path)
    result: dict[str, Any] = json.loads(path.read_text(encoding="utf-8"))
    return result


def _fetch_layer(layer: Layer, source: Path) -> tuple[list[str], list[Any], dict[str, str]]:
    """The addresses read, the features, and the SHA-256 of any archive."""
    if layer.archive:
        archive = source / f"{layer.key}.zip"
        _download(layer.url, archive)
        collection = gml_from_archive(archive, layer.min_order)
        return (
            [layer.url],
            collection["features"],
            {"archive_sha256": hashlib.sha256(archive.read_bytes()).hexdigest()},
        )
    if layer.pages is not None:
        urls: list[str] = []
        features: list[Any] = []
        offset = 0
        while True:
            page_url = layer.pages(offset)
            page = source / f"{layer.key}.page{offset // PAGE_SIZE}.json"
            body = _stored(page_url, page)
            page.unlink()
            urls.append(page_url)
            features += body["features"]
            if (
                not body.get("properties", {}).get("exceededTransferLimit", False)
                and len(body["features"]) < PAGE_SIZE
            ):
                return urls, features, {}
            offset += PAGE_SIZE
    target = source / f"{layer.key}.json"
    body = _stored(layer.url, target)
    if body.get("numberMatched", len(body["features"])) != len(body["features"]):
        message = f"fetch: {layer.key} returned {len(body['features'])} of {body['numberMatched']} features"
        raise WatersError(message)
    return [layer.url], body["features"], {}


def fetch(source: Path, *, force: bool, today: str | None = None) -> dict[str, Any]:
    """`fetch`: the confirmed layers into the cache, and a manifest of each one's address, day, features and SHA-256."""
    used = [layer for layer in LAYERS if layer.confirmed]
    outputs = (
        [source / f"{layer.key}.{'zip' if layer.archive else 'json'}" for layer in used]
        + [source / f"{layer.key}.json" for layer in used if layer.archive]
        + [source / MANIFEST]
    )
    present = [p.name for p in outputs if p.exists()]
    if present and not force:
        message = f"fetch: {', '.join(present)} already in {source}; pass --force to fetch again"
        raise WatersError(message)
    source.mkdir(parents=True, exist_ok=True)
    for path in outputs:
        path.unlink(missing_ok=True)
    day = today or date.today().isoformat()
    manifest: dict[str, Any] = {"fetched": day, "layers": [], "left_out": []}
    for layer in LAYERS:
        if not layer.confirmed:
            manifest["left_out"].append(
                {
                    "key": layer.key,
                    "title": layer.title,
                    "reason": f"licence not confirmed: {layer.evidence}",
                }
            )
            continue
        urls, fetched, extra = _fetch_layer(layer, source)
        # the server's per-request feature ids are dropped, so the same data is the same bytes
        features = [
            {
                "type": "Feature",
                "properties": f.get("properties", {}),
                "geometry": f.get("geometry"),
            }
            for f in fetched
        ]
        target = source / f"{layer.key}.json"
        target.write_text(
            json.dumps({"type": "FeatureCollection", "features": features}, separators=(",", ":")),
            encoding="utf-8",
        )
        manifest["layers"].append(
            {
                "key": layer.key,
                "title": layer.title,
                "addresses": urls,
                "day": day,
                "features": len(features),
                "sha256": hashlib.sha256(target.read_bytes()).hexdigest(),
                "licence": layer.licence,
                **extra,
            }
        )
    (source / MANIFEST).write_text(
        json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8"
    )
    return manifest


def load_surveys(source: Path) -> Surveys:
    """The cache as plain values; a layer that was not fetched is named in `missing`."""
    manifest_path = source / MANIFEST
    if not manifest_path.exists():
        message = (
            f"{manifest_path} is missing: run `import_waters.py fetch --source {source}` first"
        )
        raise WatersError(message)
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    present = {layer["key"]: layer for layer in manifest["layers"]}

    def read(key: str) -> dict[str, Any] | None:
        return (
            json.loads((source / f"{key}.json").read_text(encoding="utf-8"))
            if key in present
            else None
        )

    surveys = Surveys()
    for key, parse in (("epa-rivers", epa_segments), ("ni-rivers", ni_segments)):
        if (data := read(key)) is not None:
            surveys.rivers += [
                s
                for s in parse(data)
                if s.order >= MIN_ORDER or (s.source == "epa" and s.continua in ("L", "T", "C"))
            ]
    for key, source_name, code, name, area, target in (
        (
            "epa-lakes",
            "epa",
            "EU_CD",
            "NAME",
            lambda p: float(p.get("AreaKm2") or 0),
            surveys.lakes,
        ),
        (
            "ni-lakes",
            "ni",
            "lake_code",
            "name",
            lambda p: float(p.get("squ_metre") or 0) / 1e6,
            surveys.lakes,
        ),
        (
            "epa-tidal",
            "epa",
            "EU_CD",
            "NAME",
            lambda p: float(p.get("AreaKm2") or 0),
            surveys.tidal,
        ),
        (
            "epa-coastal",
            "epa",
            "EU_CD",
            "NAME",
            lambda p: float(p.get("AreaKm2") or 0),
            surveys.coastal,
        ),
        (
            "ni-tidal",
            "ni",
            "EU_CD",
            "NAME",
            lambda p: float(p.get("Shape_Area") or 0) / 1e6,
            surveys.tidal,
        ),
    ):
        if (data := read(key)) is not None:
            target.extend(outlines(data, source_name, code, name, area))
    surveys.layers = [
        {
            "title": v["title"],
            "features": v["features"],
            "day": v["day"],
            "sha256": v["sha256"],
            "licence": v["licence"],
        }
        for v in manifest["layers"]
    ]
    if "ni-tidal" not in present:
        surveys.missing.append(
            "Northern Ireland's tidal outlines: no layer with a confirmed licence, so its estuaries are unchanged and slice 4 authors them as polygon edits"
        )
    if "epa-coastal" not in present:
        surveys.missing.append(
            "The coastal outlines: not in the cache, so a [[sea]] entry can open a mouth only by its points"
        )
    surveys.missing.append(
        "Northern Ireland's river names: the survey has none, so every Northern Ireland river is named by hand in waters.toml"
    )
    return surveys


ELEVATION_OFFSET = 11_000


def terrain_keys(map_dir: Path) -> dict[str, RGB]:
    """The key colour of each terrain name from `terrain.toml`."""
    rules = tomllib.loads((map_dir / "terrain.toml").read_text(encoding="utf-8"))
    keys = {}
    for entry in rules["terrain"]:
        text = entry["key"].lstrip("#")
        keys[entry["name"]] = (int(text[0:2], 16), int(text[2:4], 16), int(text[4:6], 16))
    return keys


def _pixels(image: Image.Image) -> Iterable[Any]:
    """The pixels of an image in row order (Pillow renamed `getdata`)."""
    return getattr(image, "get_flattened_data", image.getdata)()


def read_map(map_dir: Path) -> MapGrid:
    """The map's crop, terrain classes and elevations (metres)."""
    from PIL import Image  # noqa: PLC0415 -- only the images need it

    document = tomllib.loads((map_dir / "map.toml").read_text(encoding="utf-8"))["crop"]
    crop = Crop(
        (document["origin"][0], document["origin"][1]), document["width"], document["height"]
    )
    classes = {key: NAMES.index(name) for name, key in terrain_keys(map_dir).items()}
    with Image.open(map_dir / "terrain.png") as image:
        if image.size != (crop.width, crop.height):
            message = f"terrain.png is {image.size}, map.toml says {(crop.width, crop.height)}"
            raise WatersError(message)
        pixels = list(_pixels(image.convert("RGB")))
    with Image.open(map_dir / "elevation.png") as image:
        heights = list(_pixels(image))
    terrain = []
    for row in range(crop.height):
        try:
            terrain.append([classes[pixels[row * crop.width + c]] for c in range(crop.width)])
        except KeyError as error:
            message = f"terrain.png has a pixel that is not a key of terrain.toml: {error}"
            raise WatersError(message) from None
    elevation = [
        [float(heights[r * crop.width + c]) - ELEVATION_OFFSET for c in range(crop.width)]
        for r in range(crop.height)
    ]
    return MapGrid(crop, terrain, elevation)


PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"

STORED_BLOCK = 65_535


def _chunk(kind: bytes, data: bytes) -> bytes:
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def png_bytes(rows: Sequence[Sequence[int]], keys: dict[str, RGB]) -> bytes:
    """`water.png` as a fixed PNG encoding: 4-bit palette (black, then the seven terrain keys in `NAMES` order), filter 0 on
    every row, and zlib *stored* blocks of up to 65,535 bytes, so the bytes are the same whatever Pillow or zlib is installed."""
    width, height = len(rows[0]), len(rows)
    raw = bytearray()
    for row in rows:
        raw.append(0)
        indices = [0 if value == UNCHANGED else value + 1 for value in row]
        indices += [0] * (width % 2)
        raw.extend(high << 4 | low for high, low in zip(indices[0::2], indices[1::2], strict=True))
    stream = bytearray(b"\x78\x01")
    for start in range(0, len(raw), STORED_BLOCK):
        block = raw[start : start + STORED_BLOCK]
        final = start + STORED_BLOCK >= len(raw)
        stream += struct.pack("<BHH", 1 if final else 0, len(block), len(block) ^ 0xFFFF) + block
    stream += struct.pack(">I", zlib.adler32(bytes(raw)))
    palette = b"".join(bytes(colour) for colour in (BLACK, *(keys[name] for name in NAMES)))
    return (
        PNG_SIGNATURE
        + _chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 4, 3, 0, 0, 0))
        + _chunk(b"PLTE", palette)
        + _chunk(b"IDAT", bytes(stream))
        + _chunk(b"IEND", b"")
    )


def write_water_png(path: Path, rows: Sequence[Sequence[int]], keys: dict[str, RGB]) -> None:
    """`water.png`: the key colour of the new terrain where a cell changes, black everywhere else (`png_bytes`)."""
    path.write_bytes(png_bytes(rows, keys))


def read_locations(path: Path) -> dict[str, LatLon]:
    """Locations from a scenario's `locations.toml`: id, lat and lon."""
    document = tomllib.loads(path.read_text(encoding="utf-8"))
    return {
        entry["id"]: (float(entry["lat"]), float(entry["lon"]))
        for entry in document.get("location", [])
    }


def _refuse_existing(paths: Sequence[Path], force: bool) -> None:
    present = [p.name for p in paths if p.exists()]
    if present and not force:
        message = f"{', '.join(present)} already exists in {paths[0].parent}; pass --force to overwrite it"
        raise SystemExit(message)


def main(argv: Sequence[str] | None = None) -> int:
    """Runs one of the three commands."""
    parser = argparse.ArgumentParser(
        description=(
            "Import tooling for Ireland's rivers, loughs and tidal outlines "
            "(CK-348, slice 3 of the rivers design)."
        )
    )
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("fetch", "propose", "build"):
        command = commands.add_parser(name)
        command.add_argument(
            "--source", type=Path, required=True, help="the download cache (not committed)"
        )
        command.add_argument("--force", action="store_true", help="overwrite an existing output")
        if name != "fetch":
            command.add_argument(
                "--out", type=Path, required=True, help="where the outputs are written"
            )
            command.add_argument(
                "--map",
                type=Path,
                default=HERE,
                help="the map directory to read (default: beside this script)",
            )
        if name == "build":
            command.add_argument(
                "--waters", type=Path, help="the list (default: waters.toml in the map directory)"
            )
            command.add_argument(
                "--locations",
                type=Path,
                help="a scenario's locations.toml: each location's cell keeps its terrain",
            )
    arguments = parser.parse_args(argv)
    try:
        if arguments.command == "fetch":
            manifest = fetch(arguments.source, force=arguments.force)
            for layer in manifest["layers"]:
                print(f"{layer['key']}: {layer['features']} features, sha256 {layer['sha256']}")
            for layer in manifest["left_out"]:
                print(f"{layer['key']}: left out, {layer['reason']}")
            return 0
        surveys = load_surveys(arguments.source)
        grid = read_map(arguments.map)
        arguments.out.mkdir(parents=True, exist_ok=True)
        if arguments.command == "propose":
            target = arguments.out / "waters.toml"
            _refuse_existing([target], arguments.force)
            target.write_text(propose_waters(surveys, grid), encoding="utf-8")
            print(f"wrote {target}")
            return 0
        waters_path = arguments.waters or arguments.map / "waters.toml"
        text = waters_path.read_text(encoding="utf-8")
        outputs = [arguments.out / n for n in ("rivers.toml", "water.png", "waters-report.md")]
        _refuse_existing(outputs, arguments.force)
        locations = read_locations(arguments.locations) if arguments.locations else {}
        result = build_waters(
            parse_waters(text),
            surveys,
            grid,
            locations,
            hashlib.sha256(text.encode("utf-8")).hexdigest(),
        )
        outputs[0].write_text(result.rivers_toml, encoding="utf-8")
        write_water_png(outputs[1], result.water, terrain_keys(arguments.map))
        outputs[2].write_text(result.report, encoding="utf-8")
        for path in outputs:
            print(f"wrote {path} sha256 {hashlib.sha256(path.read_bytes()).hexdigest()}")
    except WatersError as error:
        raise SystemExit(f"import_waters: {error}") from None
    return 0
