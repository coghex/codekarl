"""Atomic file commits, scenario loading, and stored-network schema validation."""

import datetime
import hashlib
import json
import tempfile
import tomllib
from fractions import Fraction
from itertools import pairwise
from pathlib import Path
from typing import Any

from .crossings import crossing_cost
from .geometry import _COST_SCALE, Cell, ground_mark, read_rasters, snapshot_matches, terrain_costs
from .graph import RiverIndex, dump_roads, read_locations, validate_hand_list
from .water_geometry import _SEA_LAYER, sea_distance_layer, sea_distance_png


def json_bytes(value: Any) -> bytes:  # noqa: ANN401  # Proposal and graph records carry JSON tables.
    """Encode persisted JSON in a stable, machine-independent form."""
    return (
        json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False) + "\n"
    ).encode("utf-8")


def atomic_write(path: Path, data: bytes) -> None:
    """Replace a file only after its complete new contents have been written."""
    path.parent.mkdir(parents=True, exist_ok=True)
    name = ""
    try:
        with tempfile.NamedTemporaryFile(
            dir=path.parent, prefix=".network-", delete=False
        ) as stream:
            name = stream.name
            stream.write(data)
        Path(name).replace(path)
    finally:
        if name:
            Path(name).unlink(missing_ok=True)


def commit_files(replacements: dict[Path, bytes | None]) -> None:  # noqa: PLR0912  # Rollback handles missing files and retained backups.
    """Stage all outputs and roll back a failed multi-file publication."""
    staged: dict[Path, Path] = {}
    backups: list[tuple[Path, Path | None]] = []
    preserve_backups = False
    try:
        for path, data in replacements.items():
            path.parent.mkdir(parents=True, exist_ok=True)
            if data is not None:
                with tempfile.NamedTemporaryFile(
                    dir=path.parent, prefix=".network-stage-", delete=False
                ) as stream:
                    staged[path] = Path(stream.name)
                    stream.write(data)
        for path, data in replacements.items():
            backup = None
            if path.exists():
                with tempfile.NamedTemporaryFile(
                    dir=path.parent, prefix=".network-backup-", delete=False
                ) as stream:
                    backup = Path(stream.name)
                backup.unlink()
                path.replace(backup)
            backups.append((path, backup))
            if data is not None:
                staged[path].replace(path)
    except BaseException as error:
        failures = []
        for path, backup in reversed(backups):
            try:
                path.unlink(missing_ok=True)
                if backup is not None:
                    backup.replace(path)
            except OSError as rollback_error:
                failures.append(f"{path}: {rollback_error}; backup {backup}")
        if failures:
            preserve_backups = True
            raise RuntimeError(
                "publication failed; restore retained backups: " + "; ".join(failures)
            ) from error
        raise
    finally:
        for path in staged.values():
            path.unlink(missing_ok=True)
        if not preserve_backups:
            for _, backup in backups:
                if backup is not None:
                    backup.unlink(missing_ok=True)


def proposal_seal(proposal: dict[str, Any]) -> str:
    """Bind pending content and picture hashes to its review entry."""
    return hashlib.sha256(
        json_bytes({key: value for key, value in proposal.items() if key != "seal"})
    ).hexdigest()


def layer_bytes(map_dir: Path) -> bytes:
    """The encoded sea distance layer of a map's terrain."""
    layers = read_rasters(map_dir)
    return sea_distance_png(sea_distance_layer(layers["kind"], layers["origin"]))


def accept_pending(
    pending: Path, files: dict[str, Path], report: Path, log: Path, record: str
) -> None:
    """Publish the complete pictured proposal if all of its inputs still match."""
    if not record.strip():
        raise ValueError("record must not be empty")
    if not pending.exists():
        raise ValueError("no proposal")
    proposal = json.loads(pending.read_bytes())
    if not proposal["complete"]:
        raise ValueError("proposal is blocked")
    if not snapshot_matches(files, proposal["inputs"]):
        raise ValueError("proposal inputs changed; build again")
    seal = proposal.get("seal")
    if (
        not seal
        or seal != proposal_seal(proposal)
        or not log.exists()
        or f"Proposal seal: {seal}" not in log.read_text(encoding="utf-8")
    ):
        raise ValueError("proposal seal does not match its review entry")
    for name, expected in proposal.get("pictures", {}).items():
        picture = (pending.parent / name).resolve()
        if (
            not picture.is_relative_to(pending.parent.resolve())
            or not picture.is_file()
            or hashlib.sha256(picture.read_bytes()).hexdigest() != expected
        ):
            raise ValueError(f"proposal picture changed: {name}")
    baseline = proposal["baseline"]
    for name in proposal["candidates"]:
        baseline["links"][name]["record"] = record
    baseline_bytes = json_bytes(baseline)
    graph = proposal["graph"]
    graph["baseline_sha256"] = hashlib.sha256(baseline_bytes).hexdigest()
    graph["hand_list_sha256"] = proposal["inputs"]["hand"]
    for link in graph["link"]:
        metadata = json.loads(link["record"])
        metadata.update(baseline["links"][link["id"]])
        link["record"] = json.dumps(
            metadata, sort_keys=True, separators=(",", ":"), ensure_ascii=False
        )
    road_bytes = dump_roads(graph).encode("utf-8")
    report_bytes = (
        proposal["report"]
        .replace("# Proposed travel network", "# Travel network", 1)
        .encode("utf-8")
    )
    log_bytes = (log.read_bytes() if log.exists() else b"") + f"\nAccepted: {record}\n".encode()
    layers: dict[Path, bytes | None] = {}
    if "sea_distance_sha256" in graph:
        layer = layer_bytes(files["map"].parent)
        if hashlib.sha256(layer).hexdigest() != graph["sea_distance_sha256"]:
            raise ValueError("proposal sea distance layer differs from the map; build again")
        layers[files["sea_distance"]] = layer
    if not snapshot_matches(files, proposal["inputs"]):
        raise ValueError("proposal inputs changed during acceptance; build again")
    commit_files(
        {
            **layers,
            files["baseline"]: baseline_bytes,
            files["stored"]: road_bytes,
            report: report_bytes,
            log: log_bytes,
            pending: None,
        }
    )


def course_ground_mark(course: list[Cell], layers: dict[str, Any], index: RiverIndex) -> str:
    """Record every supporting cell and every river crossing of a course.

    Each cell carries its terrain, its land or water and its elevation. Fertility is a cost of a course, not part of its
    ground (owner decision r131, CK-420): a change of fertility alone leaves an approved course as it was approved.
    """
    crossings: list[tuple[Any, ...]] = []
    for position, (start, end) in enumerate(pairwise(course)):
        crossings.extend(
            (position, river, str(t), str(width)) for river, t, width in index.crossings(start, end)
        )
    return ground_mark(
        course,
        layers["terrain"],
        layers["land"],
        layers["elevation"],
        crossings=tuple(crossings),
    )


def input_files(map_dir: Path, scenario: Path, *, include_seed: bool = False) -> dict[str, Path]:
    """Name every file that determines a proposal and its stored-ID state."""
    result = {
        "hand": scenario / "network.toml",
        "locations": scenario / "locations.toml",
        "baseline": scenario / "courses-approved.json",
        "stored": scenario / "roads.toml",
        "map": map_dir / "map.toml",
        "terrain_rules": map_dir / "terrain.toml",
        "terrain": map_dir / "terrain.png",
        "elevation": map_dir / "elevation.png",
        "fertility": map_dir / "fertility.png",
        "rivers": map_dir / "rivers.toml",
        "sea_distance": scenario / _SEA_LAYER,
    }
    if include_seed:
        result["seed"] = scenario / "network-seed.json"
    return result


def load_context(map_dir: Path, scenario: Path) -> dict[str, Any]:
    """Read the hand list, scenario and map layers used by all commands."""
    layers = read_rasters(map_dir)
    hand = tomllib.loads((scenario / "network.toml").read_text(encoding="utf-8"))
    hand.setdefault("link", [])
    places = read_locations(scenario / "locations.toml", layers["origin"])
    validate_hand_list(hand, places, layers["land"], layers["origin"])
    terrain_rules = tomllib.loads((map_dir / "terrain.toml").read_text(encoding="utf-8"))["terrain"]
    terrain_names_expected = {
        entry["name"] for entry in terrain_rules if entry["kind"] not in {"sea", "lake"}
    }
    terrain_names_given = set(hand["costs"]["terrain"])
    if terrain_names_expected != terrain_names_given:
        raise ValueError(
            f"costs terrain: unknown or missing keys {sorted(terrain_names_expected ^ terrain_names_given)}"
        )
    rivers = tomllib.loads((map_dir / "rivers.toml").read_text(encoding="utf-8"))["stretch"]
    index = RiverIndex(rivers, layers["origin"])
    costs = hand["costs"]
    ground_costs = terrain_costs(
        layers["terrain"],
        layers["fertility"],
        {k: str(v) for k, v in costs["terrain"].items()},
        str(costs["fertile"]),
    )
    options = {
        "reuse": round(Fraction(str(costs["reuse"])) * _COST_SCALE),
        "slope": round(Fraction(str(costs["slope"])) * _COST_SCALE),
        "elevation": layers["elevation"],
        "crossing_fn": crossing_cost(
            index, str(costs["crossing_base"]), str(costs["crossing_per_m"])
        ),
    }
    return {
        "layers": layers,
        "hand": hand,
        "places": places,
        "rivers": rivers,
        "index": index,
        "costs": ground_costs,
        "options": options,
        "hashes": {
            "terrain": hashlib.sha256((map_dir / "terrain.png").read_bytes()).hexdigest(),
            "rivers": hashlib.sha256((map_dir / "rivers.toml").read_bytes()).hexdigest(),
        },
    }


# What the loader reads of a stored network, field by field (`crates/map/src/network.rs` and `water.rs`): a spec is ("int",),
# ("str",), ("bool",), ("tuple", (specs...)), ("list", spec) or ("dict", {field: spec}).
_STR, _BOOL = ("str",), ("bool",)

_U8, _U32, _U64 = ("uint", 8), ("uint", 32), ("uint", 64)

_I32, _I64 = ("sint", 32), ("sint", 64)

_CELL = ("tuple", (_I32, _I32))

_STORED_TOP: dict[str, tuple[Any, ...]] = {
    "format": _U32,
    "hand_list_sha256": _STR,
    "baseline_sha256": _STR,
    "next_node_id": _U64,
    "next_stretch_id": _U64,
    "cell_side_mm": ("list", _U64),
    "river_width_mm": _I64,
    "terrain_sha256": _STR,
    "rivers_sha256": _STR,
    "sea_distance": _STR,
    "sea_distance_sha256": _STR,
    "next_landing_id": _U64,
}

_STORED_TABLES: dict[str, dict[str, tuple[Any, ...]]] = {
    "node": {"id": _U64, "kind": _STR, "cell": _CELL, "place": _STR},
    "stretch": {
        "id": _U64,
        "from": _U64,
        "to": _U64,
        "cells": ("list", _CELL),
        "length_m": _U64,
        "category": _STR,
        "level": _U8,
        "tidal": _BOOL,
        "crossings": (
            "list",
            ("dict", {"river": _STR, "width_tenths_m": _U64, "kind": _STR}),
        ),
        "wades": (
            "list",
            ("dict", {"river": _STR, "width_tenths_m": _U64, "along_m": _U64}),
        ),
        "landing_from": _U64,
        "landing_to": _U64,
    },
    "link": {
        "id": _STR,
        "road": _STR,
        "from_node": _U64,
        "to_node": _U64,
        "stretches": ("list", ("tuple", (_U64, _STR))),
        "record": _STR,
    },
    "join": {"link": _STR, "end": _STR, "parent": _STR, "node": _U64, "along_m": _U64},
    "road": {"id": _STR, "name": _STR, "links": ("list", _STR)},
    "access": {"place": _STR, "quality": _STR, "landing": _U64},
    "water_class": {"id": _STR, "reach_m": _U32, "sea_going": _BOOL, "bodies": _U64},
    "river_break": {
        "name": _STR,
        "stretch": _STR,
        "cell": _CELL,
        "above": _U64,
        "below": _U64,
    },
    "mark": {"place": _STR},
    "joint": {"id": _U64, "stretch": _STR, "cell": _CELL},
    "reach": {
        "id": _U64,
        "stretch": _STR,
        "from": _U64,
        "to": _U64,
        "usable": _BOOL,
        "length_mm": _U64,
        "kind": _STR,
        "begin": _U32,
        "end": _U32,
    },
    "water_join": {
        "reach": _U64,
        "to_reach": _U64,
        "cell": _CELL,
        "classes": ("list", _STR),
    },
    "landing": {
        "id": _U64,
        "node": _U64,
        "bank": _STR,
        "survey": _STR,
        "shore": _CELL,
        "run": _U32,
        "cell": _CELL,
        "joint": _U64,
        "crossing": _U64,
        "end": _STR,
        "approach_m": _U64,
        "bodies": ("list", _I64),
    },
    "strait": {
        "place": _STR,
        "from": _U64,
        "to": _U64,
        "length_m": _U64,
        "classes": ("list", _STR),
    },
}

_KIND_NAMES = {"str": "a string", "bool": "a boolean"}


def _spec_problem(  # noqa: PLR0911, PLR0912  # One walk over the kinds of stored value.
    value: object, spec: tuple[Any, ...], path: str
) -> str | None:
    """Why a stored value is not what its spec says (naming the part and the type found), or None."""
    found = type(value).__name__
    kind = spec[0]
    if kind in {"uint", "sint"}:
        if not isinstance(value, int) or isinstance(value, bool):
            return f"{path} is {found}, not an integer"
        bits = spec[1]
        low, high = (0, 2**bits) if kind == "uint" else (-(2 ** (bits - 1)), 2 ** (bits - 1))
        if not low <= value < high:
            name = f"{'an unsigned' if kind == 'uint' else 'a signed'} {bits}-bit integer"
            return f"{path} is {value}, not {name}"
        return None
    if kind == "str":
        ok = isinstance(value, str)
    elif kind == "bool":
        ok = isinstance(value, bool)
    elif kind == "tuple":
        if not isinstance(value, list) or len(value) != len(spec[1]):
            return f"{path} is {found}, not a list of {len(spec[1])}"
        for number, (item, part) in enumerate(zip(value, spec[1], strict=True)):
            problem = _spec_problem(item, part, f"{path}[{number}]")
            if problem:
                return problem
        return None
    elif kind == "list":
        if not isinstance(value, list):
            return f"{path} is {found}, not a list"
        for number, item in enumerate(value):
            problem = _spec_problem(item, spec[1], f"{path}[{number}]")
            if problem:
                return problem
        return None
    else:
        if not isinstance(value, dict):
            return f"{path} is {found}, not a table"
        for name, part in spec[1].items():
            if name in value:
                problem = _spec_problem(value[name], part, f"{path}.{name}")
                if problem:
                    return problem
        for name in value:
            if name not in spec[1]:
                return f"{path}.{name} is not a stored field"
        return None
    return None if ok else f"{path} is {found}, not {_KIND_NAMES[kind]}"


def check_stored_integers(graph: dict[str, Any]) -> None:
    """Refuse a stored network whose values are not what the loader reads, naming the table, entry, field and type found.

    Everything that reads the stored network afterwards (the id allocators, the keys that hash entries, the course checks, the
    comparison of entries) can take its numbers as numbers and its lists as lists: a string, an array, a table, a date, a float
    of a whole value or a boolean where an integer belongs stops here.
    """
    for field in graph:
        if field not in _STORED_TOP and field not in _STORED_TABLES:
            raise ValueError(f"stored network {field} is not a stored field")
    for field, spec in _STORED_TOP.items():
        if field in graph:
            problem = _spec_problem(graph[field], spec, field)
            if problem:
                raise ValueError(f"stored network {problem}")
    for table, fields in _STORED_TABLES.items():
        entries = graph.get(table, [])
        if not isinstance(entries, list):
            raise ValueError(
                f"stored network {table} is {type(entries).__name__}, not a table list"
            )
        for number, entry in enumerate(entries):
            if not isinstance(entry, dict):
                raise ValueError(f"stored network {table} entry {number} is not a table")
            problem = _spec_problem(entry, ("dict", fields), "")
            if problem:
                raise ValueError(f"stored network {table} entry {number}: {problem.lstrip('.')}")
    _refuse_dates(graph, "")


def _refuse_dates(value: object, path: str) -> None:
    """Refuse a TOML date or time anywhere in a stored network: the comparison and the writer carry plain values only."""
    if isinstance(value, datetime.date | datetime.time):
        raise ValueError(
            f"stored network {path.lstrip('.')} is {type(value).__name__}, a date or time"
        )
    if isinstance(value, dict):
        for name, item in value.items():
            _refuse_dates(item, f"{path}.{name}")
    elif isinstance(value, list):
        for number, item in enumerate(value):
            _refuse_dates(item, f"{path}[{number}]")
