"""Network build, proposal artifacts, verification checks, and CLI entry point."""

import argparse
import copy
import hashlib
import importlib
import io
import json
import math
import sys
import tomllib
from itertools import pairwise
from pathlib import Path
from typing import Any

from .crossings import _CUT_FORMATS, apply_crossings, uncut_previous
from .geometry import (
    _TWO,
    Cell,
    cell_side_lengths_mm,
    ground_length,
    project_point,
    propose_courses,
    snapshot,
    snapshot_matches,
)
from .graph import dump_roads, import_seed, make_graph, resolve_links, validate_hand_list
from .reports import network_report
from .storage import (
    accept_pending,
    atomic_write,
    check_stored_integers,
    commit_files,
    course_ground_mark,
    input_files,
    json_bytes,
    load_context,
    proposal_seal,
)
from .water_geometry import read_sea_distance, sea_distance_layer
from .water_plan import plan_water, store_water


def approved_seed_points(
    seed: dict[str, Any],
    hand_links: list[dict[str, Any]],
    resolved: list[dict[str, Any]],
    seed_links: dict[str, dict[str, Any]],
) -> dict[str, list[Cell]]:
    """Read immutable waypoint provenance rather than inferring it from the current hand list."""
    stored = seed.get("approved_points")
    hand_ids = {link["id"] for link in hand_links}
    expected = set(seed_links)
    if not isinstance(stored, dict) or set(stored) != expected or not expected <= hand_ids:
        raise ValueError("seed approved_points must name every seed link")
    if [link["id"] for link in hand_links] != [link["id"] for link in resolved]:
        raise ValueError("hand list and resolved links differ in order")
    result = {}
    for name, values in stored.items():
        if (
            not isinstance(values, list)
            or len(values) < _TWO
            or any(
                not isinstance(cell, list)
                or len(cell) != _TWO
                or any(type(v) is not int for v in cell)
                for cell in values
            )
        ):
            raise ValueError(f"seed {name}: approved points must be cell pairs")
        result[name] = [(cell[0], cell[1]) for cell in values]
    return result


def seed_resolution(
    seed: dict[str, Any], resolved: list[dict[str, Any]], points: dict[str, list[Cell]]
) -> list[dict[str, Any]]:
    """Use the approved seed's parent links and joins, even after hand-list edits."""
    joins = seed.get("approved_joins")
    if not isinstance(joins, dict) or set(joins) != set(points):
        raise ValueError("seed approved_joins must name every seed link")
    result = []
    for route in resolved:
        name = route["id"]
        if name not in points:
            continue
        entries = joins[name]
        if not isinstance(entries, list):
            raise ValueError(f"seed {name}: approved joins must be a list")
        join_ends = []
        seen = set()
        for entry in entries:
            if (
                not isinstance(entry, dict)
                or set(entry) != {"end", "parent", "cell"}
                or entry["end"] not in {"from", "to"}
                or entry["end"] in seen
            ):
                raise ValueError(f"seed {name}: invalid approved join")
            cell = entry["cell"]
            if (
                not isinstance(cell, list)
                or len(cell) != _TWO
                or any(type(value) is not int for value in cell)
            ):
                raise ValueError(f"seed {name}: invalid approved join cell")
            seen.add(entry["end"])
            join_ends.append((entry["end"], entry["parent"], (cell[0], cell[1])))
        result.append({"id": name, "points": points[name], "join_ends": join_ends})
    return result


def make_seed_baseline(context: dict[str, Any], seed_document: dict[str, Any]) -> dict[str, Any]:
    """Import the approved seed and record completions and singleton relocations."""
    hand, layers, places, index = (
        context["hand"],
        context["layers"],
        context["places"],
        context["index"],
    )
    raw = {link["id"]: link for link in seed_document["links"]}
    if len(raw) != len(seed_document["links"]):
        raise ValueError("seed contains duplicate link IDs")
    resolved = resolve_links(hand, places, layers["origin"])
    points = approved_seed_points(seed_document, hand["link"], resolved, raw)
    courses = {name: [tuple(cell) for cell in entry["cells"]] for name, entry in raw.items()}
    seed_routes = seed_resolution(seed_document, resolved, points)
    baseline, completions = import_seed(
        seed_routes, courses, layers["land"], approved_points=points
    )
    overrides: dict[str, dict[str, list[int]]] = {}
    hand_by_id = {link["id"]: link for link in hand["link"]}
    for completion in completions:
        name = completion["link"]
        if len(courses[name]) != 1:
            continue
        entry = hand_by_id[name]
        place_from = isinstance(entry["from"], str)
        place = entry["from"] if place_from else entry["to"]
        if (
            not isinstance(place, str)
            or points[name][0 if place_from else -1] != completion["from"]
        ):
            raise ValueError(f"link {name}: singleton relocation has no matching seed place")
        overrides[place] = {"from": list(completion["from"]), "to": list(completion["added"])}
        baseline[name]["original_cell"] = list(completion["from"])
    for entry in baseline.values():
        entry["ground_mark"] = course_ground_mark(entry["course"], layers, index)
    return {"links": baseline, "completions": completions, "place_overrides": overrides}


def apply_place_overrides(
    places: dict[str, Cell], overrides: dict[str, dict[str, list[int]]]
) -> dict[str, Cell]:
    """Apply a seed relocation only while the authored place remains at its original cell."""
    result = dict(places)
    for name, entry in overrides.items():
        if name in result and result[name] == tuple(entry["from"]):
            result[name] = (entry["to"][0], entry["to"][1])
    return result


def plan_network(
    context: dict[str, Any],
    baseline: dict[str, Any],
    previous: dict[str, Any] | None,
    hand_hash: str,
    *,
    recalculate: frozenset[str] = frozenset(),
) -> dict[str, Any]:
    """Plan a whole graph from the baseline without writing any input or output."""
    hand, layers, index = context["hand"], context["layers"], context["index"]
    places = apply_place_overrides(context["places"], baseline.get("place_overrides", {}))
    validate_hand_list(hand, places, layers["land"], layers["origin"])
    resolved = resolve_links(hand, places, layers["origin"])
    marks = {}
    for name, entry in baseline["links"].items():
        try:
            marks[name] = course_ground_mark(
                [tuple(cell) for cell in entry["course"]], layers, index
            )
        except IndexError:
            marks[name] = "outside crop"
    planning = propose_courses(
        resolved,
        baseline["links"],
        layers["land"],
        context["costs"],
        ground_marks=marks,
        recalculate=recalculate,
        route_options=context["options"],
    )
    result: dict[str, Any] = {
        **planning,
        "baseline": json.loads(json_bytes(baseline)),
        "graph": None,
        "report": "",
        "resolved": resolved,
        "initial": previous is None,
    }
    prospective = result["baseline"]["links"]
    for obsolete in set(prospective) - {link["id"] for link in hand["link"]}:
        del prospective[obsolete]
    if not planning["complete"]:
        return result
    resolved_by_id = {link["id"]: link for link in resolved}
    for name, route in resolved_by_id.items():
        if name in prospective and name not in planning["candidates"]:
            prospective[name]["joins"] = [
                {"end": end, "parent": parent, "cell": list(cell)}
                for end, parent, cell in route["join_ends"]
            ]
    for name, course in planning["candidates"].items():
        prospective[name] = {
            "course": course,
            "points": resolved_by_id[name]["points"],
            "joins": [
                {"end": end, "parent": parent, "cell": cell}
                for end, parent, cell in resolved_by_id[name]["join_ends"]
            ],
            "ground_mark": course_ground_mark(course, layers, index),
            "costs": hand["costs"],
            "record": "pending acceptance",
        }
    courses = {
        name: [tuple(cell) for cell in entry["course"]] for name, entry in prospective.items()
    }
    access = {
        entry["place"]: (
            entry["quality"],
            next(
                tuple(landing["cell"])
                for landing in hand.get("landing", [])
                if landing["place"] == entry["place"]
            ),
        )
        for entry in hand.get("access", [])
    }
    completions = []
    for completion in baseline.get("completions", []):
        course = courses.get(completion["link"], [])
        added = tuple(completion["added"])
        completions.append(
            {**completion, "superseded": not course or added not in (course[0], course[-1])}
        )
    completion_by_link = {item["link"]: item for item in completions}
    links = []
    for link in hand["link"]:
        metadata = {**prospective[link["id"]], "starting_state": [link["category"], link["level"]]}
        if link["id"] in completion_by_link:
            metadata["seed_completion"] = completion_by_link[link["id"]]
        links.append(
            {
                **link,
                "record": json.dumps(
                    metadata, sort_keys=True, separators=(",", ":"), ensure_ascii=False
                ),
            }
        )
    baseline_hash = hashlib.sha256(json_bytes(result["baseline"])).hexdigest()
    graph = make_graph(
        places,
        access,
        links,
        courses,
        hand.get("road", []),
        layers["origin"],
        hand_hash,
        baseline_hash,
        previous=uncut_previous(previous)
        if previous and previous.get("format") in _CUT_FORMATS
        else previous,
    )
    course_graph = copy.deepcopy(graph)
    crossing_hits = apply_crossings(
        graph,
        index,
        hand.get("crossing", []),
        layers["origin"],
        {river["river"] for river in context["rivers"]},
        previous=previous,
    )
    result["graph"] = graph
    water = plan_water(graph, context, crossing_hits, previous)
    store_water(graph, water, context, context["hashes"])
    graph["cell_side_mm"] = cell_side_lengths_mm(layers["origin"][1], len(layers["land"]))
    result["layer"] = water["layer"]
    result["report"] = network_report(
        graph,
        hand["link"],
        completions,
        index,
        layers["origin"],
        proposed=bool(planning["candidates"]) or previous is None,
        course_graph=course_graph,
        crossing_entries=hand.get("crossing", []),
        crossing_hits=crossing_hits,
        water=water,
    )
    return result


def furthest_from_course(new: list[Cell], old: list[Cell]) -> tuple[float, tuple[float, float]]:
    """Estimate maximum separation by sampling the new line at most 0.1 cell apart."""
    if not new or not old:
        raise ValueError("courses must be nonempty")

    def distance(point: tuple[float, float], a: Cell, b: Cell) -> float:
        dx, dy = b[0] - a[0], b[1] - a[1]
        denom = dx * dx + dy * dy
        t = (
            min(1.0, max(0.0, ((point[0] - a[0]) * dx + (point[1] - a[1]) * dy) / denom))
            if denom
            else 0.0
        )
        return math.hypot(point[0] - a[0] - t * dx, point[1] - a[1] - t * dy)

    old_segments = list(pairwise(old)) or [(old[0], old[0])]
    points: list[tuple[float, float]] = [(float(new[0][0]), float(new[0][1]))]
    for a, b in pairwise(new):
        steps = max(1, math.ceil(math.dist(a, b) * 10))
        points.extend(
            (a[0] + (b[0] - a[0]) * i / steps, a[1] + (b[1] - a[1]) * i / steps)
            for i in range(1, steps + 1)
        )
    return max((min(distance(point, a, b) for a, b in old_segments), point) for point in points)


def completion_artifacts(
    image: Any,  # noqa: ANN401  # Pillow is loaded only for rendering.
    drawing: Any,  # noqa: ANN401  # Pillow is loaded only for rendering.
    hand: dict[str, Any],
    baseline: dict[str, Any],
    tag: str,
) -> tuple[dict[str, bytes], list[str]]:
    """Render each completed seed step with its parent and a readable caption."""
    output_images: dict[str, bytes] = {}
    entries = {item["id"]: item for item in hand["link"]}
    records: list[str] = []
    for number, completion in enumerate(baseline.get("completions", []), 1):
        name = completion["link"]
        if name not in entries or name not in baseline["links"]:
            continue
        old_joins = baseline["links"][name].get("joins", [])
        if not old_joins or old_joins[0]["parent"] not in baseline["links"]:
            continue
        parent = old_joins[0]["parent"]
        parent_line = [tuple(cell) for cell in baseline["links"][parent]["course"]]
        child_line = [tuple(cell) for cell in baseline["links"][name]["course"]]
        original, added = tuple(completion["from"]), tuple(completion["added"])
        view = image.copy()
        pen = drawing.Draw(view)
        if len(parent_line) > 1:
            pen.line(parent_line, fill=(255, 255, 255), width=2)
        if len(child_line) > 1:
            pen.line(child_line, fill=(255, 205, 0), width=2)
        pen.line((original, added), fill=(255, 45, 58), width=2)
        x, y = added
        left, top = max(0, x - 18), max(0, y - 18)
        right, bottom = min(view.width, x + 19), min(view.height, y + 19)
        view = view.crop((left, top, right, bottom)).resize(
            ((right - left) * 12, (bottom - top) * 12)
        )
        pen = drawing.Draw(view)
        pen.rectangle((0, 0, view.width, 35), fill=(0, 0, 0))
        pen.text((5, 3), name + " → " + parent, fill=(255, 255, 255))
        pen.text((5, 18), f"{original} → {added}; red = added step", fill=(255, 255, 255))
        stream = io.BytesIO()
        view.save(stream, format="PNG")
        filename = f"network-pictures/{tag}/completion-{number:03}.png"
        output_images[filename] = stream.getvalue()
        records.append(f"- [{name}]({filename}): {original} → {added} on {parent}")
    return output_images, records


def proposal_artifacts(  # noqa: PLR0915, PLR0912  # Rendering gathers all candidate and blocked evidence.
    context: dict[str, Any], baseline: dict[str, Any], plan: dict[str, Any], tag: str
) -> tuple[dict[str, bytes], str]:
    """Render the proposed and blocked lines and their append-only change entry."""
    image_module = importlib.import_module("PIL.Image")
    drawing = importlib.import_module("PIL.ImageDraw")
    with image_module.open(context["map_dir"] / "terrain.png") as source:
        image = source.convert("RGB")
    draw = drawing.Draw(image)
    origin = context["layers"]["origin"]
    for river in context["rivers"]:
        points = [project_point(lat, lon, origin) for lat, lon in river["points"]]
        if len(points) > 1:
            draw.line(
                [(x / 1_000_000, y / 1_000_000) for x, y in points], fill=(29, 164, 236), width=1
            )
    before = {
        name: [tuple(cell) for cell in entry["course"]] for name, entry in baseline["links"].items()
    }
    after = dict(before)
    after.update(plan["candidates"])
    artifacts: dict[str, bytes] = {}
    log = [
        f"\n## Proposal {tag}",
        "",
        "Yellow: approved; red: candidate; blue: river; magenta: completion.",
    ]
    whole = image.copy()
    canvas = drawing.Draw(whole)
    for name, course in after.items():
        if name not in plan["blocked"] and len(course) > 1:
            canvas.line(course, fill=(245, 230, 180), width=1)
    for completion in baseline.get("completions", []):
        x, y = completion["added"]
        canvas.ellipse((x - 1, y - 1, x + 1, y + 1), fill=(255, 90, 255))
    for number, name in enumerate(sorted(plan["candidates"]), 1):
        old = before.get(name, [])
        new = plan["candidates"][name]
        crop = image.copy()
        for target in (canvas, drawing.Draw(crop)):
            if len(old) > 1:
                target.line(old, fill=(255, 205, 0), width=2)
            if len(new) > 1:
                target.line(new, fill=(255, 45, 58), width=2)
        cells = old + new
        left, top = max(0, min(x for x, _ in cells) - 25), max(0, min(y for _, y in cells) - 25)
        right, bottom = (
            min(crop.width, max(x for x, _ in cells) + 26),
            min(crop.height, max(y for _, y in cells) + 26),
        )
        crop = crop.crop((left, top, right, bottom))
        scale = min(5, max(1, 1200 // max(crop.size)))
        crop = crop.resize((crop.width * scale, crop.height * scale))
        output = io.BytesIO()
        crop.save(output, format="PNG")
        filename = f"network-pictures/{tag}/route-{number:03}.png"
        artifacts[filename] = output.getvalue()
        if old:
            furthest, location = furthest_from_course(new, old)
            delta = f"{ground_length(old, origin) / 1000:.3f} → {ground_length(new, origin) / 1000:.3f} km; furthest approximately {location}, {furthest:.2f} cells (sampled at most 0.1 cell apart)"
        else:
            delta = f"new course, {ground_length(new, origin) / 1000:.3f} km"
        why = "; ".join(plan["reasons"].get(name, []))
        log.append(f"- [{name}]({filename}): {why}; {delta}")
        old_joins = [
            {**join, "cell": list(join["cell"])}
            for join in baseline["links"].get(name, {}).get("joins", [])
        ]
        route = next(item for item in plan.get("resolved", []) if item["id"] == name)
        new_joins = [
            {"end": end, "parent": parent, "cell": list(cell)}
            for end, parent, cell in route["join_ends"]
        ]
        if old_joins != new_joins:
            log.append(f"  - Joins: {old_joins} → {new_joins}")
    resolved_by_id = {entry["id"]: entry for entry in plan.get("resolved", [])}
    for name, reason in sorted(plan["blocked"].items()):
        old = before.get(name, [])
        if old and not reason.startswith("waiting for") and len(old) > 1:
            canvas.line(old, fill=(255, 90, 255), width=2)
        for x, y in (resolved_by_id[name]["points"][0], resolved_by_id[name]["points"][-1]):
            canvas.ellipse((x - 2, y - 2, x + 2, y + 2), fill=(255, 90, 255))
        log.append(f"- Blocked {name}: {reason}")
    if plan.get("initial"):
        completion_images, completion_records = completion_artifacts(
            image, drawing, context["hand"], baseline, tag
        )
        artifacts.update(completion_images)
        if completion_records:
            log.extend(("", "### Seed completion pictures", *completion_records))
    output = io.BytesIO()
    whole.save(output, format="PNG")
    whole_name = f"network-pictures/{tag}/whole.png"
    artifacts[whole_name] = output.getvalue()
    log.append(f"- [Whole proposal]({whole_name})")
    if plan["complete"]:
        log.extend(("", plan["report"]))
    return artifacts, "\n".join(log) + "\n"


def build_network(  # noqa: PLR0912, PLR0915  # The command stages a proposal before touching persistent state.
    map_dir: Path,
    scenario: Path,
    *,
    importing: bool = False,
    recalculate: frozenset[str] = frozenset(),
) -> dict[str, Any]:
    """Stage a complete or blocked proposal, or refresh an unchanged stored network."""
    files = input_files(map_dir, scenario, include_seed=importing)
    captured = snapshot(files)
    initial_snapshot = dict(captured)
    if importing:
        if files["baseline"].exists() or files["stored"].exists():
            raise ValueError("import requires no baseline or stored network")
    elif not files["baseline"].exists():
        raise ValueError("no baseline; import first")
    context = load_context(map_dir, scenario)
    context["map_dir"] = map_dir
    if importing:
        baseline = make_seed_baseline(context, json.loads(files["seed"].read_bytes()))
    else:
        baseline = json.loads(files["baseline"].read_bytes())
    previous = (
        tomllib.loads(files["stored"].read_text(encoding="utf-8"))
        if files["stored"].exists()
        else None
    )
    if previous is not None:
        check_stored_integers(previous)
    ids = {link["id"] for link in context["hand"]["link"]}
    if recalculate - ids:
        raise ValueError(f"unknown recalculate link {sorted(recalculate - ids)[0]}")
    hand_hash = captured["hand"]
    if hand_hash is None:
        raise ValueError("hand list is missing")
    plan = plan_network(context, baseline, previous, hand_hash, recalculate=recalculate)
    layer = plan.pop("layer", None)
    pending = scenario / "courses-pending.json"
    report = scenario / "network-report.md"
    log = scenario / "network-changes.md"
    if not snapshot_matches(files, captured):
        raise ValueError("inputs changed during build; retry")
    needs_proposal = previous is None or bool(plan["candidates"]) or bool(plan["blocked"])
    if not needs_proposal:
        baseline_changed = plan["baseline"] != json.loads(json_bytes(baseline))
        if baseline_changed:
            replacement_baseline = json_bytes(plan["baseline"])
            plan["graph"]["baseline_sha256"] = hashlib.sha256(replacement_baseline).hexdigest()
        else:
            replacement_baseline = None
            plan["graph"]["baseline_sha256"] = captured["baseline"]
        road_bytes = dump_roads(plan["graph"]).encode("utf-8")
        outputs: dict[Path, bytes | None] = {
            files["stored"]: road_bytes,
            report: plan["report"].encode("utf-8"),
            pending: None,
        }
        if layer is not None:
            outputs[files["sea_distance"]] = layer
        if replacement_baseline is not None:
            outputs[files["baseline"]] = replacement_baseline
        commit_files(outputs)
        return plan
    baseline_bytes = json_bytes(baseline)
    if importing:
        captured["baseline"] = hashlib.sha256(baseline_bytes).hexdigest()
    plan["inputs"] = captured
    plan["include_seed"] = importing
    artifacts, entry = proposal_artifacts(context, baseline, plan, "staging")
    evidence = {name: hashlib.sha256(data).hexdigest() for name, data in artifacts.items()}
    tag = hashlib.sha256(
        json_bytes({"inputs": captured, "entry": entry, "pictures": evidence})
    ).hexdigest()[:16]
    artifacts = {
        name.replace("network-pictures/staging/", f"network-pictures/{tag}/"): data
        for name, data in artifacts.items()
    }
    entry = entry.replace("network-pictures/staging/", f"network-pictures/{tag}/").replace(
        "## Proposal staging", f"## Proposal {tag}"
    )
    plan["pictures"] = {name: hashlib.sha256(data).hexdigest() for name, data in artifacts.items()}
    plan["seal"] = proposal_seal(plan)
    entry += f"\nProposal seal: {plan['seal']}\n"
    log_bytes = (
        log.read_bytes() if log.exists() else b"# Travel network changes\n"
    ) + entry.encode("utf-8")
    pending_bytes = json_bytes(plan)
    if not snapshot_matches(files, initial_snapshot):
        raise ValueError("inputs changed while rendering; retry")
    if pending.exists() and pending.read_bytes() == pending_bytes:
        if not log.exists() or f"Proposal seal: {plan['seal']}" not in log.read_text():
            raise ValueError("pending proposal has no matching log entry")
        for name, data in artifacts.items():
            if not (scenario / name).is_file() or (scenario / name).read_bytes() != data:
                raise ValueError(f"proposal picture changed: {name}")
        return plan
    if importing:
        atomic_write(files["baseline"], baseline_bytes)
    for name, data in artifacts.items():
        atomic_write(scenario / name, data)
    atomic_write(pending, pending_bytes)
    atomic_write(log, log_bytes)
    return plan


def verify_stored_courses(graph: dict[str, Any], baseline: dict[str, Any]) -> None:
    """Independently compare each stored link walk with its baseline course."""
    stretches = {item["id"]: item for item in graph.get("stretch", [])}
    nodes = {item["id"]: item for item in graph.get("node", [])}
    for link in graph.get("link", []):
        name = link["id"]
        if name not in baseline["links"]:
            raise ValueError(f"stored network link {name}: no baseline")
        cells: list[list[int]] = []
        try:
            for sid, direction in link["stretches"]:
                stretch = stretches[sid]
                if stretch["tidal"] or direction not in {"forward", "backward"}:
                    raise ValueError(
                        f"stored network link {name}: invalid stretch direction or tidal stretch"
                    )
                part = stretch["cells"] if direction == "forward" else stretch["cells"][::-1]
                if cells and cells[-1] != part[0]:
                    raise ValueError(f"stored network link {name}: disconnected stretches")
                cells.extend(part[1:] if cells else part)
            if not cells:
                cells = [nodes[link["from_node"]]["cell"]]
        except (KeyError, IndexError) as error:
            raise ValueError(f"stored network link {name}: missing node or stretch") from error
        if cells != baseline["links"][name]["course"]:
            raise ValueError(f"stored network link {name}: course differs from baseline")


_GRAPH_TABLES = (
    "node",
    "stretch",
    "link",
    "join",
    "road",
    "access",
    "water_class",
    "river_break",
    "mark",
    "joint",
    "reach",
    "water_join",
    "landing",
    "strait",
)

_IDENTITY = {
    "join": ("link", "end"),
    "access": ("place",),
    "river_break": ("name",),
    "mark": ("place",),
    "water_class": ("id",),
    "water_join": ("reach", "to_reach", "cell"),
    "strait": ("from", "to"),
}


def _part_order(part: Any) -> tuple[Any, ...]:  # noqa: ANN401  # A stored identity part may be of any JSON type.
    """A total order over the kinds of value a stored identity part can hold, so a malformed one still sorts."""
    if part is None:
        return (0, 0, "")
    if isinstance(part, bool):
        return (1, int(part), "")
    if isinstance(part, int | float):
        return (2, part, "")
    if isinstance(part, str):
        return (3, 0, part)
    if isinstance(part, tuple):
        return (4, 0, tuple(_part_order(item) for item in part))
    return (5, 0, repr(part))


def _identity_order(key: tuple[Any, ...]) -> tuple[Any, ...]:
    """A stable order for identities: an absent part sorts first, and a part of the wrong type sorts after the right ones."""
    return tuple(_part_order(part) for part in key)


def graph_difference(expected: dict[str, Any], actual: dict[str, Any]) -> str:
    """Name the first changed table entry or top-level field."""
    for table in _GRAPH_TABLES:
        fields = _IDENTITY.get(table, ("id",))

        def identity(
            item: dict[str, Any], field_names: tuple[str, ...] = fields
        ) -> tuple[Any, ...]:
            return tuple(
                tuple(item[key]) if isinstance(item.get(key), list) else item.get(key)
                for key in field_names
            )

        try:
            left = {identity(item): item for item in expected.get(table, [])}
            right = {identity(item): item for item in actual.get(table, [])}
        except (KeyError, TypeError) as error:
            return f"stored network {table}: malformed entry ({error})"
        if len(right) != len(actual.get(table, [])):
            return f"stored network {table}: repeated identity"
        for key in sorted(set(left) | set(right), key=_identity_order):
            if json_bytes(left.get(key)) != json_bytes(right.get(key)):
                return f"stored network {table} {'/'.join(map(str, key))} differs"
    for field in sorted(set(expected) | set(actual)):
        if field not in _GRAPH_TABLES and json_bytes(expected.get(field)) != json_bytes(
            actual.get(field)
        ):
            return f"stored network {field} differs"
    return "stored network serialization differs"


def check_layer(
    files: dict[str, Path], context: dict[str, Any], expected: bytes, stored: dict[str, Any]
) -> None:
    """Refuse a sea distance layer that is missing, stale, malformed or changed in any value."""
    path = files["sea_distance"]
    if not path.exists():
        raise ValueError(f"sea distance layer {path.name} is missing")
    actual = path.read_bytes()
    layers = context["layers"]
    height, width = len(layers["kind"]), len(layers["kind"][0])
    values = read_sea_distance(actual, width, height)
    wanted = sea_distance_layer(layers["kind"], layers["origin"])
    for y, (left, right) in enumerate(zip(values, wanted, strict=True)):
        for x, (a, b) in enumerate(zip(left, right, strict=True)):
            if a != b:
                raise ValueError(f"sea distance layer cell ({x}, {y}) is {a}, not {b}")
    for field, name, digest in (
        ("terrain_sha256", "terrain.png", context["hashes"]["terrain"]),
        ("rivers_sha256", "rivers.toml", context["hashes"]["rivers"]),
        ("sea_distance_sha256", path.name, hashlib.sha256(actual).hexdigest()),
    ):
        if stored.get(field) != digest:
            raise ValueError(f"stored network {field} is not the sha256 of {name}")
    if actual != expected:
        raise ValueError("sea distance layer differs from the one built from the terrain")


def check_network(map_dir: Path, scenario: Path) -> None:
    """Recompute the stored graph and refuse any pending, changed or corrupted state."""
    pending = scenario / "courses-pending.json"
    if pending.exists():
        raise ValueError("a proposal is pending or blocked")
    files = input_files(map_dir, scenario)
    if not files["baseline"].exists() or not files["stored"].exists():
        raise ValueError("baseline or stored network is missing")
    captured = snapshot(files)
    context = load_context(map_dir, scenario)
    baseline = json.loads(files["baseline"].read_bytes())
    previous = tomllib.loads(files["stored"].read_text(encoding="utf-8"))
    check_stored_integers(previous)
    verify_stored_courses(previous, baseline)
    hand_hash = captured["hand"]
    if hand_hash is None:
        raise ValueError("hand list is missing")
    plan = plan_network(context, baseline, previous, hand_hash)
    check_layer(files, context, plan.pop("layer"), previous)
    if plan["baseline"] != baseline:
        raise ValueError("baseline contains obsolete entries")
    if plan["candidates"] or plan["blocked"]:
        raise ValueError(
            f"links need a course: {sorted(set(plan['candidates']) | set(plan['blocked']))}"
        )
    plan["graph"]["baseline_sha256"] = captured["baseline"]
    if dump_roads(plan["graph"]).encode("utf-8") != files["stored"].read_bytes():
        raise ValueError(graph_difference(plan["graph"], previous))
    if not snapshot_matches(files, captured):
        raise ValueError("inputs changed during check")


def main(argv: list[str] | None = None) -> int:  # noqa: PLR0912, PLR0915  # The CLI routes the four state operations and report.
    """Run import, build, accept or check for a scenario."""
    parser = argparse.ArgumentParser(description="Travel network geometry and build tooling.")
    parser.add_argument("--map-dir", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument(
        "--scenario",
        type=Path,
        default=Path(__file__).resolve().parents[4] / "assets/scenarios/ireland-768",
    )
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("import")
    build_parser = commands.add_parser("build")
    build_parser.add_argument("--recalculate", action="append", nargs="?", const="*")
    build_parser.add_argument("--all", action="store_true")
    accept_parser = commands.add_parser("accept")
    accept_parser.add_argument("--record", required=True)
    commands.add_parser("check")
    commands.add_parser("report")
    args = parser.parse_args(argv)
    try:
        if args.command == "accept":
            pending = args.scenario / "courses-pending.json"
            if not pending.exists():
                raise ValueError("no proposal")
            document = json.loads(pending.read_bytes())
            files = input_files(
                args.map_dir, args.scenario, include_seed=document.get("include_seed", False)
            )
            accept_pending(
                pending,
                files,
                args.scenario / "network-report.md",
                args.scenario / "network-changes.md",
                args.record,
            )
            print("accepted proposal")
        elif args.command == "check":
            check_network(args.map_dir, args.scenario)
            print("network check passed")
        elif args.command == "report":
            report = args.scenario / "network-report.md"
            if not (args.scenario / "roads.toml").exists() or not report.exists():
                raise ValueError("no stored network report")
            print(report.read_text(encoding="utf-8"), end="")
        else:
            recalculate: frozenset[str] = frozenset()
            if args.command == "build":
                requested = args.recalculate or []
                if args.all:
                    if "*" not in requested:
                        raise ValueError("--all requires --recalculate")
                    document = tomllib.loads(
                        (args.scenario / "network.toml").read_text(encoding="utf-8")
                    )
                    recalculate = frozenset(link["id"] for link in document["link"])
                elif "*" in requested:
                    raise ValueError("--recalculate needs a link ID or --all")
                else:
                    recalculate = frozenset(requested)
            plan = build_network(
                args.map_dir,
                args.scenario,
                importing=args.command == "import",
                recalculate=recalculate,
            )
            names = sorted(set(plan["candidates"]) | set(plan["blocked"]))
            if names or not (args.scenario / "roads.toml").exists():
                print(
                    f"proposal {'complete' if plan['complete'] else 'blocked'}: {', '.join(names) or 'initial network'}",
                    file=sys.stderr,
                )
                return 1
            print("network is up to date")
    except (ValueError, OSError, KeyError, tomllib.TOMLDecodeError) as error:
        print(f"network: {error}", file=sys.stderr)
        return 1
    return 0
