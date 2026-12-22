"""Store the Quaternary extract as several whole GeoPackages, each small enough for GitHub.

GitHub refuses a file over 100 MB. Each piece holds a run of consecutive fid values, and the pieces joined in
order are the whole extract: where polygons overlap the earliest record wins, so the order matters. This module
needs only the standard library, so the tests can load it; prepare_sources.py, which cannot be loaded there,
calls it. Run it on a whole extract to replace the committed pieces and print their sources.toml entries.
"""

from __future__ import annotations

import argparse
import hashlib
import shutil
import sqlite3
import tempfile
from collections.abc import Iterable, Sequence
from contextlib import closing
from dataclasses import dataclass
from pathlib import Path

LAYER = "quaternary"
# The value columns, in the order rows_sha256 reads them after the fid.
COLUMNS = ("geom", "QSED_TYPE", "QSED_CODE", "LEGENDDESC")
# Geometry and text bytes put in one piece. Page and index overhead comes on top, hence the larger file limit.
PAYLOAD_LIMIT = 60_000_000
FILE_LIMIT = 75_000_000
NULL_LENGTH = b"\xff" * 8


@dataclass(frozen=True)
class Limits:
    """The byte limits of one piece: its geometry and text, and its finished file."""

    payload: int = PAYLOAD_LIMIT
    file: int = FILE_LIMIT


@dataclass(frozen=True)
class Piece:
    """One finished piece and the run of fid values it holds."""

    path: Path
    first_fid: int
    last_fid: int


def file_sha256(path: Path) -> str:
    """The SHA-256 of a file's bytes."""
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def _open(path: Path) -> sqlite3.Connection:
    """Open an existing extract for reading only."""
    return sqlite3.connect(f"{path.resolve().as_uri()}?mode=ro", uri=True)


def rows_digest(paths: Iterable[Path]) -> tuple[int, str]:
    """Count and hash the rows of these files, in the given order and each by fid: `rows` and `rows_sha256`."""
    digest = hashlib.sha256()
    count = 0
    query = f"SELECT fid, {', '.join(COLUMNS)} FROM {LAYER} ORDER BY fid"
    for path in paths:
        with closing(_open(path)) as database:
            for fid, *values in database.execute(query):
                count += 1
                for value in (str(fid), *values):
                    if value is None:
                        digest.update(NULL_LENGTH)
                        continue
                    data = value.encode() if isinstance(value, str) else value
                    digest.update(len(data).to_bytes(8, "big"))
                    digest.update(data)
    return count, digest.hexdigest()


def plan_runs(whole: Path, payload_limit: int) -> list[tuple[int, int]]:
    """The first and last fid of each piece: a piece takes rows until the next would pass the limit."""
    size = " + ".join(f"COALESCE(LENGTH(CAST({name} AS BLOB)), 0)" for name in COLUMNS)
    runs: list[tuple[int, int]] = []
    filled = 0
    with closing(_open(whole)) as database:
        for fid, payload in database.execute(f"SELECT fid, {size} FROM {LAYER} ORDER BY fid"):
            if payload > payload_limit:
                raise ValueError(
                    f"{whole.name}: row {fid} has {payload} bytes, over the {payload_limit} of a piece"
                )
            if runs and filled + payload <= payload_limit:
                runs[-1] = (runs[-1][0], fid)
                filled += payload
            else:
                runs.append((fid, fid))
                filled = payload
    if not runs:
        raise ValueError(f"{whole.name}: no rows")
    return runs


def split(whole: Path, folder: Path, limits: Limits) -> list[Piece]:
    """Write the pieces of `whole` into `folder`. The delete triggers keep the spatial index and feature count."""
    pieces = []
    for number, (first, last) in enumerate(plan_runs(whole, limits.payload), start=1):
        path = folder / f"{LAYER}-{number}.gpkg"
        shutil.copyfile(whole, path)
        with closing(sqlite3.connect(path)) as database:
            with database:
                database.execute(
                    f"DELETE FROM {LAYER} WHERE fid NOT BETWEEN ? AND ?", (first, last)
                )
            database.execute("VACUUM")
        if path.stat().st_size > limits.file:
            raise ValueError(
                f"{path.name}: {path.stat().st_size} bytes, over the {limits.file} of a piece"
            )
        pieces.append(Piece(path, first, last))
    return pieces


def replace_extracts(
    whole: Path, others: Sequence[Path], destination: Path, limits: Limits | None = None
) -> str:
    """Split `whole` beside itself, check everything, and only then move all new extracts to `destination`.

    `whole` and `others` lie in one temporary folder on the destination's file system. Any failure before the
    moves leaves the destination as it was. Returns the entries for sources.toml, which is edited by hand.
    """
    limits = limits or Limits()
    for path in others:
        if path.stat().st_size > limits.file:
            raise ValueError(
                f"{path.name}: {path.stat().st_size} bytes, over {limits.file}, and its readers only take "
                "a single file"
            )
    pieces = split(whole, whole.parent, limits)
    rows = rows_digest([whole])
    if rows_digest([piece.path for piece in pieces]) != rows:
        raise ValueError(f"{whole.name}: the pieces do not hold the same rows as the whole file")
    entries = manifest_entries(whole, pieces, rows)
    entries += "".join(f"\n{path.name}: sha256 = {file_sha256(path)}" for path in others)

    new = {piece.path.name for piece in pieces}
    old = [destination / f"{LAYER}.gpkg", *destination.glob(f"{LAYER}-*.gpkg")]
    for path in (*(piece.path for piece in pieces), *others):
        path.replace(destination / path.name)
    for path in old:
        if path.name not in new:
            path.unlink(missing_ok=True)
    return entries


def manifest_entries(whole: Path, pieces: Sequence[Piece], rows: tuple[int, str]) -> str:
    """The Quaternary lines of sources.toml for these pieces."""
    lines = [
        f"rows = {rows[0]}",
        f'rows_sha256 = "{rows[1]}"',
        f'whole_sha256 = "{file_sha256(whole)}"',
    ]
    for piece in pieces:
        lines += [
            "",
            "[[source.piece]]",
            f'extract = "src/{piece.path.name}"',
            f'sha256 = "{file_sha256(piece.path)}"',
            f"first_fid = {piece.first_fid}",
            f"last_fid = {piece.last_fid}",
        ]
    return "\n".join(lines) + "\n"


def main() -> None:
    """Replace the committed pieces from one whole extract."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("whole", type=Path, help="the whole Quaternary extract")
    parser.add_argument("destination", type=Path, help="the folder of the committed extracts")
    parser.add_argument("--payload-limit", type=int, default=PAYLOAD_LIMIT)
    parser.add_argument("--file-limit", type=int, default=FILE_LIMIT)
    arguments = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=arguments.destination.resolve().parent) as folder:
        whole = Path(folder) / f"{LAYER}.gpkg"
        shutil.copyfile(arguments.whole, whole)
        limits = Limits(arguments.payload_limit, arguments.file_limit)
        print(replace_extracts(whole, [], arguments.destination, limits))


if __name__ == "__main__":
    main()
