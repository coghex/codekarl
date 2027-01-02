"""Shared fixture base and receipt helper for the batch gate test suite."""

import contextlib
import hashlib
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import textwrap
import time
import unittest
from collections.abc import Callable, Iterable, Iterator, Mapping, Sequence
from pathlib import Path
from typing import ClassVar
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import chatfix
import pipeline
import procfix
from environment import signing
from gate import (
    batch,
    docsqueue,
    meta,
    pointer,
    postpublish,
    provenance,
    reviews,
)
from gate import cli as gate_cli
from gate.records import (
    Author,
    BatchCIReceipt,
    BatchValidated,
    DocsEntry,
    IssueRef,
    ManifestV2,
    is_batch_ci_receipt,
    is_manifest_v2,
    load_batch_validated,
    load_ci_receipt,
    load_docs_entry,
    load_manifest,
)
from sessionfix import no_agent


def complete_receipt(partial: Mapping[str, object]) -> dict[str, object]:
    """A fixture receipt with every field a stored `ck-review/1` receipt has.

    The fixtures below state only what their scenario depends on; the boundary that reads receipts
    (`records.load_review_receipt`) requires the rest, so they are filled with neutral values."""
    receipt = {
        "schema": "ck-review/1",
        "recorded": 1,
        "report_sha256": "0" * 64,
        "issues": [],
        "base_examined": None,
        "incremental_over": None,
        **partial,
    }
    held = partial["reviewer"]
    assert isinstance(held, dict)
    reviewer = dict(held)
    if not reviewer.get("owner_signoff"):
        reviewer.setdefault("client", "fixture")
        reviewer.setdefault("model", "fixture-model")
        reviewer.setdefault("evidence", {"path": "/fixture", "offset": 0, "sha256": "0" * 64})
    receipt["reviewer"] = reviewer
    return receipt


class BatchGateBase(unittest.TestCase):
    """Shared Pijul hub, submission, review and batch fixture helpers."""

    def setUp(self) -> None:
        no_agent(self)
        chatfix.guard(self)
        procfix.isolate(self)
        self.temp = tempfile.TemporaryDirectory(prefix="ck-batch-gate-")
        self.addCleanup(self.temp.cleanup)
        root = Path(self.temp.name)
        # RC-1: publication binds the shared chat inputs; every test uses a fixture tree.
        self.shared = chatfix.build_shared(root / "shared-skills")
        os.environ["CK_CHAT_SHARED_ROOT"] = str(self.shared)
        self.signing = signing(Path.home() / "work/codekarl")
        self.signing.__enter__()
        self.addCleanup(self.signing.__exit__, None, None, None)
        self.hub = root / "hub"
        self.hub.mkdir()
        self.base = root / "base"
        self.base.mkdir()
        pipeline.pijul(self.base, "init")
        (self.base / ".ignore").write_text("/.pipeline\n/.ck-hub\n")
        (self.base / "source.txt").write_text("base\n")
        (self.base / "README.md").write_text("base docs\n")
        self.populate_base()
        fixture_catalog = self.base / "tools/check.py"
        if not fixture_catalog.is_file():
            fixture_catalog.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(Path(__file__).resolve().parents[1] / "tools/check.py", fixture_catalog)
        self.record(self.base, "base")
        legacy = pipeline.Pipeline(self.hub, lambda repo, log: True)
        legacy.initialize(self.base)
        old = json.loads(legacy.pointer.read_bytes())
        old["schema"] = 2
        pointer.write_pointer(self.hub / ".pipeline/accepted-v2.json", old)
        self.store = meta.Store(self.hub)
        self.store.ensure()
        self.calls: list[object] = []
        self.real_gc_start = postpublish._start_gc
        self.gc_starts: list[tuple[Path, Path, str]] = []
        self.gc_start_patch = mock.patch.object(
            postpublish,
            "_start_gc",
            side_effect=lambda hub, tools, scope: self.gc_starts.append((hub, tools, scope)),
        )
        self.gc_start_patch.start()
        self.addCleanup(self.gc_start_patch.stop)

    def populate_base(self) -> None:
        """Extra files for the accepted base before it is recorded (a subclass hook)."""

    def chat_inputs(self, log: Path, files: Mapping[str, str] | None = None) -> None:
        """What the real recipe's `install.py ci` writes beside the log (CK_CHAT_INPUTS)."""
        chatfix.write_record(
            log.with_suffix(".chat-inputs.json"), files or chatfix.expected_inputs(self.shared)
        )

    def passing(self, repo: Path, log: Path, fd: int) -> bool:
        log.write_text("ok")
        self.chat_inputs(log)
        return True

    def record(self, repo: Path, message: str) -> None:
        pipeline.pijul(repo, "add", "--recursive", ".")
        pipeline.pijul(repo, "record", "-am", message, "--author", "Gate batch spec")

    CODEX: ClassVar[Author] = {
        "identity": "worker",
        "session": "worker-session",
        "client": "codex",
        "family": "codex",
    }

    CLAUDE: ClassVar[Author] = {
        "identity": "claude-worker",
        "session": "claude-worker-session",
        "client": "claude",
        "family": "claude",
    }

    GEMINI: ClassVar[Author] = {
        "identity": "gemini-worker",
        "session": "gemini-worker-session",
        "client": "gemini",
        "family": "gemini",
    }

    def description(self, author: Author, issues: Iterable[str] = (), **override: object) -> str:
        """The description `ck record` writes: a ck-provenance/1 payload and its digest line."""
        payload = {
            "schema": "ck-provenance/1",
            "issues": list(issues),
            "identity": author["identity"],
            "client": author["client"],
            "session": author["session"],
            "role": "worker",
            "families": [author["family"]],
            "recorded": "2026-10-16T00:00:00+00:00",
            **override,
        }
        payload = {key: value for key, value in payload.items() if value is not None}
        return (
            provenance.PREFIX
            + provenance.payload_digest(payload)
            + "\n"
            + (pointer.canonical(payload).decode())
        )

    def record_as(
        self,
        repo: Path,
        message: str,
        author: Author | None,
        issues: Iterable[str] = (),
        description: str | None = None,
    ) -> None:
        """A real Pijul record carrying provenance (or, with author None, a raw patch)."""
        pipeline.pijul(repo, "add", "--recursive", ".")
        if author is None and description is None:
            self.record(repo, message)
            return
        pipeline.pijul(
            repo,
            "record",
            "-a",
            "-m",
            message,
            "--author",
            (author or self.CODEX)["identity"],
            "--description",
            description or self.description(author or self.CODEX, issues),
        )

    def submission(  # noqa: PLR0913  # test helper with explicit scenario arguments
        self,
        name: str,
        *,
        changed_path: str | None = None,
        authors: Sequence[Author] | None = None,
        raw: bool = False,
        declared: list[Author] | None = None,
        submitter: Author | None = None,
        slots: Callable[[list[str]], dict[str, str | None]] | None = None,
        review: bool = True,
        parent: ManifestV2 | None = None,
        issues: Iterable[IssueRef] = (),
        descriptions: Mapping[int, str] | None = None,
        contents: Mapping[str, str] | None = None,
    ) -> ManifestV2:
        """A live submission. `authors` record one real patch each (default: one Codex worker);
        `raw` records them without provenance; `declared` overrides the manifest's authors."""
        authors = list(authors or [self.CODEX])
        base_state = pointer.read_pointer(self.hub)
        worker = Path(self.temp.name) / name
        source = Path(parent["repo"]) if parent else Path(base_state["repo"])
        pipeline.clone(source, worker, self.hub)
        files = []
        for index, author in enumerate(authors):
            filename = (
                changed_path
                if index == 0 and changed_path is not None
                else f"{name}.txt"
                if index == 0
                else f"{name}-{index}.txt"
            )
            changed_file = worker / filename
            changed_file.parent.mkdir(parents=True, exist_ok=True)
            changed_file.write_text((contents or {}).get(filename, f"{name} {index}\n"))
            files.append(filename)
            override = (descriptions or {}).get(index)
            self.record_as(
                worker,
                f"{name} {index}",
                None if raw else author,
                description=override,
            )
        capture = self.hub / ".pipeline/submissions" / name
        pipeline.clone(worker, capture, self.hub)
        hashes = sorted(pipeline.hashes(capture) - set(base_state["fingerprint"]["hashes"]))
        manifest: ManifestV2 = {
            "schema": 2,
            "id": name,
            "repo": str(capture),
            "hashes": hashes,
            "files": files,
            "fingerprint": pipeline.fingerprint(capture),
            "issues": list(issues),
            "authors": declared
            or [
                {"identity": a["identity"], "session": a["session"], "family": a["family"]}
                for a in authors
            ],
            "supersedes": [],
            "spec": f"fixture submission {name}",
            "provenance": {},
            "base": {"pointer_sha256": "0" * 64, "fingerprint_sha256": "0" * 64},
        }
        if slots is not None:
            manifest["provenance"] = slots(hashes)
        if submitter is not None:
            manifest["submitter"] = submitter
        path = self.hub / ".pipeline/queue" / f"{name}.json"
        pointer.atomic_bytes(path, pointer.canonical(manifest))
        if review:
            self.review_as(
                name, "claude", f"review-{name}", "claude-reviewer", rid=f"review-{name}"
            )
        return manifest

    def review_as(  # noqa: PLR0913  # test helper with explicit scenario arguments
        self,
        name: str,
        family: str,
        session: str,
        identity: str | None = None,
        *,
        rid: str | None = None,
        over: str | None = None,
        kind: str = "submission",
    ) -> str:
        """A fixture approval receipt for a live submission by a reviewer of `family`."""
        path = self.hub / ".pipeline/queue" / f"{name}.json"
        manifest = json.loads(path.read_bytes())
        rid = rid or f"{family}-{session}-{name}"
        receipt = {
            "schema": "ck-review/1",
            "id": rid,
            "kind": kind,
            "subject": reviews.subject_for_submission(path, manifest),
            "verdict": "approved",
            "reviewer": {
                "identity": identity or f"{family}-reviewer-{session}",
                "session": session,
                "role": "reviewer",
                "class": "A",
                "family": family,
                "effort": "high",
            },
        }
        if over:
            receipt["incremental_over"] = over
        self.store.write(
            self.store.repo / "reviews" / f"{rid}.json",
            pointer.canonical(complete_receipt(receipt)),
            "Review",
        )
        return rid

    def eligible_ids(self) -> set[str]:
        return {item["id"] for item in batch.Manager(self.hub).eligible()}

    def integration_receipt(
        self, bid: str, identifier: str = "integration", verdict: str = "approved"
    ) -> None:
        integration_subject = batch.subject(self.hub, bid)
        receipt = {
            "schema": "ck-review/1",
            "id": identifier,
            "kind": "batch",
            "subject": integration_subject,
            "verdict": verdict,
            "reviewer": {
                "identity": "claude-integration",
                "session": f"{identifier}-session",
                "role": "reviewer",
                "class": "A",
                "family": "claude",
                "effort": "high",
            },
        }
        self.store.write(
            self.store.repo / "reviews" / f"{identifier}.json",
            pointer.canonical(complete_receipt(receipt)),
            "Review batch",
        )

    def prepared(self, name: str = "bound") -> tuple[batch.Manager, str]:
        self.submission(name)
        manager = batch.Manager(self.hub, self.passing)
        return manager, manager.prepare()

    def validated(self, bid: str) -> BatchValidated:
        path = batch.batch_path(self.hub, bid) / "validated.json"
        return load_batch_validated(json.loads(path.read_bytes()), str(path))

    def ci_receipt(self, bid: str) -> BatchCIReceipt:
        path = Path(self.validated(bid)["ci_receipt"])
        receipt = load_ci_receipt(json.loads(path.read_bytes()), str(path))
        assert is_batch_ci_receipt(receipt)
        return receipt

    def write_check_log(self, manager: batch.Manager, candidate: Path, log: Path) -> None:
        """A successful fixture run with the real candidate-derived check selection in its log."""
        level = "full" if manager._full else "planned"
        evidence = manager._expected_selection(candidate, level)
        rows = evidence["selection"]
        assert isinstance(rows, list)
        names = [row["name"] for row in rows if row["selected"] is True]
        lines = [
            f"check: recipe {level}; watchdog 2700 s; steps {','.join(names)}",
        ]
        if level == "planned":
            lines.append(
                "check: plan-data: "
                + json.dumps(
                    {
                        "changed_paths": evidence["changed_paths"],
                        "failure": evidence["failure"],
                        "selection": evidence["selection"],
                    },
                    separators=(",", ":"),
                )
            )
        lines.extend(f"check: step {name} took 0.1 s" for name in names)
        lines.append(f"check {level}: {', '.join(f'{name} ok' for name in names)} => PASS")
        log.write_text("\n".join(lines) + "\n")
        if "chat-ci" in names:
            self.chat_inputs(log)

    def fixture_batch(self, submission: str, *, full: bool = False) -> tuple[batch.Manager, str]:
        holder: dict[str, batch.Manager] = {}

        def validate(candidate: Path, log: Path, _fd: int) -> bool:
            self.write_check_log(holder["manager"], candidate, log)
            return True

        manager = batch.Manager(self.hub, validate)
        # These fixtures write the real recipe protocol and exercise the production verifier,
        # while the callback stands in for executing the selected commands.
        manager._custom_validator = False
        holder["manager"] = manager
        return manager, manager.prepare(full=full)

    def candidate_catalog_with_group(self, name: str) -> str:
        source = (Path(__file__).resolve().parents[1] / "tools/check.py").read_text()
        marker = '\nif __name__ == "__main__":'
        self.assertIn(marker, source)
        addition = (
            f'\nSTEPS.append(Step({name!r}, ("full",), lambda: [], '
            'description="Fixture-only catalog step.", paths=("tools/check.py",)))\n'
        )
        return source.replace(marker, addition + marker, 1)

    def approve(
        self, manager: batch.Manager, bid: str, identifier: str = "rc1-integration"
    ) -> None:
        self.integration_receipt(bid, identifier)
        manager.approve(bid)

    def unbind(self, bid: str) -> None:
        """The receipt of a batch prepared by the previously accepted gate: no chat_inputs."""
        validated = self.validated(bid)
        path = Path(validated["ci_receipt"])
        receipt = json.loads(path.read_bytes())
        del receipt["chat_inputs"]
        pointer.atomic_bytes(path, pointer.canonical(receipt))
        validated["ci_receipt_sha256"] = pointer.file_digest(path)
        pointer.atomic_bytes(
            batch.batch_path(self.hub, bid) / "validated.json", pointer.canonical(validated)
        )

    def drift(self) -> None:
        (self.shared / "chat/scripts/pchat").write_text("#!/usr/bin/env python3\n# drifted\n")

    def crash_at(self, point: str) -> Callable[..., None]:
        def crash(name: str, **_: object) -> None:
            if name == point:
                raise RuntimeError(f"injected {point}")

        return crash

    SUBMITTER: ClassVar[Author] = {
        "identity": "codex-submitter",
        "session": "codex-submitter-session",
        "client": "codex",
        "role": "worker",
        "family": "codex",
        "families": ["codex"],
    }

    def new_issue(self, title: str, *, approved: bool) -> str:
        spec = Path(self.temp.name) / f"{title}.md"
        spec.write_text(f"{title} spec\n")
        author: Author = {
            "identity": "spec-author",
            "session": "spec-author-session",
            "family": "codex",
        }
        with mock.patch("gate.meta._authors", return_value=[author]):
            issue_id = self.store.new_issue(title, "task", "P2", spec)
        if approved:
            issue = self.store.show(issue_id)
            assert issue is not None
            self.store.write(
                self.store.repo / "reviews" / f"spec-{issue_id}.json",
                pointer.canonical(
                    complete_receipt(
                        {
                            "id": f"spec-{issue_id}",
                            "kind": "spec",
                            "subject": reviews.subject_for_spec(issue),
                            "verdict": "approved",
                            "reviewer": {
                                "identity": "claude-reviewer",
                                "session": f"spec-reviewer-{issue_id}",
                                "role": "reviewer",
                                "class": "A",
                                "family": "claude",
                                "effort": "high",
                            },
                        }
                    )
                ),
                "Approve spec",
            )
        return issue_id

    def worker_copy(
        self,
        name: str,
        author: Author | None,
        *,
        issues: Iterable[str] = (),
        description: str | None = None,
    ) -> Path:
        """A worker clone of the accepted state with one real recorded patch."""
        base_state = pointer.read_pointer(self.hub)
        worker = Path(self.temp.name) / name
        pipeline.clone(Path(base_state["repo"]), worker, self.hub)
        (worker / f"{name}.txt").write_text(name + "\n")
        self.record_as(worker, name, author, issues, description)
        return worker

    def real_submit(self, copy: Path, issue: str, submitter: Author | None = None) -> ManifestV2:
        args = type("Args", (), {"issue": issue, "spec": "rc2", "supersedes": None, "role": None})()
        with (
            mock.patch("gate.meta._authors", return_value=[submitter or self.SUBMITTER]),
            contextlib.redirect_stdout(io.StringIO()) as output,
        ):
            gate_cli._submit(copy, self.hub, self.store, args)
        queued = self.hub / ".pipeline/queue" / f"{output.getvalue().strip()}.json"
        manifest = load_manifest(json.loads(queued.read_bytes()), str(queued))
        assert is_manifest_v2(manifest)
        return manifest

    def digest_of(self, author: Author, issues: Iterable[str] = ()) -> str:
        return self.description(author, issues)[len(provenance.PREFIX) :].split("\n")[0]

    def new_hashes(self, repo: Path, before: set[str]) -> list[str]:
        return sorted(pipeline.hashes(repo) - before)

    def batch_receipt(self, bid: str, family: str, session: str, identity: str, rid: str) -> None:
        self.store.write(
            self.store.repo / "reviews" / f"{rid}.json",
            pointer.canonical(
                complete_receipt(
                    {
                        "schema": "ck-review/1",
                        "id": rid,
                        "kind": "batch",
                        "subject": batch.subject(self.hub, bid),
                        "verdict": "approved",
                        "reviewer": {
                            "identity": identity,
                            "session": session,
                            "role": "reviewer",
                            "class": "A",
                            "family": family,
                            "effort": "high",
                        },
                    }
                )
            ),
            "Review batch",
        )

    def staged_batch(self, name: str, *, legacy: bool = False) -> tuple[batch.Manager, str]:
        """A prepared batch for one Claude-recorded, Codex-reviewed submission."""
        self.submission(name, authors=[self.CLAUDE], submitter=self.SUBMITTER, review=False)
        self.review_as(name, "codex", f"codex-{name}", rid=f"member-{name}")
        manager = batch.Manager(self.hub, self.passing)
        bid = manager.prepare()
        if legacy:
            path = batch.batch_path(self.hub, bid) / "validated.json"
            validated = json.loads(path.read_bytes())
            del validated["submitters"]
            pointer.atomic_bytes(path, pointer.canonical(validated))
        return manager, bid

    def hold(self, name: str = "G1-HOLD") -> Path:
        directory = self.hub / ".pipeline/batches" / name
        directory.mkdir(parents=True)
        pointer.atomic_bytes(directory / "frozen.json", b"{}")
        return directory

    def accepted_clone(self, name: str) -> Path:
        copy = Path(self.temp.name) / name
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), copy, self.hub)
        return copy

    def docs_row(self, identifier: str) -> DocsEntry:
        path = self.hub / ".pipeline/docs" / f"{identifier}.json"
        return load_docs_entry(json.loads(path.read_bytes()), str(path))

    def queue_docs(self, name: str, files: Mapping[str, str], source: Path | None = None) -> str:
        copy = source or self.accepted_clone(name)
        for name_, text in files.items():
            (copy / name_).parent.mkdir(parents=True, exist_ok=True)
            (copy / name_).write_text(text)
        return docsqueue.Queue(self.hub).capture(copy, name, list(files))

    def submit_closure(self, copy: Path) -> ManifestV2:
        args = type("Args", (), {"issue": "CK-1", "spec": "g1", "supersedes": None, "role": None})()
        row = {"id": "CK-1", "revision": "r1", "spec_sha256": "g1"}
        with (
            mock.patch.object(meta.Store, "show", return_value=row),
            mock.patch.object(meta, "ready", return_value=True),
            contextlib.redirect_stdout(io.StringIO()) as output,
        ):
            gate_cli._submit(copy, self.hub, self.store, args)
        queued = self.hub / ".pipeline/queue" / f"{output.getvalue().strip()}.json"
        manifest = load_manifest(json.loads(queued.read_bytes()), str(queued))
        assert is_manifest_v2(manifest)
        return manifest

    def refused_submit(self, copy: Path, pattern: str) -> None:
        before = sorted(path.name for path in (self.hub / ".pipeline").glob("queue/*.json"))
        captures = sorted(path.name for path in (self.hub / ".pipeline").glob("submissions/*"))
        with self.assertRaisesRegex(RuntimeError, pattern):
            self.submit_closure(copy)
        self.assertEqual(
            before, sorted(path.name for path in (self.hub / ".pipeline").glob("queue/*.json"))
        )
        self.assertEqual(
            captures, sorted(path.name for path in (self.hub / ".pipeline").glob("submissions/*"))
        )

    def frozen_candidate(self, manifest: ManifestV2) -> Path:
        state = pointer.read_pointer(self.hub)
        manager = batch.Manager(self.hub, self.passing)
        passing, failures, _ = manager._validate_groups(
            "G1",
            Path(state["repo"]),
            [manifest],
            False,
            None,  # type: ignore[arg-type]  # the validator here never uses the CI descriptor
        )
        self.assertEqual((len(passing), failures), (1, []))
        return Path(manager._last_candidate)

    def single_submission(
        self,
        name: str,
        *,
        review: bool = True,
        raw: bool = False,
        issues: Iterable[IssueRef] = (),
    ) -> ManifestV2:
        """A submission made on the hub's accepted base, as `ck submit` writes it: its manifest
        names the pointer it was made on (the fixture default names none)."""
        manifest = self.submission(name, review=False, raw=raw, issues=issues)
        manifest["base"] = {
            "pointer_sha256": pointer.file_digest(self.hub / ".pipeline/accepted-v2.json"),
            "fingerprint_sha256": "0" * 64,
        }
        path = self.hub / ".pipeline/queue" / f"{name}.json"
        pointer.atomic_bytes(path, pointer.canonical(manifest))
        if review:
            self.review_as(
                name, "claude", f"review-{name}", "claude-reviewer", rid=f"review-{name}"
            )
        return manifest

    def timed(
        self,
        steps: Mapping[str, float] | None = None,
        *,
        watchdog: float = 2700,
        header: str | None = None,
        summary: bool = True,
        raw: Sequence[str] | None = None,
    ) -> Callable[[Path, Path, int], bool]:
        """A passing CI run whose log is what a candidate's `check.py` writes: the recipe header,
        a timing line per step and the final summary."""
        timings = {"fmt": 0.2, "test": 9.6, "unittest-check": 96.0} if steps is None else steps

        def validate(repo: Path, log: Path, fd: int) -> bool:
            if raw is not None:  # the log exactly as given
                log.write_text("\n".join(raw) + "\n")
                self.chat_inputs(log)
                return True
            lines = ["check: candidate lease held on /candidate"]
            lines.append(
                header
                if header is not None
                else f"check: recipe full; watchdog {watchdog:g} s; steps {','.join(timings)}"
            )
            lines += [
                f"check: step {name} took {seconds:.1f} s" for name, seconds in timings.items()
            ]
            if summary:
                lines.append(f"check full: {', '.join(f'{n} ok' for n in timings)} => PASS")
            log.write_text("\n".join(lines) + "\n")
            self.chat_inputs(log)
            return True

        return validate

    def single_batch(
        self, name: str = "solo", validator: Callable[[Path, Path, int], bool] | None = None
    ) -> tuple[batch.Manager, str]:
        self.single_submission(name)
        manager = batch.Manager(self.hub, validator or self.timed())
        return manager, manager.prepare()

    def refused_single(self, manager: batch.Manager, bid: str, reason: str) -> None:
        """The single path refuses with `reason` and the next action, and writes nothing."""
        directory = batch.batch_path(self.hub, bid)
        before = (self.hub / ".pipeline/accepted-v2.json").read_bytes()
        with self.assertRaises(RuntimeError) as caught:
            manager.publish(bid)
        self.assertRegex(str(caught.exception), reason)
        self.assertIn("request an integration review", str(caught.exception))
        self.assertEqual((self.hub / ".pipeline/accepted-v2.json").read_bytes(), before)
        self.assertFalse((directory / "publishing.json").exists())
        self.assertFalse((directory / "published.json").exists())

    def retire(self, manager: batch.Manager, bid: str, name: str) -> None:
        """End a batch and withdraw its member so that the next batch of the test is its own."""
        manager.cancel(bid, "next case")
        self.store.write(
            self.store.repo / f"events/withdraw-{name}.json",
            pointer.canonical({"kind": "withdrawn", "submission": name, "reason": "fixture"}),
            "Withdraw a fixture member",
        )

    def revoke(self, review: str) -> None:
        self.store.write(
            self.store.repo / f"events/revoke-{review}.json",
            pointer.canonical({"kind": "revocation", "review": review, "reason": "fixture"}),
            "Revoke review fixture",
        )

    def _rewrite_single_intent_timing(
        self, name: str, edits: dict[str, object]
    ) -> tuple[str, bytes]:
        _, bid = self.single_batch(name)
        with self.assertRaisesRegex(RuntimeError, "injected after_publish_intent"):
            batch.Manager(self.hub, hook=self.crash_at("after_publish_intent")).publish(bid)
        directory = batch.batch_path(self.hub, bid)
        intent = json.loads((directory / "publishing.json").read_bytes())
        written = json.loads(intent["pointer"])
        written["integration"]["timing"].update(edits)
        raw = pointer.canonical(written)
        intent["pointer"] = raw.decode()
        intent["sha256"] = hashlib.sha256(raw).hexdigest()
        pointer.atomic_bytes(directory / "publishing.json", pointer.canonical(intent))
        return bid, raw

    def _assert_refuses_legacy_intent(self, name: str, edits: dict[str, object]) -> None:
        bid, _ = self._rewrite_single_intent_timing(name, edits)
        directory = batch.batch_path(self.hub, bid)
        before = (self.hub / ".pipeline/accepted-v2.json").read_bytes()
        with self.assertRaisesRegex(
            RuntimeError, "Publication intent does not match the validated result"
        ):
            batch.Manager(self.hub).publish(bid)
        self.assertEqual((self.hub / ".pipeline/accepted-v2.json").read_bytes(), before)
        self.assertFalse((directory / "published.json").exists())

    def assert_slowest_step_matches_the_log(self, text: str, slowest: object) -> None:
        """The gate's `slowest_step` is a step of the log's header whose logged time is the log's highest.

        Read from the log with its own patterns, not with the gate's timing parser. A tie is fine: the checker
        rounds each time to 0.1 s and the gate takes the first of equal times, so which of two quick steps is
        named depends on the machine, and the log is what says whether the name is consistent.
        """
        header = re.search(r"^check: recipe \S+; watchdog \d+ s; steps (\S+)$", text, re.MULTILINE)
        self.assertIsNotNone(header, "the log has no run header")
        assert header is not None  # for the type checker
        steps = header.group(1).split(",")
        times = {
            name: float(seconds)
            for name, seconds in re.findall(
                r"^check: step (\S+) took ([0-9.]+) s$", text, re.MULTILINE
            )
        }
        self.assertIn(slowest, steps)
        self.assertIn(slowest, times, "the log has no timing line for the named step")
        self.assertEqual(times[str(slowest)], max(times.values()))

    HOOK_SCRIPT = textwrap.dedent(
        """\
        #!{python}
        import json, os, sys
        sys.path.insert(0, {tools!r})
        from pathlib import Path
        from gate import locks
        hub = Path(os.environ["CK_HUB"])
        with locks.ci(hub), locks.state(hub):  # a held lock would refuse here
            pass
        row = {{"cwd": os.getcwd(), "hub": str(hub), "stdin": sys.stdin.read(), "leases": [
            name for name in ("CK_LEASE_FDS", "CK_CI_LOCK_FD") if name in os.environ]}}
        print("hook ran", flush=True)  # the log first: the row is the parent's witness that all is written
        with (hub / "hook-calls.jsonl").open("a") as stream:
            stream.write(json.dumps(row) + "\\n")
        sys.exit({code})
        """
    )

    def install_hook(self, *, code: int = 0, executable: bool = True) -> Path:
        hook = self.hub / postpublish.HOOK
        hook.parent.mkdir(parents=True, exist_ok=True)
        tools = Path(pointer.__file__).resolve().parent.parent
        hook.write_text(self.HOOK_SCRIPT.format(python=sys.executable, tools=str(tools), code=code))
        hook.chmod(0o755 if executable else 0o644)
        return self.hub / "hook-calls.jsonl"

    def hook_calls(self, calls: Path, count: int) -> list[dict[str, object]]:
        """The rows the detached hook wrote, once `count` of them exist (it runs after ck returns)."""
        deadline = time.monotonic() + 30
        rows: list[dict[str, object]] = []
        while time.monotonic() < deadline:
            if calls.exists():
                rows = [json.loads(line) for line in calls.read_text().splitlines()]
                if len(rows) >= count:
                    break
            time.sleep(0.05)
        log = self.hub / postpublish.LOG
        self.assertEqual(len(rows), count, log.read_text() if log.exists() else "no hook log")
        return rows

    @contextlib.contextmanager
    def spawns(self, fail: Exception | None = None) -> Iterator[list[str]]:
        """The hook launches while it is active (Pijul and other children pass through)."""
        launched: list[str] = []
        real = subprocess.Popen

        def popen(command: list[str], *args: object, **kwargs: object) -> object:
            if str(command[0]).endswith(postpublish.HOOK):
                launched.append(str(command[0]))
                if fail is not None:
                    raise fail
            return real(command, *args, **kwargs)  # type: ignore[call-overload]  # a pass-through

        with mock.patch.object(subprocess, "Popen", popen):
            yield launched

    def ck(self, *argv: str) -> int:
        with contextlib.redirect_stdout(io.StringIO()):
            return gate_cli.run(self.hub, self.hub, list(argv))

    def approved(self, name: str = "hooked") -> str:
        manager, bid = self.prepared(name)
        self.approve(manager, bid)
        return bid

    def docs_copy(self, text: str) -> Path:
        copy = Path(self.temp.name) / f"docs-copy-{len(text)}"
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), copy, self.hub)
        (copy / "README.md").write_text(text)
        return copy

    def home_docs(self, name: str, text: str, home: Path) -> Path:
        copy = Path(self.temp.name) / name
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), copy, self.hub)
        (copy / "README.md").write_text(text)
        return copy

    def docs_state(self) -> tuple[bytes, list[str]]:
        docs = self.hub / ".pipeline/docs"
        return (
            (self.hub / ".pipeline/accepted-v2.json").read_bytes(),
            sorted(path.name for path in [*docs.glob("*.json"), *(docs / "captures").glob("*")]),
        )
