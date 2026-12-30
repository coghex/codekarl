"""Data structures and TOML parser/validator for waters.toml."""

from __future__ import annotations

import collections
import json
import tomllib
from collections.abc import Sequence
from dataclasses import dataclass, field
from typing import Any

from .model import MAX_WIDTH_M, RIVER_ID, LatLon, WatersError


@dataclass(frozen=True)
class Settings:
    """`[settings]`: the width rule, the simplification and the tier steps."""

    a: float = 2.3
    b: float = 0.4
    simplify_m: float = 8.0
    tier_steps: tuple[int, int, int] = (0, 14, 24)


@dataclass(frozen=True)
class RiverDef:
    """`[[river]]`: a river and the survey lines that make it up."""

    id: str
    name: str
    tier: int
    epa_names: tuple[str, ...] = ()
    rwb_codes: tuple[str, ...] = ()
    segments: tuple[
        str, ...
    ] = ()  # survey segment codes, for a line that has no name and no water-body code (CK-354 rule 9)


@dataclass(frozen=True)
class LoughDef:
    """`[[lough]]`: a lough taken from the survey, added or redrawn."""

    name: str
    source: str
    mode: str
    keep_existing: bool = False
    reason: str = ""


@dataclass(frozen=True)
class KeepDef:
    """`[[keep]]`: the cell that holds a point keeps its present terrain."""

    id: str
    reason: str
    point: LatLon


@dataclass(frozen=True)
class SeaDef:
    """`[[sea]]`: cells the owner adds to the tidal cells (CK-354 rule 10): a coastal outline of the survey, or the cells that hold
    points (how a mouth narrower than a cell is opened)."""

    name: str
    reason: str
    source: str | None = None
    points: tuple[LatLon, ...] = ()


@dataclass(frozen=True)
class ReservoirDef:
    """`[[reservoir]]`: a modern reservoir whose outline is not water."""

    name: str
    source: str
    reason: str


@dataclass(frozen=True)
class Correction:
    """`[[correction]]`: a width, segments to leave out, or a hand-drawn course for a river."""

    id: str
    reason: str
    confidence: str
    river: str
    stretch: str | None = None
    width_m: tuple[float, float] | None = None
    width_factor: float | None = None
    omit: tuple[str, ...] = ()
    course: tuple[LatLon, ...] = ()
    replaces: tuple[str, ...] = ()
    kind: str = "river"

    def describe(self) -> str:
        """What the correction does, for the report."""
        if self.width_m is not None:
            what = f"width {self.width_m[0]:.1f} to {self.width_m[1]:.1f} m"
        elif self.width_factor is not None:
            what = f"width times {self.width_factor:g}"
        elif self.course:
            what = f"hand-drawn course of {len(self.course)} points for {len(self.replaces)} survey segments"
        else:
            what = f"leaves out {len(self.omit)} survey segments"
        return f"{self.id}: {what} ({self.confidence}): {self.reason}"


@dataclass(frozen=True)
class Waters:
    """The parsed `waters.toml`."""

    settings: Settings = field(default_factory=Settings)
    rivers: tuple[RiverDef, ...] = ()
    loughs: tuple[LoughDef, ...] = ()
    keeps: tuple[KeepDef, ...] = ()
    reservoirs: tuple[ReservoirDef, ...] = ()
    corrections: tuple[Correction, ...] = ()
    seas: tuple[SeaDef, ...] = ()


def _entry(kind: str, table: dict[str, Any], position: int, name_key: str) -> str:
    """How an entry is named in a refusal."""
    return f"{kind} #{position} ({table.get(name_key, '?')})"


def _keys(
    table: dict[str, Any], label: str, allowed: set[str], required: Sequence[str] = ()
) -> None:
    unknown = sorted(set(table) - allowed)
    if unknown:
        message = f"waters.toml: {label} has unknown keys {unknown}"
        raise WatersError(message)
    missing = [key for key in required if key not in table]
    if missing:
        message = f"waters.toml: {label} is missing {missing}"
        raise WatersError(message)


def _text(table: dict[str, Any], key: str, label: str, *, empty: bool = False) -> str:
    value = table.get(key, "")
    if not isinstance(value, str) or (not empty and not value.strip()):
        message = f"waters.toml: {label}: {key} must be a non-empty string"
        raise WatersError(message)
    return value


def _number(
    value: object, label: str, key: str, *, low: float = 0.0, high: float = MAX_WIDTH_M
) -> float:
    if isinstance(value, bool) or not isinstance(value, int | float) or not low < value <= high:
        message = f"waters.toml: {label}: {key} must be a number above {low:g} and at most {high:g}"
        raise WatersError(message)
    return float(value)


def _point(value: object, label: str, key: str) -> LatLon:
    if (
        not isinstance(value, list)
        or len(value) != 2  # noqa: PLR2004
        or not all(isinstance(v, int | float) and not isinstance(v, bool) for v in value)
    ):
        message = f"waters.toml: {label}: {key} must be a [latitude, longitude] pair"
        raise WatersError(message)
    return (float(value[0]), float(value[1]))


def _parse_settings(table: dict[str, Any]) -> Settings:
    _keys(table, "[settings]", {"a", "b", "simplify_m", "tier_steps"})
    base = Settings()
    steps = table.get("tier_steps", list(base.tier_steps))
    valid = (
        isinstance(steps, list)
        and len(steps) == 3  # noqa: PLR2004
        and all(isinstance(s, int) and not isinstance(s, bool) and 0 <= s <= 75 for s in steps)  # noqa: PLR2004
        and steps == sorted(steps)
    )
    if not valid:
        message = "waters.toml: [settings] tier_steps must be three whole numbers from 0 to 75, none smaller than the one before"
        raise WatersError(message)
    return Settings(
        a=_number(table.get("a", base.a), "[settings]", "a"),
        b=_number(table.get("b", base.b), "[settings]", "b", high=10.0),
        simplify_m=_number(
            table.get("simplify_m", base.simplify_m), "[settings]", "simplify_m", low=-1.0
        ),
        tier_steps=(steps[0], steps[1], steps[2]),
    )


def _code_list(source: dict[str, Any], key: str, label: str) -> tuple[str, ...]:
    """A river's `source` list: an array of non-empty strings (a string, a table or a number is refused, naming the river and the key)."""
    value = source.get(key, [])
    if not isinstance(value, list) or not all(isinstance(v, str) and v for v in value):
        message = f"waters.toml: {label}: source {key} must be a list of non-empty strings"
        raise WatersError(message)
    return tuple(value)


def _parse_river(table: dict[str, Any], position: int) -> RiverDef:
    label = _entry("[[river]]", table, position, "id")
    _keys(table, label, {"id", "name", "tier", "source"}, ("id", "name", "tier", "source"))
    identifier = _text(table, "id", label)
    if not RIVER_ID.fullmatch(identifier) or identifier == "sea":
        message = f"waters.toml: {label}: id must be 1 to 40 of a-z, 0-9 and -, and not sea"
        raise WatersError(message)
    name = _text(table, "name", label, empty=True)
    if not name.strip():
        message = (
            f"waters.toml: {label}: the name is empty (a river needs a name before it can be built)"
        )
        raise WatersError(message)
    if table["tier"] not in (1, 2, 3) or isinstance(table["tier"], bool):
        message = f"waters.toml: {label}: tier must be 1, 2 or 3"
        raise WatersError(message)
    source = table["source"]
    if not isinstance(source, dict):
        message = (
            f"waters.toml: {label}: source must be a table of epa_names, rwb_codes and/or segments"
        )
        raise WatersError(message)
    _keys(source, f"{label} source", {"epa_names", "rwb_codes", "segments"})
    names, codes, segments = (
        _code_list(source, key, label) for key in ("epa_names", "rwb_codes", "segments")
    )
    if not (names or codes or segments):
        message = f"waters.toml: {label}: source needs a list of epa_names, rwb_codes or segments of non-empty strings"
        raise WatersError(message)
    return RiverDef(identifier, name, table["tier"], names, codes, segments)


def _parse_sea(table: dict[str, Any], position: int) -> SeaDef:
    label = _entry("[[sea]]", table, position, "name")
    _keys(table, label, {"name", "reason", "source", "points"}, ("name", "reason"))
    if ("source" in table) == ("points" in table):
        message = f"waters.toml: {label}: needs exactly one of source or points"
        raise WatersError(message)
    name, reason = _text(table, "name", label), _text(table, "reason", label)
    if "source" in table:
        return SeaDef(name, reason, source=_text(table, "source", label))
    points = table["points"]
    if not isinstance(points, list) or not points:
        message = f"waters.toml: {label}: points must be a list of [latitude, longitude] pairs"
        raise WatersError(message)
    return SeaDef(name, reason, points=tuple(_point(p, label, "points") for p in points))


def _parse_correction(table: dict[str, Any], position: int) -> Correction:
    label = _entry("[[correction]]", table, position, "id")
    allowed = {
        "id",
        "reason",
        "confidence",
        "river",
        "stretch",
        "width_m",
        "width_factor",
        "omit",
        "course",
        "replaces",
        "kind",
    }
    _keys(table, label, allowed, ("id", "reason", "confidence", "river"))
    actions = [key for key in ("width_m", "width_factor", "omit", "course") if key in table]
    if len(actions) != 1:
        message = (
            f"waters.toml: {label}: needs exactly one of width_m, width_factor, omit or course"
        )
        raise WatersError(message)
    fields: dict[str, Any] = {
        "id": _text(table, "id", label),
        "reason": _text(table, "reason", label),
        "confidence": _text(table, "confidence", label),
        "river": _text(table, "river", label),
    }
    if "stretch" in table:
        fields["stretch"] = _text(table, "stretch", label)
        if actions[0] not in ("width_m", "width_factor"):
            message = f"waters.toml: {label}: stretch goes only with a width"
            raise WatersError(message)
    action = actions[0]
    if action == "width_m":
        value = table["width_m"]
        pair = value if isinstance(value, list) and len(value) == 2 else [value, value]  # noqa: PLR2004
        fields["width_m"] = (_number(pair[0], label, "width_m"), _number(pair[1], label, "width_m"))
    elif action == "width_factor":
        fields["width_factor"] = _number(table["width_factor"], label, "width_factor", high=100.0)
    elif action == "omit":
        codes = table["omit"]
        if (
            not isinstance(codes, list)
            or not codes
            or not all(isinstance(c, str) and c for c in codes)
        ):
            message = f"waters.toml: {label}: omit must be a list of survey segment codes"
            raise WatersError(message)
        fields["omit"] = tuple(codes)
    else:
        course = table["course"]
        replaces = table.get("replaces")
        if not isinstance(course, list) or len(course) < 2:  # noqa: PLR2004
            message = f"waters.toml: {label}: course must be a list of at least two [latitude, longitude] points"
            raise WatersError(message)
        if (
            not isinstance(replaces, list)
            or not replaces
            or not all(isinstance(c, str) and c for c in replaces)
        ):
            message = f"waters.toml: {label}: a course needs replaces, the survey segment codes it stands in for"
            raise WatersError(message)
        fields["course"] = tuple(_point(p, label, "course") for p in course)
        fields["replaces"] = tuple(replaces)
        if table.get("kind", "river") not in ("river", "lough", "tidal"):
            message = f"waters.toml: {label}: kind must be river, lough or tidal"
            raise WatersError(message)
        fields["kind"] = table.get("kind", "river")
    return Correction(**fields)


def parse_waters(text: str) -> Waters:
    """Parse `waters.toml`; an unknown key, an empty name or a dangling reference is refused, naming the entry."""
    try:
        document = tomllib.loads(text)
    except tomllib.TOMLDecodeError as error:
        message = f"waters.toml: not valid TOML: {error}"
        raise WatersError(message) from error
    _keys(
        document,
        "the file",
        {"settings", "river", "lough", "keep", "reservoir", "correction", "sea"},
    )
    rivers = tuple(_parse_river(t, i) for i, t in enumerate(document.get("river", []), 1))
    loughs = []
    for position, table in enumerate(document.get("lough", []), 1):
        label = _entry("[[lough]]", table, position, "name")
        _keys(
            table,
            label,
            {"name", "source", "mode", "keep_existing", "reason"},
            ("name", "source", "mode"),
        )
        if table["mode"] not in ("added", "redrawn"):
            message = f'waters.toml: {label}: mode must be "added" or "redrawn"'
            raise WatersError(message)
        keep = table.get("keep_existing", False)
        if not isinstance(keep, bool) or (
            keep and (table["mode"] != "redrawn" or not str(table.get("reason", "")).strip())
        ):
            message = f"waters.toml: {label}: keep_existing is true or false, goes with a redrawn lough, and needs a reason"
            raise WatersError(message)
        loughs.append(
            LoughDef(
                _text(table, "name", label),
                _text(table, "source", label),
                table["mode"],
                keep,
                table.get("reason", ""),
            )
        )
    keeps = []
    for position, table in enumerate(document.get("keep", []), 1):
        label = _entry("[[keep]]", table, position, "id")
        _keys(table, label, {"id", "reason", "point"}, ("id", "reason", "point"))
        keeps.append(
            KeepDef(
                _text(table, "id", label),
                _text(table, "reason", label),
                _point(table["point"], label, "point"),
            )
        )
    reservoirs = []
    for position, table in enumerate(document.get("reservoir", []), 1):
        label = _entry("[[reservoir]]", table, position, "name")
        _keys(table, label, {"name", "source", "reason"}, ("name", "source", "reason"))
        reservoirs.append(
            ReservoirDef(
                _text(table, "name", label),
                _text(table, "source", label),
                _text(table, "reason", label),
            )
        )
    corrections = tuple(
        _parse_correction(t, i) for i, t in enumerate(document.get("correction", []), 1)
    )
    seas = tuple(_parse_sea(t, i) for i, t in enumerate(document.get("sea", []), 1))
    waters = Waters(
        _parse_settings(document.get("settings", {})),
        rivers,
        tuple(loughs),
        tuple(keeps),
        tuple(reservoirs),
        corrections,
        seas,
    )
    _check_references(waters)
    return waters


def _check_references(waters: Waters) -> None:
    """Ids are unique, names are not repeated, a survey name belongs to one river and a correction names a river."""
    ids = [r.id for r in waters.rivers]
    for label, values in (
        ("river id", ids),
        ("river name", [r.name.casefold() for r in waters.rivers]),
        ("correction id", [c.id for c in waters.corrections]),
        ("keep id", [k.id for k in waters.keeps]),
        ("sea name", [x.name.casefold() for x in waters.seas]),
    ):
        repeated = sorted(v for v, n in collections.Counter(values).items() if n > 1)
        if repeated:
            message = f"waters.toml: {label} {repeated[0]!r} is repeated"
            raise WatersError(message)
    owners: dict[str, str] = {}
    for river in waters.rivers:
        for source in (*river.epa_names, *river.rwb_codes):
            if owners.setdefault(source, river.id) != river.id:
                message = (
                    f"waters.toml: source {source!r} is in rivers {owners[source]} and {river.id}"
                )
                raise WatersError(message)
    segment_owners: dict[str, str] = {}
    for river in waters.rivers:
        for code in river.segments:
            if segment_owners.setdefault(code, river.id) != river.id:
                message = f"waters.toml: segment {code!r} is in the segments of rivers {segment_owners[code]} and {river.id}"
                raise WatersError(message)
    for correction in waters.corrections:
        if correction.river not in ids:
            message = f"waters.toml: correction {correction.id}: river {correction.river!r} is not in the list"
            raise WatersError(message)


def toml_text(value: str) -> str:
    """A TOML basic string."""
    return json.dumps(value, ensure_ascii=False)
