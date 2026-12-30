"""CK-51: the guide helper (`tools/guide/ck_guide.py`), against a temporary fixture hub.

The fixture is a hub's `.pipeline` records (batches, a docs journal and receipts, queue manifests, an
accepted pointer and its checkpoint), a metadata directory, a docs copy, a review copy and a log file.
No real hub is touched, and the helper's boundary is tested directly: every fixture file is hashed
before and after each command, and `subprocess` and `os.system` are patched to fail.
"""

import contextlib
import hashlib
import io
import json
import re
import shutil
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools" / "guide"))
import ck_guide

REPO = Path(__file__).resolve().parents[1]
VISION = (
    "# Codekarl vision\n\n## Economy\n\n- **Firm.** The economy comes first.\n\n"
    "## Responsiveness\n\n- **Firm.** The UI never stutters.\n"
)
QUOTE = "The economy comes first."
ECONOMY = "# Economy\n\n## Prices\n\n- **Firm.** Prices follow the market.\n"
MILITARY = "# Military\n\n## Levies\n\n- **Firm.** Levies are raised by the crown.\n"
PRICES_QUOTE = "Prices follow the market."
LEVIES_QUOTE = "Levies are raised by the crown."
AUTHOR = {"identity": "ck-manager", "family": "claude", "role": "manager"}
CLOCK = 1_792_000_000.0


def sha(text: str | bytes) -> str:
    return hashlib.sha256(text.encode() if isinstance(text, str) else text).hexdigest()


def write(path: Path, text: str) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    return path


def objects(value: object) -> list[dict[str, object]]:
    """A JSON array of objects, checked, so the tests can index it under strict typing."""
    assert isinstance(value, list)
    found: list[dict[str, object]] = []
    for item in value:
        assert isinstance(item, dict)
        found.append(item)
    return found


def replace_key(key: str, value: object, coverage: dict[str, object]) -> None:
    coverage[key] = value


def tree_digests(*roots: Path) -> dict[str, str]:
    """The SHA-256 of every file under the roots, keyed by path."""
    found: dict[str, str] = {}
    for root in roots:
        for path in sorted(root.rglob("*")):
            if path.is_file():
                found[str(path)] = sha(path.read_bytes())
    return found


class World:
    """A fixture hub with a chain of publications, a metadata directory and the agent's copies."""

    def __init__(self, base: Path) -> None:
        self.base = base
        self.hub = base / "hub"
        self.meta = base / "meta"
        self.docs = base / "docscopy"
        self.copy = base / "copy"
        self.checkpoint = self.hub / ".pipeline" / "checkpoints" / "head"
        self.files = {"docs/vision.md": VISION, "src/lib.rs": "pub fn a() {}\n"}
        self.executable: set[str] = set()
        self.log = ["PREBASELINE1", "PREBASELINE2"]
        self.submissions: list[str] = []
        self.pointers = [self.pointer_text("genesis")]
        self.ids: list[str] = []
        self.sequence = 0
        (self.docs / "docs" / "guide").mkdir(parents=True)

    # --- pointers and publications -----------------------------------------------------------

    def pointer_text(self, label: str, batch: str | None = None) -> str:
        fingerprint = {
            "files": {
                name: {"executable": name in self.executable, "sha256": sha(text)}
                for name, text in self.files.items()
            },
            "hashes": list(self.log),
        }
        return json.dumps(
            {
                "fingerprint": fingerprint,
                "integration": {} if batch is None else {"batch": batch},
                "previous": None,
                "receipt": f"/receipts/{label}",
                "repo": str(self.checkpoint),
                "schema": 2,
                "submissions": list(self.submissions),
            },
            sort_keys=True,
            separators=(",", ":"),
        )

    @property
    def head(self) -> str:
        return self.pointers[-1]

    def manifest(self, member: str, patches: list[str], issues: tuple[str, ...]) -> Path:
        return write(
            self.hub / ".pipeline" / "queue" / f"{member}.json",
            json.dumps(
                {
                    "id": member,
                    "hashes": patches,
                    "issues": [{"id": i, "revision": "r1", "spec_sha256": "s"} for i in issues],
                },
                sort_keys=True,
            ),
        )

    def batch(
        self,
        identifier: str,
        patches: list[str],
        issues: tuple[str, ...] = ("CK-1",),
        rejected: tuple[list[str], tuple[str, ...]] | None = None,
    ) -> None:
        """A published batch: frozen.json, validated.json, publishing.json and published.json.

        `rejected` is a second submission the batch froze and then dropped at validation (a split
        batch): it is in frozen.json and its queue manifest, not in validated.json or the pointer.
        """
        previous = self.head
        member = f"{identifier}1"
        self.submissions.append(member)
        self.log.extend(patches)
        self.pointers.append(self.pointer_text(identifier, batch=identifier))
        manifest = self.manifest(member, patches, issues)
        frozen = [
            {
                "id": member,
                "manifest_sha256": sha(manifest.read_bytes()),
                "fingerprint_sha256": "f",
            }
        ]
        if rejected is not None:
            dropped = f"{identifier}2"
            dropped_manifest = self.manifest(dropped, rejected[0], rejected[1])
            frozen.append(
                {
                    "id": dropped,
                    "manifest_sha256": sha(dropped_manifest.read_bytes()),
                    "fingerprint_sha256": "f",
                }
            )
        directory = self.hub / ".pipeline" / "batches" / identifier
        write(
            directory / "frozen.json",
            json.dumps(
                {
                    "batch": identifier,
                    "base_pointer_sha256": sha(previous),
                    "members": frozen,
                }
            ),
        )
        write(
            directory / "validated.json",
            json.dumps(
                {
                    "base_pointer_sha256": sha(previous),
                    "members": [member],
                    "membership_manifest_sha256": [sha(manifest.read_bytes())],
                }
            ),
        )
        write(
            directory / "publishing.json",
            json.dumps({"pointer": self.head, "sha256": sha(self.head)}),
        )
        write(
            directory / "published.json",
            json.dumps({"basis": "single-submission", "pointer_sha256": sha(self.head)}),
        )
        self.ids.append(identifier)

    def docs_publication(
        self,
        identifier: str,
        queued: list[str],
        published: list[str],
        files: tuple[str, ...] = ("docs/note.md",),
    ) -> None:
        previous = self.head
        self.log.extend(published)
        self.pointers.append(self.pointer_text(identifier))
        fingerprint = json.loads(self.head)["fingerprint"]
        pipeline = self.hub / ".pipeline" / "docs"
        write(
            pipeline / "receipts" / f"{identifier}.json",
            json.dumps(
                {
                    "kind": "docs",
                    "id": identifier,
                    "fingerprint": fingerprint,
                    "hashes": published,
                    "previous": None,
                }
            ),
        )
        write(
            pipeline / f"{identifier}.json",
            json.dumps(
                {"id": identifier, "hashes": queued, "files": list(files), "state": "published"}
            ),
        )
        self.sequence += 1
        write(
            pipeline / "journal" / f"{self.sequence:08d}.json",
            json.dumps(
                {
                    "seq": self.sequence,
                    "entries": [identifier],
                    "prev": previous,
                    "prev_sha256": sha(previous),
                    "next": self.head,
                }
            ),
        )
        self.ids.append(identifier)

    def standard_chain(self) -> None:
        """B1 -> D1 -> B2 -> D2, the chain most tests walk."""
        self.batch("B1", ["PATCHB1"], ("CK-1", "CK-2"))
        self.docs_publication("D1", ["PATCHD1"], ["PATCHD1"], ("docs/vision.md",))
        self.batch("B2", ["PATCHB2"], ("CK-2",))
        self.docs_publication("D2", ["PATCHD2"], ["PATCHD2"])

    # --- the head, the copies and the metadata -------------------------------------------------

    def publish_head(self) -> None:
        """Write the accepted pointer, the checkpoint, the review copy and the log."""
        write(self.hub / ".pipeline" / "accepted-v2.json", self.head)
        for root in (self.checkpoint, self.copy):
            for name, text in self.files.items():
                write(root / name, text).chmod(0o755 if name in self.executable else 0o644)
        write(self.base / "log.txt", "\n".join(reversed(self.log)) + "\n")

    @property
    def log_file(self) -> Path:
        return self.base / "log.txt"

    def issue(
        self, number: int, title: str, state: str = "open", depends: list[str] | None = None
    ) -> None:
        identifier = f"CK-{number}"
        root = self.meta / "issues" / identifier
        spec = write(root / "spec" / "r1.md", f"# spec of {identifier}\n")
        fields = {
            "depends": depends or [],
            "priority": "P2",
            "state": state,
            "title": title,
            "type": "feature",
        }
        write(
            root / "0001-created.json",
            json.dumps(
                {
                    "at": 1,
                    "authors": [AUTHOR],
                    "fields": fields,
                    "id": identifier,
                    "kind": "created",
                    "spec_sha256": sha(spec.read_bytes()),
                },
                sort_keys=True,
            ),
        )

    def edit(self, number: int, fields: dict[str, object], kind: str = "edit") -> None:
        root = self.meta / "issues" / f"CK-{number}"
        count = len(list(root.glob("[0-9]*-*.json"))) + 1
        write(
            root / f"{count:04d}-{kind}.json",
            json.dumps(
                {
                    "at": count,
                    "authors": [AUTHOR],
                    "fields": fields,
                    "id": f"CK-{number}",
                    "kind": kind,
                },
                sort_keys=True,
            ),
        )

    def comment(self, number: int, text: str) -> None:
        root = self.meta / "issues" / f"CK-{number}" / "comments"
        write(root / f"{len(list(root.glob('*.md'))) + 1}.md", text)

    def spec(self, number: int, revision: int, text: str) -> None:
        write(self.meta / "issues" / f"CK-{number}" / "spec" / f"r{revision}.md", text)

    def review(self, identifier: str, number: int, verdict: str) -> None:
        write(
            self.meta / "reviews" / f"{identifier}.json",
            json.dumps(
                {
                    "id": identifier,
                    "kind": "spec",
                    "verdict": verdict,
                    "issues": [{"id": f"CK-{number}", "revision": "r1", "spec_sha256": "s"}],
                }
            ),
        )

    def standard_world(self) -> None:
        self.issue(1, "First", depends=[])
        self.issue(2, "Second", state="closed")
        self.standard_chain()
        self.publish_head()


def run_main(args: list[str], world: World, *, at: float = CLOCK) -> tuple[int, str, str]:
    """Run the helper's `main` on the world, returning (status, stdout, stderr)."""
    out, err = io.StringIO(), io.StringIO()
    full = ["--hub", str(world.hub), "--meta", str(world.meta), *args]
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        status = ck_guide.main(full, now=lambda: at)
    return status, out.getvalue(), err.getvalue()


class Fixture(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory(prefix="ck-guide-test-")
        self.addCleanup(self.temp.cleanup)
        self.world = World(Path(self.temp.name).resolve())
        self.baseline = sha(self.world.pointers[0])

    def pin(
        self, *extra: str, at: float = CLOCK, cursor: bool = False, baseline: str | None = None
    ) -> str:
        """Phase one of `start`: pins the accepted pointer and returns the run stem."""
        given = [] if cursor else ["--baseline", baseline or self.baseline]
        status, out, err = run_main(["start", *given, *extra], self.world, at=at)
        self.assertEqual(status, 0, err)
        found = re.search(r"pinned (\S+) at", out)
        stem = found.group(1) if found else ""
        self.assertRegex(stem, r"^[0-9]{8}t[0-9]{6}z-[0-9a-f]{8}$")
        self.assertIn(f"tools/ck worker guide-{stem}", out)
        return stem

    def resume(self, stem: str) -> tuple[int, str, str]:
        copy, log = str(self.world.copy), str(self.world.log_file)
        return run_main(["start", "--resume", stem, "--copy", copy, "--log", log], self.world)

    def start(
        self, *extra: str, at: float = CLOCK, cursor: bool = False, baseline: str | None = None
    ) -> tuple[str, Path]:
        """Both phases of `start`; returns the stem and the run directory."""
        stem = self.pin(*extra, at=at, cursor=cursor, baseline=baseline)
        status, _out, err = self.resume(stem)
        self.assertEqual(status, 0, err)
        return stem, self.world.hub / ".pipeline" / "coordination" / "guide" / stem

    def refused(self, args: list[str], needle: str) -> str:
        status, _out, err = run_main(args, self.world)
        self.assertEqual(status, 1, err)
        self.assertIn(needle, err)
        return err

    def coverage(self, run: Path) -> dict[str, object]:
        data = json.loads((run / "coverage.json").read_text())
        assert isinstance(data, dict)
        return data

    def save(self, run: Path, coverage: dict[str, object]) -> None:
        (run / "coverage.json").write_text(json.dumps(coverage, indent=2, sort_keys=True))

    def judge(
        self,
        run: Path,
        verdicts: dict[str, str],
        *,
        findings: list[str] | None = None,
        principles: dict[str, object] | None = None,
    ) -> None:
        """Set every publication's verdict (and issues reviewed), as the agent would."""
        coverage = self.coverage(run)
        publications = coverage["publications"]
        assert isinstance(publications, list)
        for item in publications:
            assert isinstance(item, dict)
            verdict = verdicts.get(str(item["id"]), "reviewed")
            if item["verdict"] == "unreviewed" or str(item["id"]) in verdicts:
                item["verdict"] = verdict
                item["depth"] = "code/tests" if verdict == "reviewed" else ""
                item["note"] = "not looked at" if verdict == "gap" else item.get("note", "")
        issues = coverage["issues"]
        assert isinstance(issues, list)
        for item in issues:
            assert isinstance(item, dict)
            if item["verdict"] == "unreviewed":
                item.update({"verdict": "reviewed", "depth": "effective spec"})
        coverage["findings"] = findings or []
        coverage["principles"] = principles or {}
        self.save(run, coverage)

    def report(self, stem: str, headings: list[str] | None = None) -> None:
        body = "# Guide review\n\nStatus legend\n\n## Findings\n\n"
        for heading in headings or []:
            body += f"### {heading}\n\nA finding.\n\n"
        write(self.world.docs / "docs" / "guide" / f"{stem}.md", body)

    def finish(self, stem: str, *extra: str) -> tuple[int, str, str]:
        return run_main(
            ["finish", "--run", stem, "--docs-copy", str(self.world.docs), *extra],
            self.world,
            at=CLOCK + 100,
        )

    def publish_guide(self) -> None:
        """Stand-in for a docs publication: the docs copy's guide files reach the checkpoint."""
        for root in (self.world.checkpoint, self.world.copy):
            shutil.copytree(
                self.world.docs / "docs" / "guide", root / "docs" / "guide", dirs_exist_ok=True
            )

    def complete(self, stem: str, run: Path, verdicts: dict[str, str] | None = None) -> None:
        """Judge a run, write its report and finish it."""
        self.judge(run, verdicts or {})
        self.report(stem)
        status, _out, err = self.finish(stem)
        self.assertEqual(status, 0, err)

    @property
    def cursor_path(self) -> Path:
        return self.world.docs / "docs" / "guide" / "CURSOR.md"


__all__ = [
    "AUTHOR",
    "CLOCK",
    "ECONOMY",
    "LEVIES_QUOTE",
    "MILITARY",
    "PRICES_QUOTE",
    "QUOTE",
    "REPO",
    "VISION",
    "Fixture",
    "World",
    "ck_guide",
    "objects",
    "replace_key",
    "run_main",
    "sha",
    "tree_digests",
    "write",
]
