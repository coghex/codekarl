"""Shared check-catalog helpers, cargo target parsers and guard scanner for catalog tests."""

import json
import posixpath
import re
import subprocess
import sys
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path, PurePosixPath

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import check

REPO = Path(__file__).resolve().parents[1]

# A unit of the full run: (package, kind, target, feature variant, case set).
Unit = tuple[str, str, str, str, str]

# The two custom runners that take an explicit case set, and the sets each declares.
SPLIT_RUNNERS = {
    ("ck-gpu-metal", "presenter"): (
        "gpu",
        "window-core",
        "window-scene",
        "window-compat",
        "window-instanced",
    ),
    ("codekarl", "cli_spec"): ("plain", "gpu"),
}

ALL_FEATURES, DEFAULT_FEATURES = "all-features", "default"
# CK-130: the scale acceptance builds as its recipe fixes it, release with `--features metal`; it is not one of the full run's
# variants, so its units are compared with the full run's by target.
RELEASE_METAL = "release-metal"
SCALE_TARGETS = {("ck-render-2d", "test", "scale"), ("codekarl", "test", "scale_lua")}
# CK-162: the same on Vulkan: release with `--features vulkan` (optional group `vulkan.scale`), never `--all-features`.
RELEASE_VULKAN = "release-vulkan"
VULKAN_SCALE_TARGETS = {
    ("ck-render-2d", "test", "vulkan_scale"),
    ("codekarl", "test", "vulkan_scale_lua"),
}


def workspace_targets() -> dict[str, list[tuple[str, str, bool]]]:
    """Every package of the workspace and its test targets: (kind, name, has doctests)."""
    result = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1", "--locked"],
        cwd=REPO,
        check=True,
        capture_output=True,
        text=True,
    )
    targets: dict[str, list[tuple[str, str, bool]]] = {}
    for package in json.loads(result.stdout)["packages"]:
        found = targets.setdefault(package["name"], [])
        for target in package["targets"]:
            kind = target["kind"][0]
            if target["test"] and kind in ("lib", "bin", "test"):
                found.append((kind, target["name"], bool(target.get("doctest"))))
    return targets


def full_units(targets: dict[str, list[tuple[str, str, bool]]]) -> set[Unit]:
    """The units of today's full run: `cargo test --workspace --all-features`, and `codekarl` again
    without its features (CK-44). A split runner's units are its case sets (all-features only)."""
    units: set[Unit] = set()
    for package, found in targets.items():
        for kind, name, doctests in found:
            sets = SPLIT_RUNNERS.get((package, name), ("*",))
            for case in sets:
                units.add((package, kind, name, ALL_FEATURES, case))
            if kind == "lib" and doctests:
                units.add((package, "doc", name, ALL_FEATURES, "*"))
            if package == "codekarl" and kind == "test" and name == "cli_spec":
                units.add((package, kind, name, DEFAULT_FEATURES, "*"))
    units.remove(("codekarl", "lib", "codekarl", ALL_FEATURES, "*"))
    units |= {("codekarl", "lib", "codekarl", ALL_FEATURES, case) for case in ("short", "long")}
    units |= {
        ("codekarl", "selected", name, DEFAULT_FEATURES, "filter")
        for name in check.APP_DEFAULT_TESTS
    }
    return units


def parse_cargo_test(
    command: Sequence[str], targets: dict[str, list[tuple[str, str, bool]]]
) -> tuple[list[str], list[tuple[str, str]], str, str | None, tuple[str, ...]]:
    """A `cargo test` command's packages, targets, variant, case set and exact name filters.

    Anything it does not understand is an error, so a new kind of selection cannot slip past the ownership proof.
    """
    assert list(command[:2]) == ["cargo", "test"], command
    words = list(command[2:])
    after: list[str] = []
    if "--" in words:
        split = words.index("--")
        words, after = words[:split], words[split + 1 :]
    packages: list[str] = []
    explicit: list[tuple[str, str]] = []
    variant = DEFAULT_FEATURES
    position = 0
    while position < len(words):
        word = words[position]
        position += 1
        if word == "-p":
            packages.append(words[position])
            position += 1
        elif word == "--workspace":
            packages = list(targets)
        elif word == "--all-features":
            variant = ALL_FEATURES
        elif word in ("--bin", "--test"):
            explicit.append((word[2:], words[position]))
            position += 1
        elif word in ("--lib", "--doc"):
            explicit.append((word[2:], ""))
        elif word == "--features":  # CK-130, CK-162: only the scale recipe builds, in release
            assert words[position] in ("metal", "vulkan") and "--release" in words, command
            variant = RELEASE_METAL if words[position] == "metal" else RELEASE_VULKAN
            position += 1
        elif word not in ("--locked", "--release"):  # CK-130: the scale acceptance runs in release
            raise AssertionError(f"unrecognised cargo test argument {word!r} in {command}")
    chosen_set: str | None = None
    name_filters: tuple[str, ...] = ()
    assert after != ["--ignored"] or (
        packages == ["codekarl"] and explicit == [("test", "travel_scale")]
    ), command
    if after and after != ["--ignored"]:
        if after[0] == "--set":
            chosen_set = after[1]
            assert after == ["--set", chosen_set], after
        else:
            assert all(after), after
            assert packages == ["codekarl"] and explicit == [("test", "windowed")], command
            assert variant == ALL_FEATURES and chosen_set is None, command
            name_filters = tuple(after)
    return packages, explicit, variant, chosen_set, name_filters


def units_of(command: Sequence[str], targets: dict[str, list[tuple[str, str, bool]]]) -> set[Unit]:
    """The test units one `cargo test` command runs."""
    packages, explicit, variant, chosen_set, name_filters = parse_cargo_test(command, targets)
    units: set[Unit] = set()
    if name_filters:
        assert name_filters == (
            "a_places_click_opens_the_list_a_wheel_scrolls_it_and_a_row_click_opens_the_place_window",
            "a_fixture_scenario_time_bar_changes_speed_pause_and_captures_a_gap_drag",
        ), name_filters
        assert ("test", "windowed", False) in targets["codekarl"], targets["codekarl"]
        return {
            ("codekarl", "test", "windowed", variant, f"filter:{name}") for name in name_filters
        }
    for package in packages:
        for kind, name, doctests in targets[package]:
            selected = (
                not explicit
                or (kind, name) in explicit
                or (kind == "lib" and ("lib", "") in explicit)
            )
            if selected:
                units |= expand(package, kind, name, variant, chosen_set)
            if kind == "lib" and doctests and (not explicit or ("doc", "") in explicit):
                units.add((package, "doc", name, variant, "*"))
    return units


def expand(package: str, kind: str, name: str, variant: str, chosen: str | None) -> set[Unit]:
    """The units of one target: a split runner under all features runs the sets it is asked for (all of
    them without `--set`); every other target is one unit, and takes no `--set`."""
    sets = SPLIT_RUNNERS.get((package, name))
    if sets and variant == ALL_FEATURES:
        assert chosen is None or chosen in sets, (package, name, chosen)
        return {(package, kind, name, variant, case) for case in ((chosen,) if chosen else sets)}
    assert chosen is None, f"{package} {name} takes no case set"
    return {(package, kind, name, variant, "*")}


def unit_need(unit: Unit) -> str:
    """What one unit needs, from this oracle and not from any group's label: the Cocoa backend's tests
    and the presenter's windowed set and the application's real-window test open windows; the rest of the
    Metal crate and the application's GPU case need the GPU (or its toolchain) but no window."""
    package, _, name, variant, case = unit
    # CK-130: the scale acceptance's two harnesses open a 1920 x 1080 window (optional group `metal.scale`).
    windowed = {
        ("ck-window-glfw", "window_glfw"),
        ("ck-render-2d", "metal_window"),
        ("ck-render-2d", "scale"),
        (
            "ck-render-2d",
            "vulkan_scale",
        ),  # CK-162: the same recipe on a real GLFW window (optional group `vulkan.scale`)
        ("ck-render-2d", "vulkan_window"),  # CK-159: the resource path on a real GLFW window
        # CK-210: scene groups read back off screen. They open no window and need the GPU; they run in the window groups of their
        # crate (`render2d.metal-window` and `render2d.vulkan-window`), whose class is the stricter one.
        ("ck-render-2d", "metal_group_readback"),
        ("ck-render-2d", "vulkan_group_readback"),
    }
    if package == "ck-window-cocoa" or (package, name) in windowed:
        return "window"
    if package == "ck-gpu-vulkan":
        return "window" if name == "window" else "gpu"
    if package == "ck-gpu-metal":
        return "window" if (name == "presenter" and case != "gpu") else "gpu"
    if package == "codekarl" and variant in (ALL_FEATURES, RELEASE_METAL, RELEASE_VULKAN):
        if name in ("windowed", "vulkan_app", "scale_lua", "vulkan_scale_lua"):
            return "window"
        if name == "cli_spec" and case == "gpu":
            return "gpu"
    return "plain"


def need_of(unit: Unit) -> str:
    """`unit_need`, except that a hook-isolation target (CK-84), which only reads source files, is plain in the
    Metal and Vulkan crates alike."""
    return "plain" if unit[2] == "hook_isolation" else unit_need(unit)


def presenter_modules() -> set[str]:
    """Follow the presenter's external `#[path]` modules, including nested scene modules."""
    root = REPO / "crates/gpu-metal/tests/presenter.rs"
    pending = [root]
    found: set[str] = set()
    path_pattern = re.compile(r'#\s*\[\s*path\s*=\s*"([^"]+)"\s*\]')
    while pending:
        source = pending.pop()
        relative = source.relative_to(REPO).as_posix()
        if relative in found:
            continue
        found.add(relative)
        for target in path_pattern.findall(source.read_text()):
            pending.append((source.parent / target).resolve())
    return found


def presenter_case_names(source: str) -> list[str]:
    """Names from the presenter's typed test-case arrays, without scanning unrelated strings."""
    declaration = re.compile(
        r"pub\(crate\)\s+const\s+\w+\s*:\s*\[\s*\(&str,\s*fn\(\)\);\s*\d+\s*\]\s*=\s*\["
    )
    names: list[str] = []
    for match in declaration.finditer(source):
        start = match.end()
        depth = 1
        end = start
        while end < len(source) and depth:
            if source[end] == "[":
                depth += 1
            elif source[end] == "]":
                depth -= 1
            end += 1
        if depth:
            continue
        names.extend(re.findall(r'\(\s*"([^"]+)"\s*,', source[start : end - 1]))
    return names


def group_units(step: check.Step, targets: dict[str, list[tuple[str, str, bool]]]) -> set[Unit]:
    """Every test unit the group's commands run."""
    # The named ignored case is outside the normal lib-test unit and is asserted separately below.
    if step.name == "methods.year":
        return set()
    units: set[Unit] = set()
    for command in step.commands() if step.action is None else []:
        if command[:2] != ["cargo", "test"] or "--no-run" in command:
            continue
        if step.name == "rust.app" and command[-3:] == ["--", "--skip", "app_long_"]:
            selected = units_of(command[:-3], targets)
            selected.remove(("codekarl", "lib", "codekarl", ALL_FEATURES, "*"))
            units |= selected | {("codekarl", "lib", "codekarl", ALL_FEATURES, "short")}
        elif step.name == "app.long":
            assert command[-2:] == ["--", "app_long_"]
            units.add(("codekarl", "lib", "codekarl", ALL_FEATURES, "long"))
        elif step.name == "rust.app-default" and "--lib" in command:
            assert tuple(command[command.index("--") + 1 :]) == check.APP_DEFAULT_TESTS
            units |= {
                ("codekarl", "selected", name, DEFAULT_FEATURES, "filter")
                for name in check.APP_DEFAULT_TESTS
            }
        else:
            units |= units_of(command, targets)
    return units


TARGETS = workspace_targets()


def section(text: str, marker: str) -> str:
    """The text from `marker` to the end of its statement (the next line ending in `;`)."""
    start = text.index(marker)
    return text[start : text.index(";\n", start) + 1] if ";\n" in text[start:] else text[start:]


def fixture_catalog() -> list[check.Step]:
    def step(
        name: str, category: str, paths: tuple[str, ...] = (), needs: str = "plain"
    ) -> check.Step:
        return check.Step(
            name,
            check.FAST,
            list,
            description=f"{name}.",
            category=category,
            paths=paths,
            needs=needs,
        )

    return [
        step("lint", "floor"),
        step("core", "affected", ("core/", "Cargo.toml")),
        step("native", "affected", ("native/", "core/native.rs"), "window"),
        step("slow", "optional", ("slow/",)),
        step("last", "floor"),
    ]


@dataclass(frozen=True)
class Guard:
    """A test or build step that reads files outside the paths of the group that runs it (CK-84).

    `group` is the group the catalog must select when one of `reads` changes; `unselected` lists reads that are
    deliberately not registered, each with the reason (the test asserts the group stays unselected, so the
    exclusion is a stated rule and not an oversight)."""

    file: str
    group: str
    reads: tuple[str, ...]
    unselected: tuple[tuple[str, str], ...] = ()
    after: str = (
        ""  # an issue whose submission adds this file: it is not checked for existing before then
    )


APP_SOURCES = ("apps/codekarl/src/", "apps/codekarl/tests/")
SUPERVISOR = "apps/codekarl/tests/supervisor/mod.rs"
ACTIVATION_WATCH = "crates/window/tests/support/activation_watch.rs"
TOOLCHAIN_FILES = ("Cargo.toml", "Cargo.lock", "clippy.toml", "rust-toolchain.toml")
OWNER_RULE = "the owner's rule: scripts select only the app.ui-witness exception; shared configuration selects no native window group"
DEMO_RULE = (
    "the demonstration's files never open a window by themselves (CK-93, CK-126): `rust.app` runs the script headless "
    "and every full run covers it on the glfw-vulkan window"
)
FIXTURE_COPY = (
    "a fixture copy of the file: its content is not asserted, only that a toolchain file exists"
)


QUOTE = '"'
PYTHON_OWN = ("tools", "tests", "stubs", "skills", "target")
PYTHON_OWN_FILES = ("pijul.toml", "pyproject.toml", "AGENTS.md", "CLAUDE.md", ".ck-hub")


def normalized(base: str, relative: str) -> str:
    """The repository-relative path of `relative` taken from the directory `base` (`.` is the root)."""
    return posixpath.normpath(str(PurePosixPath(base) / relative))


def rust_references(path: str, text: str) -> set[str]:
    """The repository-relative paths a Rust test, source or build script names outside its own crate, by the
    idioms the repository uses: `include_str!`/`include_bytes!` and `#[path]` (relative to the file), a path
    joined onto `CARGO_MANIFEST_DIR` and, in a build script, a `"../..."` literal (relative to the crate)."""
    crate = "/".join(path.split("/")[:2])
    found: set[str] = set()
    here = str(PurePosixPath(path).parent)
    for pattern in (r'include_(?:str|bytes)!\(\s*"([^"]+)"', r'#\[path\s*=\s*"([^"]+)"\]'):
        found |= {normalized(here, name) for name in re.findall(pattern, text)}
    manifest = r'CARGO_MANIFEST_DIR"\s*\)\s*\)?\s*\.join\(\s*"([^"]+)"'
    found |= {normalized(crate, name) for name in re.findall(manifest, text)}
    if path.endswith("/build.rs"):
        found |= {normalized(crate, name) for name in re.findall(r'"(\.\./[^"]+)"', text)}
    return {name for name in found if name != crate and not name.startswith(f"{crate}/")}


def python_references(text: str) -> set[str]:
    """The repository-relative paths a Python test reads from outside the Python trees, by the idioms the suite
    uses: the `REPO` or `ROOT` path, or `parents[1]` of the test file, divided by a string literal."""
    names = re.findall(r'\b(?:REPO|ROOT)\s*/\s*"([^"]+)"', text)
    names += re.findall(r'parents\[1\]\s*/\s*"([^"]+)"', text)
    return {
        name.rstrip("/")
        for name in names
        if name.split("/")[0] not in PYTHON_OWN and name not in PYTHON_OWN_FILES
    }


def covered(target: str, reads: Sequence[str]) -> bool:
    """Whether a referenced path is one of a guard's declared reads, or contains or lies inside one."""
    if target == ".":
        return True  # the repository root, joined with names the guard declares individually
    return any(
        target == read.rstrip("/")
        or read.startswith(f"{target}/")
        or target.startswith(read if read.endswith("/") else f"{read}/")
        for read in reads
    )


def unregistered(texts: dict[str, str], guards: Sequence[Guard]) -> list[str]:
    """What a set of source files reads outside its own crate (or the Python trees) that no guard declares."""
    by_file = {guard.file: guard for guard in guards}
    problems = []
    for path, text in sorted(texts.items()):
        references = (
            python_references(text) if path.endswith(".py") else rust_references(path, text)
        )
        guard = by_file.get(path)
        for target in sorted(references):
            if guard is None:
                problems.append(f"{path} reads {target} and is in no guard")
            elif not covered(target, guard.reads):
                problems.append(f"{path} reads {target}, which its guard does not declare")
    return problems


def repository_texts() -> dict[str, str]:
    """The Rust files below the catalog's crate directories (`check.RUST_SOURCE_DIRS`, which `unittest-catalog`
    registers: this scan and its selection are one definition) and the Python test and helper modules under
    `tests/`, by repository-relative path."""
    texts: dict[str, str] = {}
    for directory in check.RUST_SOURCE_DIRS:
        for path in sorted((REPO / directory).rglob("*.rs")):
            relative = path.relative_to(REPO)
            if "target" not in relative.parts:
                texts[str(relative)] = path.read_text()
    for path in sorted((REPO / "tests").glob("*.py")):
        texts[f"tests/{path.name}"] = path.read_text()
    return texts


def sample(entry: str) -> str:
    """A tracked file the entry names: the entry itself, or the first file below a directory entry."""
    if not entry.endswith("/"):
        return entry
    files = sorted(
        str(path.relative_to(REPO))
        for path in (REPO / entry).rglob("*")
        if path.is_file() and "target" not in path.relative_to(REPO).parts
    )
    return files[0]
