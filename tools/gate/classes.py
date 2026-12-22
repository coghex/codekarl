"""Role-to-class verification against the shared model-class master."""

from __future__ import annotations

import hashlib
import os
import tomllib
from pathlib import Path

from .records import (
    FAMILIES,
    ClassRow,
    ModelClasses,
    ModelUse,
    OffClass,
    RoleMapping,
    load_model_classes,
)

ROLE_CLASS = {"manager": "A", "worker": "A", "reviewer": "A"}
Pair = tuple[str, str | None]  # a model and the effort it ran at


def master_path() -> Path:
    return Path(os.environ.get("CK_MODEL_CLASSES", Path.home() / ".config/model-classes.toml"))


def master() -> tuple[ModelClasses, str]:
    path = master_path()
    raw = path.read_bytes()
    return load_model_classes(tomllib.loads(raw.decode()), str(path)), hashlib.sha256(
        raw
    ).hexdigest()


def _family_entry(row: ClassRow, family: str) -> object:
    if family == "claude":
        return row.get("claude")
    if family == "codex":
        return row.get("codex")
    if family == "gemini":
        return row.get("gemini")
    return None  # the master names only the three families


def resolve_class(data: ModelClasses, class_name: str, family: str) -> RoleMapping:
    seen = set()
    while True:
        if class_name in seen:
            raise RuntimeError(f"Cyclic class route: {class_name}")
        seen.add(class_name)
        row = data.get("classes", {}).get(class_name)
        if row is None:
            raise RuntimeError(f"Unknown model class {class_name}")
        if "route" in row:
            class_name = row["route"]
            continue
        value = _family_entry(row, family)
        model = value.get("model") if isinstance(value, dict) else None
        effort = value.get("effort") if isinstance(value, dict) else None
        if not isinstance(model, str) or not model or not isinstance(effort, str) or not effort:
            raise RuntimeError(f"Class {class_name} has no {family} model and effort")
        return {"class": class_name, "family": family, "model": model, "effort": effort}


def family_for_model(data: ModelClasses, client: str, model: str) -> str:
    normalized = normalize_model(data, client, model)
    families = set()
    for class_name in data.get("classes", {}):
        for family in FAMILIES:
            try:
                if resolve_class(data, class_name, family)["model"] == normalized:
                    families.add(family)
            except RuntimeError:
                pass
    return next(iter(families)) if len(families) == 1 else "unknown"


def normalize_model(data: ModelClasses, client: str, model: str) -> str:
    aliases = data.get("clients", {}).get(client, {}).get("model_aliases", {})
    return next((key for key, value in aliases.items() if value == model), model)


def _pair_of(data: ModelClasses, client: str, item: ModelUse | None) -> Pair:
    if item is None:  # an unresolved selection has neither field
        return normalize_model(data, client, ""), None
    return normalize_model(data, client, item.get("model", "")), item.get("effort")


def class_for_model(
    data: ModelClasses, family: str, model: str, preferred: str | None = None
) -> str:
    """The configured class (S, A, B, ...) that names `model` for `family`, or `custom`."""
    classes_table = data.get("classes", {})
    if preferred and preferred in classes_table:
        try:
            if resolve_class(data, preferred, family)["model"] == model:
                return preferred
        except RuntimeError:
            pass
    # Prefer direct (non-routed) definitions over alias routes.
    for direct_only in (True, False):
        for class_name, row in classes_table.items():
            if direct_only and "route" in row:
                continue
            try:
                if resolve_class(data, class_name, family)["model"] == model:
                    return class_name
            except RuntimeError:
                pass
    return "custom"


def _expected_pair(data: ModelClasses, nominal_class: str, family: str) -> Pair | None:
    try:
        expected = resolve_class(data, nominal_class, family)
    except RuntimeError:
        return None
    return (expected["model"], expected["effort"])


def verify(
    role: str, client: str, observed: list[ModelUse], *, strict: bool = False
) -> RoleMapping:
    if role not in ROLE_CLASS:
        raise RuntimeError(f"Unknown agent role {role!r}")
    if not observed:
        raise RuntimeError("Agent model history is empty")
    if not strict:
        return readiness(role, client, observed, observed[-1])
    data, master_sha = master()
    pairs = [_pair_of(data, client, item) for item in observed]
    families = {family_for_model(data, client, model) for model, _ in pairs}
    if len(families) != 1 or "unknown" in families:
        family = "multi-family" if len(families) > 1 else "unknown"
        return {"class": ROLE_CLASS[role], "family": family, "families": sorted(families)}
    family = next(iter(families))
    expected = resolve_class(data, ROLE_CLASS[role], family)
    expected_pair = (expected["model"], expected["effort"])
    if set(pairs) != {expected_pair}:
        raise RuntimeError(
            f"Session does not match role {role} Class {ROLE_CLASS[role]} at high effort: "
            f"observed {sorted(set(pairs), key=str)!r}, expected {expected_pair!r}"
        )
    return {**expected, "master_sha256": master_sha, "families": [family]}


def _mixed_readiness(  # noqa: PLR0913  # explicit arguments; a parameter object would obscure the call sites
    nominal_class: str,
    data: ModelClasses,
    master_sha: str,
    client: str,
    counts: dict[Pair, int],
    families: set[str],
    current_pair: Pair,
) -> RoleMapping:
    """Record actual model/class for a mixed or unknown history while keeping its family classification.

    The history classification stays `multi-family` or `unknown`, so authorship still needs
    reviews from two distinct brands and a mixed-history reviewer still cannot review."""
    current_family = family_for_model(data, client, current_pair[0])
    expected_pair = _expected_pair(data, nominal_class, current_family)
    off_class: list[OffClass] = [
        {
            "model": model,
            "effort": effort or "",
            "events": events,
            "family": family_for_model(data, client, model),
        }
        for (model, effort), events in sorted(
            counts.items(), key=lambda i: (i[0][0], i[0][1] or "")
        )
        if expected_pair is None or (model, effort) != expected_pair
    ]
    result: RoleMapping = {
        "class": class_for_model(data, current_family, current_pair[0], preferred=nominal_class),
        "model": current_pair[0],
        "effort": current_pair[1] or "unknown",
        "master_sha256": master_sha,
        "family": "multi-family" if len(families) > 1 else "unknown",
        "families": sorted(families),
        "current_family": current_family,
    }
    if off_class:
        result["off_class"] = off_class
    return result


def readiness(
    role: str,
    client: str,
    observed: list[ModelUse],
    current: ModelUse | None,
    *,
    nominal_class: str | None = None,
) -> RoleMapping:
    """Return the role mapping for a session, recording its actual brand, class, model and effort.

    Gates on brand resolution (rejecting unresolved current model families), never on whether a
    known brand ran Class S, A or B or a particular effort. Pairs outside the nominal class
    are recorded under `off_class` as informational audit metadata. The role supplies the default
    class, while a review can select it from its subject."""
    if role not in ROLE_CLASS:
        raise RuntimeError(f"Unknown agent role {role!r}")
    if not observed:
        raise RuntimeError("Agent model history is empty")
    if current is None:
        raise RuntimeError("Session current model selection is unresolved")
    data, master_sha = master()
    if nominal_class is None:
        nominal_class = ROLE_CLASS[role]
    counts: dict[Pair, int] = {}
    for item in observed:
        pair = _pair_of(data, client, item)
        counts[pair] = counts.get(pair, 0) + 1
    families = {family_for_model(data, client, model) for model, _ in counts}
    current_pair = _pair_of(data, client, current)
    current_family = family_for_model(data, client, current_pair[0])
    if current_family == "unknown":
        raise RuntimeError(f"Session current model family is unresolved for role {role}")
    if len(families) != 1 or "unknown" in families or current_family not in families:
        return _mixed_readiness(
            nominal_class,
            data,
            master_sha,
            client,
            counts,
            families | {current_family},
            current_pair,
        )
    family = next(iter(families))
    expected_pair = _expected_pair(data, nominal_class, family)
    result: RoleMapping = {
        "class": class_for_model(data, family, current_pair[0], preferred=nominal_class),
        "family": family,
        "model": current_pair[0],
        "effort": current_pair[1] or "unknown",
        "master_sha256": master_sha,
        "families": [family],
    }
    off_class: list[OffClass] = [
        {"model": model, "effort": effort or "", "events": events}
        for (model, effort), events in sorted(
            counts.items(), key=lambda i: (i[0][0], i[0][1] or "")
        )
        if expected_pair is None or (model, effort) != expected_pair
    ]
    if off_class:
        result["off_class"] = off_class
    return result
