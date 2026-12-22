"""Per-criterion tracker, identity and review coverage on real Pijul metadata."""

import contextlib
import hashlib
import inspect
import io
import json
import os
import subprocess
import sys
import tempfile
import threading
import unittest
from collections.abc import Mapping, Sequence
from datetime import datetime
from pathlib import Path
from typing import Any, ClassVar
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from environment import signing
from gate import bootstrap_core, classes, cli, lease, meta, pointer, provenance, reviews, sessions
from gate.records import (
    AiReviewer,
    Author,
    Fingerprint,
    Issue,
    IssueEvent,
    ManifestInfo,
    ManifestLegacy,
    ManifestV2,
    MetaEvent,
    ModelUse,
    RecordError,
    ReviewRow,
    RoleMapping,
    Subject,
    SubmissionSubject,
    is_agent,
    is_manifest_v2,
    load_author,
    load_issue_event,
    load_manifest,
    load_provenance,
)
from pipeline import doc_path, pijul
from sessionfix import CopilotSession, no_agent

# Unknown, human and multi-family authorship: any two distinct families and two distinct sessions of the three.
ALL_FAMILIES_TWICE = reviews.Requirement(frozenset({"claude", "codex", "gemini"}), 2)

EMPTY: Fingerprint = {"hashes": [], "files": {}}


def person(identity: str, session: str, family: str) -> Author:
    return {"identity": identity, "session": session, "family": family}


def subject_of(name: str) -> SubmissionSubject:
    return {"submission": name, "manifest_sha256": "m", "fingerprint_sha256": "f"}


def reviewer_of(
    identity: str, session: str, *, family: str = "claude", rank: str = "A", effort: str = "high"
) -> AiReviewer:
    return {
        "identity": identity,
        "family": family,
        "role": "reviewer",
        "client": family,
        "session": session,
        "model": "fixture-model",
        "effort": effort,
        "class": rank,
        "evidence": {"path": "/fixture/session.jsonl", "offset": 0, "sha256": "0" * 64},
    }


def row_of(
    subject: SubmissionSubject,
    reviewer: AiReviewer,
    *,
    verdict: str = "approved",
    incremental_over: str | None = None,
    revoked: bool = False,
) -> ReviewRow:
    """A stored `ck-review/1` receipt as `receipt_rows` returns it."""
    return {
        "schema": "ck-review/1",
        "id": f"review-{reviewer['session']}",
        "kind": "submission",
        "verdict": verdict,
        "recorded": 1,
        "report_sha256": "0" * 64,
        "issues": [],
        "reviewer": reviewer,
        "subject": subject,
        "base_examined": None,
        "incremental_over": incremental_over,
        "revoked": revoked,
    }


def legacy(identifier: str, hashes: list[str]) -> ManifestLegacy:
    return {
        "id": identifier,
        "repo": "/fixture",
        "spec": "fixture",
        "hashes": hashes,
        "fingerprint": EMPTY,
    }


def setUpModule() -> None:
    """Every test of this module reads the fixture class master (`GateCriteria.MASTER`) through `CK_MODEL_CLASSES`, never the owner's
    `~/.config/model-classes.toml`, so that re-pointing a class to another model changes no test."""
    directory = tempfile.TemporaryDirectory(prefix="ck-criteria-classes-")
    unittest.addModuleCleanup(directory.cleanup)
    path = Path(directory.name) / "model-classes.toml"
    path.write_text(GateCriteria.MASTER)
    patcher = mock.patch.dict(os.environ, {"CK_MODEL_CLASSES": str(path)})
    patcher.start()
    unittest.addModuleCleanup(patcher.stop)


class GateCriteria(unittest.TestCase):
    def setUp(self) -> None:
        no_agent(self)
        self.temp = tempfile.TemporaryDirectory(prefix="ck-gate-criteria-")
        self.addCleanup(self.temp.cleanup)
        self.signing = signing(Path.home() / "work/codekarl")
        self.signing.__enter__()
        self.addCleanup(self.signing.__exit__, None, None, None)
        self.root = Path(self.temp.name) / "project"
        self.root.mkdir()
        pijul(self.root, "init")
        (self.root / ".ignore").write_text("/.pipeline\n")
        (self.root / "source.txt").write_text("base\n")
        pijul(self.root, "add", "--recursive", ".")
        pijul(self.root, "record", "-am", "base", "--author", "Gate criteria")
        self.hub = Path(self.temp.name) / "hub"
        self.hub.mkdir()
        self.store = meta.Store(self.hub)
        self.store.ensure()

    def agent(
        self,
        *,
        family: str = "codex",
        role: str = "manager",
        session: str = "worker-1",
        model: str | None = None,
    ) -> Author:
        client = family
        model = model or ("gpt-6-luna" if family == "codex" else "claude-opus-5.5")
        return {
            "identity": f"{session}-identity",
            "client": client,
            "session": session,
            "role": role,
            "family": family,
            "models": [{"model": model, "effort": "high"}],
            "evidence": {"path": "/fixture/session.jsonl", "offset": 1, "sha256": "0" * 64},
        }

    def bind(self, row: Mapping[str, object], client: str, content: str) -> None:
        root = Path(self.temp.name) / f"{client}-logs"
        root.mkdir(exist_ok=True)
        (root / f"{row['session_id']}.jsonl").write_text(content)
        registry = Path(self.temp.name) / "registry.json"
        registry.write_text(json.dumps(row))
        os_env = {
            "CK_SESSION_EVIDENCE": str(registry),
            "CK_SESSION_ROOTS": json.dumps({client: str(root)}),
        }
        for key, value in os_env.items():
            self.addCleanup(mock.patch.dict, __import__("os").environ, {key: value})
        patcher = mock.patch.dict(__import__("os").environ, os_env)
        patcher.start()
        self.addCleanup(patcher.stop)

    def issue(self, name: str = "issue", spec: bytes = b"contract\n") -> str:
        source = Path(self.temp.name) / f"{name}.md"
        source.write_bytes(spec)
        with mock.patch("gate.meta._authors", return_value=[self.agent()]):
            return self.store.new_issue(name, "task", "P2", source)

    def spec_file(self, name: str = "copilot-spec") -> Path:
        source = Path(self.temp.name) / f"{name}.md"
        source.write_bytes(b"contract\n")
        return source

    def shown(self, identifier: str) -> Issue:
        issue = self.store.show(identifier)
        assert issue is not None
        return issue

    def run_cli(self, *argv: str) -> str:
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            cli.run(self.root, self.hub, list(argv))
        return output.getvalue()

    def test_c30_role_is_accepted_wherever_an_unbound_agent_authenticates(self) -> None:
        for argv in (
            ["record", "-m", "x", "--issue", "CK-1"],
            ["issue", "new", "--title", "t", "--type", "task", "--spec", "s"],
            ["issue", "spec", "CK-1", "--file", "f"],
            ["issue", "edit", "CK-1"],
            ["issue", "close", "CK-1", "--reason", "wontfix"],
            ["issue", "reopen", "CK-1", "--reason", "r"],
            ["submit", "--issue", "CK-1", "--spec", "s"],
            ["review", "submission", "S", "--verdict", "approved", "--report", "r"],
            ["review", "spec", "CK-1@r1"],
            ["review", "batch", "B"],
            ["review", "revoke", "R", "--reason", "r"],
            ["session"],
        ):
            with self.subTest(argv=argv):
                self.assertEqual(
                    cli.parser().parse_args([*argv, "--role", "reviewer"]).role, "reviewer"
                )
                self.assertIsNone(cli.parser().parse_args(argv).role)

    def test_c31_unbound_copilot_agent_defaults_or_declares_role_for_record(self) -> None:
        CopilotSession(self, "claude-sonnet-5.5").activate()
        defaulted = provenance.make_payload(["CK-1"])
        self.assertEqual(
            (
                defaulted["client"],
                defaulted["role"],
                defaulted["families"],
                defaulted["identity"][:8],
            ),
            ("copilot", "worker", ["claude"], "copilot:"),
        )
        payload = provenance.make_payload(["CK-1"], "worker")
        self.assertEqual(
            (payload["mapping"]["class"], payload["mapping"]["model"]), ("B", "claude-sonnet-5-5")
        )
        # Out-of-convention class on a known brand is recorded rather than refused.
        other_role = provenance.make_payload(["CK-1"], "reviewer")
        self.assertEqual(
            (other_role["role"], other_role["mapping"]["class"], other_role["families"]),
            ("reviewer", "B", ["claude"]),
        )

    def test_c32_human_declaring_a_role_is_refused_everywhere(self) -> None:
        message = "declared role requires verifiable agent session evidence"
        with self.assertRaisesRegex(RuntimeError, message):
            provenance.make_payload(["CK-1"], "worker")
        with self.assertRaisesRegex(RuntimeError, message):
            self.store.new_issue("t", "task", "P2", self.spec_file(), "manager")
        with self.assertRaisesRegex(RuntimeError, message):
            reviews._reviewer("reviewer")
        with self.assertRaisesRegex(RuntimeError, message):
            self.run_cli("session", "--role", "worker")
        self.assertEqual(self.store.issues(), [])
        self.assertEqual(meta._authors()[0]["role"], "owner")
        self.assertEqual(json.loads(self.run_cli("session")), {"human": True})
        with self.assertRaisesRegex(RuntimeError, "Human-authored reviews"):
            reviews._reviewer(None)

    def test_c33_bound_role_contradiction_and_non_reviewer_review_refuse(self) -> None:
        row = {"name": "bound", "brand": "codex", "session_id": "bound", "role": "worker"}
        self.bind(
            row,
            "codex",
            '{"type":"turn_context","payload":{"model":"gpt-6-luna","effort":"high"}}\n',
        )
        with self.assertRaisesRegex(RuntimeError, "contradicts"):
            meta._authors("manager")
        with self.assertRaisesRegex(RuntimeError, "contradicts"):
            reviews._reviewer("reviewer")
        with self.assertRaisesRegex(RuntimeError, "require the reviewer role"):
            reviews._reviewer(None)
        self.assertEqual(meta._authors()[0]["role"], "worker")

    def test_c34_copilot_manager_issue_records_effective_role_and_defaults_unbound(self) -> None:
        session = CopilotSession(self, "claude-opus-5.5").activate()
        spec = self.spec_file()
        default_id = self.store.new_issue("t", "task", "P2", spec)
        default_author = self.shown(default_id)["spec_authors"][0]
        self.assertEqual(
            (
                default_author["identity"],
                default_author["client"],
                default_author["role"],
                default_author["family"],
            ),
            (f"copilot:{session.id}", "copilot", "manager", "claude"),
        )
        output = self.run_cli(
            "issue",
            "new",
            "--title",
            "t",
            "--type",
            "task",
            "--spec",
            str(spec),
            "--role",
            "manager",
        )
        author = self.shown(output.strip())["spec_authors"][0]
        self.assertEqual(
            (author["identity"], author["client"], author["role"], author["family"]),
            (f"copilot:{session.id}", "copilot", "manager", "claude"),
        )
        self.run_cli("issue", "spec", output.strip(), "--file", str(spec))
        self.assertEqual(self.shown(output.strip())["revision"], "r2")
        self.run_cli("issue", "spec", output.strip(), "--file", str(spec), "--role", "manager")
        self.assertEqual(self.shown(output.strip())["revision"], "r3")
        # Known brand with an explicit worker role is accepted and recorded.
        self.run_cli("issue", "edit", output.strip(), "--title", "u", "--role", "worker")
        self.assertEqual(self.shown(output.strip())["title"], "u")

    def test_c35_submit_refuses_human_declared_role_and_defaults_unbound_agent(self) -> None:
        args = ["submit", "--issue", "CK-1", "--spec", "x"]
        ready = {"id": "CK-1", "revision": "r1", "spec_sha256": "0"}
        with (
            mock.patch.object(meta.Store, "show", return_value=ready),
            mock.patch.object(meta, "ready", return_value=True),
            mock.patch("pipeline.clean") as clean,
            self.assertRaisesRegex(RuntimeError, "declared role requires"),
        ):
            self.run_cli(*args, "--role", "worker")
        clean.assert_not_called()
        CopilotSession(self, "claude-sonnet-5.5").activate()
        self.assertEqual(
            [
                meta._authors(None, default_role="worker")[0][key]
                for key in ("client", "role", "family")
            ],
            ["copilot", "worker", "claude"],
        )
        self.assertEqual(
            [meta._authors("worker")[0][key] for key in ("client", "role", "family")],
            ["copilot", "worker", "claude"],
        )

    def test_c36_copilot_reviewer_defaults_reviewer_role_and_refuses_non_reviewer_role(
        self,
    ) -> None:
        number = self.issue()
        report = Path(self.temp.name) / "report.md"
        report.write_text("approved\n")
        session = CopilotSession(self, "claude-opus-5.5").activate()
        subject = f"{number}@r1"
        review = ["review", "spec", subject, "--verdict", "approved", "--report", str(report)]
        with self.assertRaisesRegex(RuntimeError, "require the reviewer role"):
            self.run_cli(*review, "--role", "worker")
        self.assertEqual(reviews.receipt_rows(self.store), [])
        # An unbound agent defaults to the reviewer role on `ck review`.
        rid = self.run_cli(*review).strip()
        (receipt,) = reviews.receipt_rows(self.store)
        self.assertEqual(receipt["reviewer"].get("session"), session.id)
        self.assertEqual(
            [receipt["reviewer"].get(key) for key in ("client", "role", "class", "family")],
            ["copilot", "reviewer", "A", "claude"],
        )
        revoke = ["review", "revoke", rid, "--reason", "superseded"]
        self.run_cli(*revoke)
        self.assertTrue(reviews.receipt_rows(self.store)[0]["revoked"])

    def test_c37_session_diagnostic_reports_without_writing(self) -> None:
        before = sorted(path.relative_to(self.hub) for path in self.hub.rglob("*"))
        CopilotSession(self, "claude-opus-5.5").activate()
        report = json.loads(self.run_cli("session", "--role", "worker"))
        self.assertEqual(
            (report["client"], report["role"], report["mapping"]),
            (
                "copilot",
                "worker",
                {"class": "A", "family": "claude", "model": "claude-opus-5-5", "effort": "high"},
            ),
        )
        self.assertTrue(report["identity"].startswith("copilot:"))
        unbound = json.loads(self.run_cli("session"))
        self.assertIsNone(unbound["role"])
        self.assertIn("must declare --role", unbound["error"])
        # A known brand on another class still resolves.
        CopilotSession(self, "claude-sonnet-5.5").activate()
        other_role = json.loads(self.run_cli("session", "--role", "reviewer"))
        self.assertNotIn("error", other_role)
        self.assertEqual(
            (other_role["mapping"]["class"], other_role["mapping"]["family"]), ("B", "claude")
        )
        self.assertEqual(before, sorted(path.relative_to(self.hub) for path in self.hub.rglob("*")))

    def test_c01_role_alias_effort_and_bound_identity(self) -> None:
        self.assertEqual(
            classes.verify("reviewer", "copilot", [{"model": "claude-opus-5.5", "effort": "high"}])[
                "family"
            ],
            "claude",
        )
        self.assertEqual(
            classes.verify("manager", "claude", [{"model": "claude-opus-5-5", "effort": "high"}])[
                "class"
            ],
            "A",
        )
        medium = classes.verify(
            "reviewer", "claude", [{"model": "claude-opus-5-5", "effort": "medium"}]
        )
        self.assertEqual(
            (medium["class"], medium["family"], medium["effort"]), ("A", "claude", "medium")
        )
        row = {"name": "bound-worker", "brand": "codex", "session_id": "bound", "role": "manager"}
        self.bind(
            row,
            "codex",
            '{"type":"turn_context","payload":{"model":"gpt-6-astra","effort":"high"}}\n',
        )
        with self.assertRaisesRegex(RuntimeError, "contradicts"):
            provenance.make_payload(["CK-1"], "reviewer")

    def test_c02_copilot_utility_and_model_history(self) -> None:
        log = Path(self.temp.name) / "copilot.jsonl"
        log.write_text(
            "\n".join(
                [
                    json.dumps(
                        {
                            "type": "session.start",
                            "payload": {
                                "selectedModel": "claude-opus-5.5",
                                "reasoningEffort": "high",
                            },
                        }
                    ),
                    json.dumps({"type": "model.gpt-4o-mini", "payload": {}}),
                    json.dumps({"type": "model.gpt-5.6-luna-utility", "payload": {}}),
                    json.dumps({"type": "assistant.message", "data": {"model": "claude-opus-5.5"}}),
                    json.dumps(
                        {"type": "session.model_change", "payload": {"newModel": "gpt-6-luna"}}
                    ),
                    json.dumps({"type": "model.gpt-5.4-nano", "payload": {}}),
                    json.dumps({"type": "assistant.message", "data": {"model": "gpt-6-luna"}}),
                ]
            )
            + "\n"
        )
        history, _, _ = sessions.history(log, "copilot")
        self.assertEqual(
            history,
            [
                {"model": "claude-opus-5.5", "effort": "high"},
                {"model": "gpt-6-luna", "effort": "high"},
            ],
        )
        fallback = Path(self.temp.name) / "copilot-fallback.jsonl"
        fallback.write_text(
            json.dumps(
                {
                    "type": "session.start",
                    "payload": {"selectedModel": "claude-opus-5.5", "reasoningEffort": "high"},
                }
            )
            + "\n"
            + json.dumps({"type": "assistant.message", "data": {"model": "claude-opus-5.5"}})
            + "\n"
            + json.dumps({"type": "assistant.message", "data": {"model": "gpt-6-luna"}})
            + "\n"
        )
        row = {"name": "multi", "brand": "copilot", "session_id": "multi", "role": "reviewer"}
        self.bind(row, "copilot", fallback.read_text())
        models, _, _, current = sessions.parse(fallback, "copilot")
        self.assertEqual({item["model"] for item in models}, {"claude-opus-5.5", "gpt-6-luna"})
        self.assertEqual(current, {"model": "gpt-6-luna", "effort": "high"})
        # Mixed-family sessions can record with full multi-family provenance (requiring two
        # independent reviewer brands), and `ck review` still refuses multi-family reviewers.
        with mock.patch("gate.sessions._session_log", return_value=fallback):
            mixed_payload = provenance.make_payload(["CK-1"])
            self.assertCountEqual(mixed_payload["families"], ["claude", "codex"])
            self.assertEqual(mixed_payload["mapping"]["family"], "multi-family")
            with self.assertRaisesRegex(RuntimeError, "Unknown or multi-family"):
                reviews._reviewer("reviewer")
        # An on-class mixed history is recorded in full, and `ck review` still refuses the family.
        onclass = Path(self.temp.name) / "copilot-onclass.jsonl"
        onclass.write_text(fallback.read_text().replace("gpt-6-luna", "gpt-6.1-sol"))
        row = {"name": "multi2", "brand": "copilot", "session_id": "multi2", "role": "reviewer"}
        self.bind(row, "copilot", onclass.read_text())
        with mock.patch("gate.sessions._session_log", return_value=onclass):
            payload = provenance.make_payload(["CK-1"])
            self.assertEqual(
                {item["model"] for item in payload["models"]},
                {"claude-opus-5.5", "gpt-6.1-sol"},
            )
            self.assertCountEqual(payload["families"], ["claude", "codex"])
            self.assertEqual(payload["mapping"]["family"], "multi-family")
            self.assertEqual(
                (payload["mapping"]["model"], payload["mapping"]["effort"]), ("gpt-6.1-sol", "high")
            )
            self.assertEqual(payload["evidence"]["path"], str(onclass))
            with self.assertRaisesRegex(RuntimeError, "Unknown or multi-family"):
                reviews._reviewer("reviewer")

    def test_c03_codex_missing_log_and_unselected_assistant(self) -> None:
        fixture = Path(self.temp.name) / "codex.jsonl"
        fixture.write_text(
            '{"type":"turn_context","payload":{"model":"gpt-6-luna","effort":"high"}}\n'
        )
        self.assertEqual(
            sessions.history(fixture, "codex")[0], [{"model": "gpt-6-luna", "effort": "high"}]
        )
        unselected = Path(self.temp.name) / "unselected.jsonl"
        unselected.write_text('{"type":"assistant.message","data":{"model":"gpt-6-luna"}}\n')
        with self.assertRaisesRegex(RuntimeError, "Unselected agent model"):
            sessions.history(unselected, "copilot")
        row = {"name": "x", "brand": "codex", "session_id": "missing", "role": "worker"}
        self.bind(row, "codex", "")
        roots = json.loads(__import__("os").environ["CK_SESSION_ROOTS"])
        (Path(roots["codex"]) / "missing.jsonl").unlink()
        with self.assertRaisesRegex(RuntimeError, "missing or ambiguous"):
            sessions.resolve()

    def test_c04_record_payload_allows_owner_shell_and_refuses_unbound_agent(self) -> None:
        # A genuine owner shell (no agent ancestor) records human provenance.
        with (
            mock.patch("gate.provenance.sessions.resolve", return_value={"human": True}),
            mock.patch("gate.provenance.sessions.agent_ancestor", return_value=None),
        ):
            human_payload = provenance.make_payload(["CK-1"])
            self.assertEqual(
                (human_payload["identity"], human_payload["families"], human_payload["role"]),
                ("human", ["human"], "owner"),
            )
            self.assertEqual(load_provenance(human_payload, "human payload")["families"], ["human"])
        # An unbound agent ancestor with no session evidence is still refused.
        with (
            mock.patch("gate.provenance.sessions.resolve", return_value={"human": True}),
            mock.patch("gate.provenance.sessions.agent_ancestor", return_value="claude (pid 9999)"),
        ):
            with self.assertRaisesRegex(RuntimeError, "requires verifiable"):
                provenance.make_payload(["CK-1"])
            with self.assertRaisesRegex(RuntimeError, "requires verifiable"):
                cli.run(
                    self.root, self.hub, ["record", "-m", "raw", "--issue", "CK-1", "source.txt"]
                )
        payload = {"schema": "ck-provenance/1", "issues": ["CK-1"], "identity": "worker"}
        self.assertEqual(provenance.parse_description("ordinary raw patch"), None)
        self.assertEqual(
            reviews.requirements([{"identity": "raw", "family": "unknown"}]), ALL_FAMILIES_TWICE
        )
        self.assertEqual(
            provenance.parse_description(
                provenance.PREFIX
                + provenance.payload_digest(payload)
                + "\n"
                + pointer.canonical(payload).decode()
            ),
            payload,
        )

    def test_c04b_human_record_carries_through_capture_submit_and_coverage(self) -> None:
        from pipeline import clone, fingerprint  # noqa: PLC0415  # test-local import

        (self.root / ".ignore").write_text(".ck-hub\n")
        pijul(self.root, "add", ".ignore")
        pijul(self.root, "record", "-a", "-m", "ignore hub marker")
        checkpoint = self.hub / ".pipeline/checkpoints/base"
        clone(self.root, checkpoint, self.hub)
        accepted = {
            "schema": 2,
            "repo": str(checkpoint),
            "fingerprint": fingerprint(checkpoint),
            "submissions": [],
            "receipt": str(self.hub / ".pipeline/ci/base.json"),
            "previous": None,
        }
        (self.hub / ".pipeline").mkdir(parents=True, exist_ok=True)
        (self.hub / ".pipeline/accepted-v2.json").write_bytes(pointer.canonical(accepted))
        patch_issue = self.issue("owner-patch-issue")
        submit_issue = self.issue("owner-submit-issue")
        report = Path(self.temp.name) / "spec-review.md"
        report.write_text("approved\n")
        claude_reviewer = reviewer_of("claude-rev", "claude-spec-sess", family="claude")
        claude_session = {"evidence": claude_reviewer["evidence"]}
        with mock.patch("gate.reviews._reviewer", return_value=(claude_reviewer, claude_session)):
            for issue_id in (patch_issue, submit_issue):
                self.run_cli(
                    "review",
                    "spec",
                    f"{issue_id}@r1",
                    "--verdict",
                    "approved",
                    "--report",
                    str(report),
                )
        (self.root / "source.txt").write_text("owner edited\n")
        self.run_cli("record", "-m", "owner edit", "--issue", patch_issue, "source.txt")
        sid = self.run_cli("submit", "--issue", submit_issue, "--spec", "owner change").strip()
        queue_path = self.hub / ".pipeline/queue" / f"{sid}.json"
        manifest = load_manifest(json.loads(queue_path.read_bytes()), str(queue_path))
        assert is_manifest_v2(manifest)
        self.assertEqual(
            manifest["authors"],
            [
                {
                    "client": "human",
                    "families": ["human"],
                    "family": "human",
                    "hashes": manifest["hashes"],
                    "identity": "human",
                    "role": "owner",
                    "session": "human",
                }
            ],
        )
        self.assertEqual(
            (manifest["submitter"]["identity"], manifest["submitter"]["family"]),
            ("human", "human"),
        )
        # The issue ID recorded only inside the human patch survives capture reading into the manifest.
        self.assertEqual({row["id"] for row in manifest["issues"]}, {patch_issue, submit_issue})
        derived = reviews.derive(manifest)
        assert derived is not None
        self.assertEqual(derived["authors"], manifest["authors"])
        submitters = [derived["submitter"]] if derived["submitter"] else []
        subject = reviews.subject_for_submission(queue_path, manifest)

        def covered(*receipts: ReviewRow, owner: bool = True) -> bool:
            return reviews.coverage(
                derived["authors"], list(receipts), subject, submitters=submitters, owner=owner
            )

        claude_s1 = row_of(
            subject, reviewer_of("c1", "sess-c1", family="claude", rank="S", effort="medium")
        )
        claude_s2 = row_of(subject, reviewer_of("c2", "sess-c2", family="claude"))
        codex_same = row_of(subject, reviewer_of("x1", "sess-c1", family="codex"))
        codex_s2 = row_of(
            subject, reviewer_of("x2", "sess-x2", family="codex", rank="B", effort="high")
        )
        owner_row: ReviewRow = {
            "schema": "ck-review/1",
            "id": "review-owner",
            "kind": "submission",
            "subject": subject,
            "verdict": "approved",
            "report_sha256": "0" * 64,
            "reviewer": reviews.OWNER,
            "base_examined": None,
            "incremental_over": None,
            "issues": [],
            "recorded": 1,
            "revoked": False,
        }
        # One approval, two from the same brand, and two brands sharing one session all fail.
        self.assertFalse(covered(claude_s1))
        self.assertFalse(covered(claude_s1, claude_s2))
        self.assertFalse(covered(claude_s1, codex_same))
        # Two distinct eligible brands in separate sessions pass (even off-class / non-high effort).
        self.assertTrue(covered(claude_s1, codex_s2))
        self.assertTrue(covered(claude_s1, codex_s2, owner=False))
        # Explicit owner sign-off covers its exact subject, but stays excluded from AI-only single-submission basis.
        self.assertTrue(covered(owner_row, owner=True))
        self.assertFalse(covered(owner_row, owner=False))

    def test_c05_concurrent_issue_ids_are_unique(self) -> None:
        spec = Path(self.temp.name) / "spec.md"
        spec.write_text("spec\n")
        barrier = threading.Barrier(2)
        ids = []
        failures = []

        original = meta._authors

        def create(title: str) -> None:
            try:
                barrier.wait()
                ids.append(self.store.new_issue(title, "task", "P2", spec))
            except Exception as error:  # pragma: no cover - assertion reports concurrent failure
                failures.append(error)

        threads = [
            threading.Thread(target=create, args=(f"worker-{n}",), name=f"worker-{n}")
            for n in range(2)
        ]
        # Patch once in the main thread: overlapping per-thread patches can restore a stale mock.
        with mock.patch(
            "gate.meta._authors",
            side_effect=lambda *a, **k: [self.agent(session=threading.current_thread().name)],
        ):
            for thread in threads:
                thread.start()
            for thread in threads:
                thread.join()
        self.assertIs(meta._authors, original)
        self.assertEqual(failures, [])
        self.assertEqual(len(set(ids)), 2)

    def test_c06_spec_revision_invalidates_but_descriptive_edit_preserves(self) -> None:
        identifier = self.issue("revision")
        before = self.shown(identifier)
        self.store.append_issue_event(identifier, "edit", {"title": "renamed"})
        descriptive = self.shown(identifier)
        self.assertEqual(descriptive["spec_sha256"], before["spec_sha256"])
        source = Path(self.temp.name) / "revised.md"
        source.write_text("new contract\n")
        self.store.append_issue_event(identifier, "spec", {}, source.read_bytes())
        after = self.shown(identifier)
        self.assertEqual(after["revision"], "r2")
        self.assertNotEqual(after["spec_sha256"], before["spec_sha256"])
        self.assertNotEqual(reviews.subject_for_spec(after), reviews.subject_for_spec(before))

    def test_c07_dirty_metadata_requires_recovery_and_event_edits_are_detected(self) -> None:
        self.store.write(
            self.store.repo / "events/e.json", pointer.canonical({"kind": "test"}), "test"
        )
        event = self.store.repo / "events/e.json"
        event.write_text('{"kind":"edited"}\n')
        with self.assertRaisesRegex(RuntimeError, "dirty"):
            self.store.events()
        self.store.recover()
        self.assertEqual(self.store.events()[0]["kind"], "edited")

    def test_c08_author_families_require_opposite_and_both_when_mixed(self) -> None:
        self.assertEqual(
            reviews.requirements([person("a", "s", "claude")]),
            reviews.Requirement(frozenset({"codex", "gemini"}), 1),
        )
        self.assertEqual(
            reviews.requirements([person("a", "s", "codex")]),
            reviews.Requirement(frozenset({"claude", "gemini"}), 1),
        )
        self.assertEqual(
            reviews.requirements([person("a", "s", "gemini")]),
            reviews.Requirement(frozenset({"claude", "codex"}), 1),
        )
        mixed: Author = {"identity": "a", "family": "unknown", "families": ["claude", "codex"]}
        for author in [
            mixed,
            person("a", "s", "unknown"),
            person("a", "s", "human"),
            mixed,
        ]:
            self.assertEqual(reviews.requirements([author]), ALL_FAMILIES_TWICE)

    def test_c09_author_and_wrong_reviewer_provenance_are_refused(self) -> None:
        author = person("same", "s1", "codex")
        self.assertFalse(reviews.independent({"identity": "same", "session": "s2"}, [author]))
        self.assertFalse(reviews.independent({"identity": "other", "session": "s1"}, [author]))
        subject = subject_of("S")
        # Cross-brand independent reviewers of any class/effort cover; multi-family/same-brand/wrong-role do not.
        for reviewer in [
            reviewer_of("r", "r1", rank="B"),
            reviewer_of("r", "r1", effort="medium"),
        ]:
            self.assertTrue(reviews.coverage([author], [row_of(subject, reviewer)], subject))
        wrong_role = reviewer_of("r", "r1")
        wrong_role["role"] = "worker"
        for reviewer in [
            reviewer_of("r", "r1", family="multi-family"),
            reviewer_of("r", "r1", family="codex"),
            wrong_role,
        ]:
            self.assertFalse(reviews.coverage([author], [row_of(subject, reviewer)], subject))

    def test_c10_coverage_is_exact_and_incremental_requires_covered_subset(self) -> None:
        author = person("a", "a1", "codex")
        reviewer = reviewer_of("r", "r1")
        parent = subject_of("P")
        child = subject_of("S")
        receipts = [
            row_of(parent, reviewer),
            row_of(child, reviewer_of("r", "r2"), incremental_over="P"),
        ]
        manifests: dict[str, ManifestInfo] = {
            "P": {"subject": parent, "hashes": ["p1"], "authors": [author]},
            "S": {"subject": child, "hashes": ["p1", "s1"], "authors": [author]},
        }
        self.assertTrue(reviews.coverage([author], receipts, child, manifests))
        self.assertFalse(reviews.coverage([author], receipts, subject_of("subset"), manifests))
        manifests["S"]["hashes"] = ["s1"]
        self.assertFalse(reviews.coverage([author], receipts, child, manifests))

    def test_c11_revoked_stale_and_dead_submissions_are_ineligible(self) -> None:
        manifest = legacy("S", ["p1"])
        subject = subject_of("S")
        good = row_of(subject, reviewer_of("r", "r1"))
        author = [person("a", "a1", "codex")]
        self.assertTrue(reviews.coverage(author, [good], subject))
        self.assertFalse(reviews.coverage(author, [{**good, "revoked": True}], subject))
        self.assertFalse(
            reviews.coverage(author, [{**good, "subject": subject_of("edited")}], subject)
        )
        withdrawn: MetaEvent = {"kind": "withdrawn", "submission": "S"}
        superseded: MetaEvent = {"kind": "supersession", "submission": "S"}
        self.assertFalse(reviews.live(manifest, [withdrawn], set()))
        self.assertFalse(reviews.live(manifest, [superseded], set()))

    def test_c12_superseded_changes_request_does_not_block_but_live_sibling_does(self) -> None:
        predecessor = legacy("P", ["h"])
        successor = legacy("S", ["h", "n"])
        receipt = row_of(subject_of("P"), reviewer_of("r", "r1"), verdict="changes-requested")
        self.assertFalse(
            reviews.blocking(successor, [predecessor, successor], [receipt], set(), {"P"})
        )
        self.assertTrue(
            reviews.blocking(
                successor,
                [successor, legacy("T", ["h"])],
                [{**receipt, "subject": subject_of("T")}],
                set(),
                set(),
            )
        )
        self.assertFalse(
            reviews.blocking(successor, [successor, legacy("T", ["z"])], [], set(), set())
        )

    def test_c13_docs_path_classification_rejects_executable_markdown(self) -> None:
        for path in ("README.md", "docs/guide.md"):
            self.assertTrue(doc_path(path))
        for path in ("skills/example/SKILL.md", "AGENTS.md", "tests/fixture.md"):
            self.assertFalse(doc_path(path))

    # ---- model-switch readiness (spec cases 1-9) ----

    OPUS, SONNET = ("claude-opus-5-5", "high"), ("claude-sonnet-5-5", "high")
    OPUS_MEDIUM = ("claude-opus-5-5", "medium")
    SONNET_ENTRY: ClassVar[dict[str, object]] = {
        "model": "claude-sonnet-5-5",
        "effort": "high",
        "events": 2,
    }

    @staticmethod
    def claude_log(*pairs: tuple[str, str]) -> str:
        return "".join(
            json.dumps({"type": "assistant", "message": {"model": model}, "effort": effort}) + "\n"
            for model, effort in pairs
        )

    @staticmethod
    def codex_log(*contexts: Mapping[str, str]) -> str:
        return "".join(
            json.dumps({"type": "turn_context", "payload": context}) + "\n" for context in contexts
        )

    @staticmethod
    def copilot_log(*events: Mapping[str, object]) -> str:
        return "".join(json.dumps(event) + "\n" for event in events)

    @staticmethod
    def selection(model: str, effort: str = "high") -> dict[str, object]:
        return {
            "type": "session.start",
            "data": {"selectedModel": model, "reasoningEffort": effort},
        }

    @staticmethod
    def change(model: str, effort: str | None = None) -> dict[str, object]:
        data = {"newModel": model}
        if effort:
            data["reasoningEffort"] = effort
        return {"type": "session.model_change", "data": data}

    @staticmethod
    def spoke(model: str | None = None, kind: str = "assistant.message") -> dict[str, object]:
        return {"type": kind, "data": {"model": model} if model else {}}

    def bound(self, client: str, role: str, content: str, name: str = "native") -> Path:
        row = {"name": f"{name}-identity", "brand": client, "session_id": name, "role": role}
        self.bind(row, client, content)
        return Path(json.loads(os.environ["CK_SESSION_ROOTS"])[client]) / f"{name}.jsonl"

    def readiness_of(
        self, client: str, role: str, content: str
    ) -> tuple[RoleMapping, ModelUse | None]:
        log = Path(self.temp.name) / f"{client}-readiness.jsonl"
        log.write_text(content)
        models, _, _, current = sessions.parse(log, client)
        return classes.readiness(role, client, models, current), current

    def author_events(self, number: str) -> dict[str, IssueEvent]:
        root = self.store.repo / "issues" / number
        return {
            path.name.split("-", 1)[1]: load_issue_event(json.loads(path.read_bytes()), str(path))
            for path in sorted(root.glob("[0-9]*-*.json"))
        }

    def test_m01_observed_case_is_ready_and_keeps_the_whole_history(self) -> None:
        content = self.claude_log(self.SONNET, self.SONNET, self.OPUS)
        self.bound("claude", "manager", content)
        report = json.loads(self.run_cli("session", "--role", "manager"))
        self.assertNotIn("error", report)
        self.assertEqual(report["current"], {"model": "claude-opus-5-5", "effort": "high"})
        self.assertEqual(
            report["mapping"],
            {
                "class": "A",
                "family": "claude",
                "model": "claude-opus-5-5",
                "effort": "high",
                "off_class": [self.SONNET_ENTRY],
            },
        )
        payload = provenance.make_payload(["CK-1"])
        self.assertEqual(
            payload["models"],
            [
                {"model": "claude-sonnet-5-5", "effort": "high", "turns": 2},
                {"model": "claude-opus-5-5", "effort": "high", "turns": 1},
            ],
        )
        self.assertEqual(payload["mapping"]["off_class"], [self.SONNET_ENTRY])
        self.assertEqual(payload["families"], ["claude"])
        verified = classes.verify("manager", "claude", sessions.expand_history(payload["models"]))
        self.assertEqual((verified["class"], verified["family"]), ("A", "claude"))

    def test_ck143_long_histories_store_as_runs_and_digest_the_stored_form(self) -> None:
        def model_use(model: str, effort: str) -> ModelUse:
            return {"model": model, "effort": effort}

        history: list[ModelUse] = (
            [model_use("model-a", "high") for _ in range(4_000)]
            + [model_use("model-b", "medium") for _ in range(3_500)]
            + [model_use("model-a", "high") for _ in range(2_500)]
        )
        runs = sessions.compress_history(history)
        self.assertEqual(
            runs,
            [
                {"model": "model-a", "effort": "high", "turns": 4_000},
                {"model": "model-b", "effort": "medium", "turns": 3_500},
                {"model": "model-a", "effort": "high", "turns": 2_500},
            ],
        )
        self.assertEqual(sessions.expand_history(runs), history)

        same = {"model": "gpt-6.1-sol", "effort": "high"}
        session = {
            "identity": "bound-worker",
            "client": "codex",
            "session": "long-session",
            "role": "worker",
            "models": [same] * 500_000,
            "current": same,
            "families": ["codex"],
            "evidence": {"path": "/session.jsonl", "offset": 1, "sha256": "0" * 64},
        }
        mapping = {
            "class": "B",
            "family": "codex",
            "model": "gpt-6.1-sol",
            "effort": "high",
            "families": ["codex"],
        }
        with (
            mock.patch("gate.provenance.sessions.resolve", return_value=session),
            mock.patch("gate.provenance.classes.readiness", return_value=mapping),
        ):
            payload = provenance.make_payload(["CK-143"])
        models_text = json.dumps(payload["models"], separators=(",", ":"))
        self.assertLess(len(models_text.encode()), 4_000)
        self.assertEqual(payload["models"], [{**same, "turns": 500_000}])
        description = (
            provenance.PREFIX
            + provenance.payload_digest(payload)
            + "\n"
            + pointer.canonical(payload).decode()
        )
        self.assertEqual(provenance.parse_description(description), payload)

    def test_ck143_old_and_run_shapes_validate_with_the_same_author_coverage(self) -> None:
        old = {
            "schema": "ck-provenance/1",
            "identity": "worker",
            "client": "claude",
            "session": "s-1",
            "families": ["claude"],
            "models": [
                {"model": "claude-sonnet-5-5", "effort": "high"},
                {"model": "claude-sonnet-5-5", "effort": "high"},
            ],
        }
        compact = {
            **old,
            "models": [{"model": "claude-sonnet-5-5", "effort": "high", "turns": 2}],
        }
        old_loaded = load_provenance(old, "old payload")
        compact_loaded = load_provenance(compact, "compact payload")
        self.assertEqual(
            sessions.expand_history(old_loaded["models"]),
            sessions.expand_history(compact_loaded["models"]),
        )
        self.assertEqual(
            provenance.authors({"PATCH": old_loaded}),
            provenance.authors({"PATCH": compact_loaded}),
        )
        self.assertEqual(
            load_author(
                {"identity": "worker", "family": "claude", "models": old["models"]}, "old author"
            )["models"],
            old["models"],
        )
        self.assertEqual(
            load_author(
                {"identity": "worker", "family": "claude", "models": compact["models"]},
                "compact author",
            )["models"],
            compact["models"],
        )

    def test_ck143_model_run_turns_must_be_positive_non_boolean_integers(self) -> None:
        base = {
            "schema": "ck-provenance/1",
            "identity": "worker",
            "client": "claude",
            "session": "s-1",
            "families": ["claude"],
        }
        for invalid in (0, -1):
            with self.subTest(turns=invalid), self.assertRaisesRegex(RecordError, "at least 1"):
                load_provenance(
                    {**base, "models": [{"model": "m", "effort": "high", "turns": invalid}]},
                    "payload",
                )
        invalid_values: list[object] = [True, 1.5, "2"]
        for invalid_non_integer in invalid_values:
            with (
                self.subTest(turns=invalid_non_integer),
                self.assertRaisesRegex(RecordError, "integer"),
            ):
                load_provenance(
                    {
                        **base,
                        "models": [{"model": "m", "effort": "high", "turns": invalid_non_integer}],
                    },
                    "payload",
                )

    def test_m02_reconciled_author_evidence_survives_storage(self) -> None:
        content = self.claude_log(self.SONNET, self.SONNET, self.OPUS)
        log = self.bound("claude", "manager", content)
        raw = log.read_bytes()
        expected = {
            "off_class": [self.SONNET_ENTRY],
            "models": [
                {"model": "claude-sonnet-5-5", "effort": "high", "turns": 2},
                {"model": "claude-opus-5-5", "effort": "high", "turns": 1},
            ],
            "evidence": {
                "path": str(log),
                "offset": len(raw),
                "sha256": hashlib.sha256(raw).hexdigest(),
            },
        }
        spec = self.spec_file()
        number = self.run_cli(
            "issue", "new", "--title", "t", "--type", "task", "--spec", str(spec)
        ).strip()
        self.run_cli("issue", "spec", number, "--file", str(spec))
        events = self.author_events(number)
        for name in ("created.json", "spec.json"):
            with self.subTest(name):
                (author,) = events[name]["authors"]
                self.assertEqual(author["families"], ["claude"])
                self.assertEqual({k: dict(author)[k] for k in expected}, expected)
        self.assertEqual(self.shown(number)["spec_authors"][0]["off_class"], [self.SONNET_ENTRY])

        # RC-2: the submitting session is recorded as `submitter` (with its reconciled evidence);
        # the manifest's authors come from the patches, here one raw patch: unknown.
        manifest = self.submitted(number)
        submitter = manifest["submitter"]
        self.assertEqual(submitter["families"], ["claude"])
        self.assertEqual({k: dict(submitter)[k] for k in expected}, expected)
        self.assertEqual([a["family"] for a in manifest["authors"]], ["unknown"])

        self.bound("claude", "manager", self.claude_log(self.OPUS), name="strict")
        strict = meta._authors()[0]
        self.assertEqual(
            strict,
            {
                "identity": "strict-identity",
                "client": "claude",
                "session": "strict",
                "role": "manager",
                "family": "claude",
                "families": ["claude"],
            },
        )
        number = self.run_cli(
            "issue", "new", "--title", "t", "--type", "task", "--spec", str(spec)
        ).strip()
        stored = self.author_events(number)["created.json"]["authors"][0]
        self.assertEqual(stored, strict)
        self.assertEqual(self.submitted(number)["submitter"], strict)

    def submitted(self, number: str) -> ManifestV2:
        """Run the real `ck submit` author path; only the Pijul closure replay is replaced."""
        args = ["submit", "--issue", number, "--spec", "x"]
        pointer_path = Path(self.temp.name) / "pointer.json"
        state = {
            "fingerprint": {"hashes": [], "files": {}},
            "_pointer_path": str(pointer_path),
            "submissions": [],
        }
        pointer_path.write_text("{}")
        with (
            mock.patch.object(meta, "ready", return_value=True),
            mock.patch("pipeline.clean"),
            mock.patch("pipeline.hashes", return_value={"h1"}),
            mock.patch("pipeline.clone"),
            mock.patch("pipeline.fingerprint", return_value={"hashes": [], "files": {}}),
            mock.patch("gate.pointer.read_pointer", return_value=state),
            mock.patch("gate.docsqueue.outstanding_hashes", return_value=set()),
            mock.patch("gate.docsqueue._queue", return_value=None),
            mock.patch("gate.cli._closure_files", return_value=["a.txt"]),
            mock.patch("gate.provenance.from_capture", return_value={"h1": None}),
            mock.patch("gate.batch.Manager.manifests", return_value=[]),
        ):
            identifier = self.run_cli(*args).strip()
        queued = self.hub / ".pipeline/queue" / f"{identifier}.json"
        manifest = load_manifest(json.loads(queued.read_bytes()), str(queued))
        assert is_manifest_v2(manifest)
        return manifest

    def test_m03_switching_records_actual_class_and_unresolved_still_fails(self) -> None:
        opus_copilot, sonnet_copilot = "claude-opus-5.5", "claude-sonnet-5.5"
        astra, luna = "gpt-6-astra", "gpt-6-luna"
        switched_cls, _ = self.readiness_of(
            "claude", "manager", self.claude_log(self.OPUS, self.SONNET)
        )
        self.assertEqual((switched_cls["class"], switched_cls["family"]), ("B", "claude"))
        switched_eff, _ = self.readiness_of(
            "claude", "manager", self.claude_log(self.OPUS, self.OPUS_MEDIUM)
        )
        self.assertEqual((switched_eff["class"], switched_eff["effort"]), ("A", "medium"))

        away = self.copilot_log(
            self.selection(opus_copilot), self.spoke(opus_copilot), self.change(sonnet_copilot)
        )
        log = Path(self.temp.name) / "away.jsonl"
        for name, events in (
            ("sonnet", away),
            (
                "effort",
                self.copilot_log(
                    self.selection(opus_copilot),
                    self.spoke(opus_copilot),
                    self.change(opus_copilot, "medium"),
                ),
            ),
            (
                "back-without-confirmation",
                self.copilot_log(
                    self.selection(sonnet_copilot),
                    self.spoke(sonnet_copilot),
                    self.change(opus_copilot),
                ),
            ),
        ):
            with self.subTest(name):
                log.write_text(events)
                models, _, _, current = sessions.parse(log, "copilot")
                self.assertIsNone(current)
                with self.assertRaisesRegex(RuntimeError, "unresolved"):
                    classes.readiness("manager", "copilot", models, current)
        confirmed, current = self.readiness_of(
            "copilot",
            "manager",
            self.copilot_log(
                self.selection(sonnet_copilot),
                self.spoke(sonnet_copilot),
                self.change(opus_copilot),
                self.spoke(kind="tool.execution_start"),
            ),
        )
        self.assertEqual(current, {"model": opus_copilot, "effort": "high"})
        self.assertEqual(
            confirmed["off_class"], [{"model": "claude-sonnet-5-5", "effort": "high", "events": 1}]
        )

        with self.assertRaisesRegex(RuntimeError, "unresolved"):
            self.readiness_of(
                "codex",
                "manager",
                self.codex_log({"model": astra, "effort": "high"}, {"model": astra}),
            )
        recovered, _ = self.readiness_of(
            "codex",
            "manager",
            self.codex_log(
                {"model": luna, "effort": "high"}, {"model": "gpt-6.1-sol", "effort": "high"}
            ),
        )
        self.assertEqual(recovered["off_class"], [{"model": luna, "effort": "high", "events": 1}])
        codex_med, _ = self.readiness_of(
            "codex",
            "manager",
            self.codex_log(
                {"model": astra, "effort": "high"}, {"model": astra, "effort": "medium"}
            ),
        )
        self.assertEqual((codex_med["class"], codex_med["effort"]), ("S", "medium"))

    def test_m04_effort_reconciliation_for_a_manager(self) -> None:
        result, _ = self.readiness_of(
            "claude", "manager", self.claude_log(self.OPUS_MEDIUM, self.OPUS)
        )
        self.assertEqual(
            result["off_class"], [{"model": "claude-opus-5-5", "effort": "medium", "events": 1}]
        )

    def test_m05_same_family_changes_for_a_worker(self) -> None:
        result, _ = self.readiness_of("claude", "worker", self.claude_log(self.OPUS))
        self.assertEqual(result["class"], "A")
        self.assertNotIn("off_class", result)
        result, _ = self.readiness_of(
            "claude", "worker", self.claude_log(self.SONNET, self.OPUS, self.SONNET)
        )
        self.assertEqual(result["class"], "B")
        self.assertEqual(result["off_class"], [self.SONNET_ENTRY])

    def test_review_receipt_uses_the_class_for_its_subject(self) -> None:
        issue = self.shown(self.issue())
        report = self.spec_file("review-report")
        for pair, actual_class, off_class_kind in (
            (self.OPUS_H, "A", "spec"),
            (self.FABLE_H, "S", "submission"),
        ):
            self.bound("claude", "reviewer", self.claude_log(pair), name=f"review-{actual_class}")
            cases: tuple[tuple[reviews.ReviewKind, Subject], ...] = (
                ("spec", reviews.subject_for_spec(issue)),
                ("submission", subject_of("S")),
            )
            for kind, subject in cases:
                with self.subTest(actual_class=actual_class, kind=kind):
                    rid = reviews.write_review(
                        self.store, kind, subject, "approved", report, authors=issue["spec_authors"]
                    )
                    reviewer = next(
                        row["reviewer"]
                        for row in reviews.receipt_rows(self.store)
                        if row["id"] == rid
                    )
                    self.assertEqual(reviewer.get("class"), actual_class)
                    self.assertEqual(reviewer["role"], "reviewer")
                    if kind == off_class_kind:
                        self.assertEqual(
                            reviewer.get("off_class"),
                            [{"model": pair[0], "effort": "high", "events": 1}],
                        )
                    else:
                        self.assertNotIn("off_class", reviewer)

    def test_m06_reviews_accept_any_known_class_and_refuse_unresolved_current(self) -> None:
        self.bound("claude", "reviewer", self.claude_log(self.SONNET, self.OPUS))
        reconciled_id, _ = reviews._reviewer("reviewer")
        self.assertEqual((reconciled_id["class"], reconciled_id["family"]), ("A", "claude"))
        self.bound("claude", "reviewer", self.claude_log(self.OPUS), name="strict")
        identity, _ = reviews._reviewer("reviewer")
        self.assertEqual((identity["class"], identity["family"]), ("A", "claude"))
        report = json.loads(self.run_cli("session", "--role", "reviewer"))
        self.assertNotIn("off_class", report["mapping"])
        self.assertNotIn("error", report)
        self.bound(
            "codex",
            "reviewer",
            self.codex_log({"model": "gpt-6.1-sol", "effort": "high"}, {"model": "gpt-6.1-sol"}),
            name="trailing",
        )
        with self.assertRaisesRegex(RuntimeError, "unresolved"):
            reviews._reviewer("reviewer")

    def test_m07_mixed_and_unknown_histories_keep_their_mapping(self) -> None:
        opus, luna = "claude-opus-5.5", "gpt-6-luna"
        confirmed = self.copilot_log(
            self.selection(opus), self.spoke(opus), self.change(luna), self.spoke(luna)
        )
        log = self.bound("copilot", "reviewer", confirmed)
        models, _, _, current = sessions.parse(log, "copilot")
        self.assertEqual(current, {"model": luna, "effort": "high"})
        # Mixed history records actual Class B current, keeps multi-family, and cannot review.
        mixed_mapping = classes.readiness("reviewer", "copilot", models, current)
        self.assertEqual((mixed_mapping["class"], mixed_mapping["family"]), ("B", "multi-family"))
        mixed_payload = provenance.make_payload(["CK-1"])
        self.assertCountEqual(mixed_payload["families"], ["claude", "codex"])
        with self.assertRaisesRegex(RuntimeError, "Unknown or multi-family"):
            reviews._reviewer("reviewer")

        sol = "gpt-6.1-sol"
        on_class = self.copilot_log(
            self.selection(opus), self.spoke(opus), self.change(sol), self.spoke(sol)
        )
        log = self.bound("copilot", "reviewer", on_class, name="onclass")
        models, _, _, current = sessions.parse(log, "copilot")
        mapping = classes.readiness("reviewer", "copilot", models, current)
        verified = classes.verify("reviewer", "copilot", models)
        # The history classification is exactly verify's; the rest is the current expectation.
        self.assertEqual({k: dict(mapping)[k] for k in verified}, verified)
        self.assertEqual(
            (mapping["model"], mapping["effort"], mapping["current_family"]),
            (sol, "high", "codex"),
        )
        self.assertEqual(
            mapping["off_class"],
            [{"model": "claude-opus-5-5", "effort": "high", "events": 1, "family": "claude"}],
        )
        payload = provenance.make_payload(["CK-1"])
        self.assertCountEqual(payload["families"], ["claude", "codex"])
        with self.assertRaisesRegex(RuntimeError, "Unknown or multi-family"):
            reviews._reviewer("reviewer")

        unconfirmed = self.copilot_log(
            self.selection(opus), self.spoke(opus), self.spoke(luna), self.change(opus)
        )
        self.bound("copilot", "reviewer", unconfirmed)
        with self.assertRaisesRegex(RuntimeError, "unresolved"):
            provenance.make_payload(["CK-1"])
        with self.assertRaisesRegex(RuntimeError, "unresolved"):
            reviews._reviewer("reviewer")

        # PF-12: an author whose current model is unknown is refused.
        self.bound("codex", "worker", self.codex_log({"model": "mystery-9", "effort": "high"}))
        with self.assertRaisesRegex(RuntimeError, "current model family is unresolved"):
            meta._authors()
        self.bound(
            "codex",
            "worker",
            self.codex_log(
                {"model": "mystery-9", "effort": "high"}, {"model": luna, "effort": "high"}
            ),
            name="unknown-then-known",
        )
        (author,) = meta._authors()
        self.assertEqual(
            (author["family"], author["families"]), ("multi-family", ["codex", "unknown"])
        )
        self.assertEqual(reviews.requirements([author]), ALL_FAMILIES_TWICE)

    def test_m08_strict_sessions_are_unchanged(self) -> None:
        fixtures = Path(__file__).parent / "fixtures/sessions"
        cases = [(fixtures / "codex.jsonl", "codex", "worker")]
        claude = Path(self.temp.name) / "claude.jsonl"
        claude.write_text(self.claude_log(self.SONNET))
        cases.append((claude, "claude", "worker"))
        for path, client, role in cases:
            with self.subTest(client):
                models, offset, digest, current = sessions.parse(path, client)
                self.assertEqual(sessions.history(path, client), (models, offset, digest))
                self.assertIsNotNone(current)
                self.assertEqual(
                    classes.readiness(role, client, models, current),
                    classes.verify(role, client, models),
                )
        # The current Luna model is Class B. Both pairs differ from the worker's Class A
        # Codex pair because readiness compares this mixed history against the current family.
        copilot = fixtures / "copilot.jsonl"
        models, offset, digest, current = sessions.parse(copilot, "copilot")
        self.assertEqual(sessions.history(copilot, "copilot"), (models, offset, digest))
        self.assertEqual(current, {"model": "gpt-6-luna", "effort": "high"})
        mapping = classes.readiness("worker", "copilot", models, current)
        verified = classes.verify("worker", "copilot", models)
        self.assertEqual({key: dict(mapping)[key] for key in verified}, verified)
        self.assertEqual(
            (mapping["model"], mapping["effort"], mapping["current_family"]),
            ("gpt-6-luna", "high", "codex"),
        )
        self.assertEqual(
            mapping["off_class"],
            [
                {"model": "claude-opus-5-5", "effort": "high", "events": 1, "family": "claude"},
                {"model": "gpt-6-luna", "effort": "high", "events": 1, "family": "codex"},
            ],
        )
        old_author: Author = {
            "identity": "a",
            "client": "claude",
            "session": "s",
            "role": "manager",
            "family": "claude",
            "families": ["claude"],
        }
        subject = subject_of("S")
        self.assertTrue(
            reviews.coverage(
                [old_author], [row_of(subject, reviewer_of("r", "r1", family="codex"))], subject
            )
        )
        old_payload = {"schema": "ck-provenance/1", "issues": ["CK-1"], "mapping": {"class": "S"}}
        self.assertEqual(
            provenance.parse_description(
                provenance.PREFIX
                + provenance.payload_digest(old_payload)
                + "\n"
                + pointer.canonical(old_payload).decode()
            ),
            old_payload,
        )

    def test_m09_bound_role_contradiction_is_still_refused(self) -> None:
        number = self.issue()
        self.bound("claude", "manager", self.claude_log(self.SONNET, self.OPUS))
        spec = self.spec_file()
        for argv in (
            ["issue", "new", "--title", "t", "--type", "task", "--spec", str(spec)],
            ["issue", "close", number, "--reason", "wontfix"],
            ["record", "-m", "x", "--issue", "CK-1"],
            ["review", "spec", f"{number}@r1", "--verdict", "approved", "--report", str(spec)],
        ):
            with (
                self.subTest(argv[:2]),
                self.assertRaisesRegex(RuntimeError, "contradicts"),
            ):
                self.run_cli(*argv, "--role", "worker")
        ready = {"id": "CK-1", "revision": "r1", "spec_sha256": "0"}
        with (
            mock.patch.object(meta.Store, "show", return_value=ready),
            mock.patch.object(meta, "ready", return_value=True),
            mock.patch("pipeline.clean") as clean,
            self.assertRaisesRegex(RuntimeError, "contradicts"),
        ):
            self.run_cli("submit", "--issue", "CK-1", "--spec", "x", "--role", "worker")
        clean.assert_not_called()

    # ---- current-class readiness for mixed and unknown histories (PF-12, CK-9 tests 1-7) ----

    MASTER = """schema_version = 1

[classes.S]
claude = { model = "claude-fable-5-2", effort = "high" }
codex = { model = "gpt-6-astra", effort = "high" }
gemini = { model = "gemini-4-neon", effort = "high" }

[classes.A]
claude = { model = "claude-opus-5-5", effort = "high" }
codex = { model = "gpt-6.1-sol", effort = "high" }
gemini = { model = "gemini-4-carbon", effort = "high" }

[classes.B]
claude = { model = "claude-sonnet-5-5", effort = "high" }
codex = { model = "gpt-6-luna", effort = "high" }
gemini = { model = "gemini-4-hydrogen", effort = "high" }

[clients.copilot.model_aliases]
"claude-opus-5-5" = "claude-opus-5.5"
"claude-sonnet-5-5" = "claude-sonnet-5.5"
"""
    COPILOT_SPELLING: ClassVar[dict[str, str]] = {
        "claude-opus-5-5": "claude-opus-5.5",
        "claude-sonnet-5-5": "claude-sonnet-5.5",
    }

    def fixture_master(self) -> str:
        path = Path(self.temp.name) / "model-classes.toml"
        path.write_text(self.MASTER)
        patcher = mock.patch.dict(os.environ, {"CK_MODEL_CLASSES": str(path)})
        patcher.start()
        self.addCleanup(patcher.stop)
        return hashlib.sha256(path.read_bytes()).hexdigest()

    def client_log(self, client: str, *pairs: tuple[str, str]) -> str:
        """Fixture log bytes for `client` whose last pair is the current selection."""
        if client == "claude":
            return self.claude_log(*pairs)
        if client == "codex":
            return self.codex_log(*({"model": model, "effort": effort} for model, effort in pairs))
        events: list[dict[str, object]] = []
        for index, (model, effort) in enumerate(pairs):
            name = self.COPILOT_SPELLING.get(model, model)
            events.append(self.selection(name, effort) if index == 0 else self.change(name, effort))
            events.append(self.spoke(name))
        return self.copilot_log(*events)

    FABLE_H, OPUS_H, SONNET_H = (
        ("claude-fable-5-2", "high"),
        ("claude-opus-5-5", "high"),
        ("claude-sonnet-5-5", "high"),
    )
    ASTRA, LUNA, SOL = ("gpt-6-astra", "high"), ("gpt-6-luna", "high"), ("gpt-6.1-sol", "high")

    def test_h01_mixed_history_with_an_off_class_current_records_actual_class(self) -> None:
        self.fixture_master()
        for label, role, pairs, expected_class in (
            ("low effort", "manager", (self.OPUS_H, ("gpt-6-astra", "low")), "S"),
            ("Class B model on a manager", "manager", (self.OPUS_H, self.LUNA), "B"),
            ("low effort worker", "worker", (self.SONNET_H, ("gpt-6-luna", "low")), "B"),
            ("Class S model on a worker", "worker", (self.SONNET_H, self.ASTRA), "S"),
        ):
            with self.subTest(label):
                content = self.client_log("copilot", *pairs)
                log = Path(self.temp.name) / "mixed.jsonl"
                log.write_text(content)
                models, _, _, current = sessions.parse(log, "copilot")
                mapping = classes.readiness(role, "copilot", models, current)
                self.assertEqual(
                    (mapping["class"], mapping["family"], mapping["effort"]),
                    (expected_class, "multi-family", pairs[-1][1]),
                )

    def test_manager_class_a_is_accepted_for_both_families(self) -> None:
        self.fixture_master()
        for client, selected, family in (
            ("claude", self.OPUS_H, "claude"),
            ("codex", self.SOL, "codex"),
        ):
            with self.subTest(family=family):
                mapping, current = self.readiness_of(
                    client, "manager", self.client_log(client, selected)
                )
                self.assertEqual(current, {"model": selected[0], "effort": "high"})
                self.assertEqual((mapping["class"], mapping["family"]), ("A", family))

    def test_manager_class_s_is_accepted_and_records_class_s_for_both_families(self) -> None:
        self.fixture_master()
        for client, selected, family in (
            ("claude", self.FABLE_H, "claude"),
            ("codex", self.ASTRA, "codex"),
        ):
            with self.subTest(client=client):
                mapping, _ = self.readiness_of(client, "manager", self.client_log(client, selected))
                self.assertEqual((mapping["class"], mapping["family"]), ("S", family))

    def test_manager_can_switch_from_class_s_to_class_a_and_keeps_off_class_history(self) -> None:
        self.fixture_master()
        mapping, current = self.readiness_of(
            "claude", "manager", self.client_log("claude", self.FABLE_H, self.OPUS_H)
        )
        self.assertEqual(current, {"model": "claude-opus-5-5", "effort": "high"})
        self.assertEqual(mapping["class"], "A")
        self.assertEqual(
            mapping["off_class"],
            [{"model": "claude-fable-5-2", "effort": "high", "events": 1}],
        )

    def test_role_policy_keeps_management_a_and_design_s(self) -> None:
        root = Path(__file__).resolve().parents[1]
        policy = (root / "skills/AGENT-POLICY.md").read_text()
        self.assertIn("| Management | A | Claude | high |", policy)
        self.assertIn("| Design | S | Claude | high |", policy)
        self.assertIn("| Issue spec authorship | S | Claude | high |", policy)
        self.assertIn("| Implementation | A | Claude | high |", policy)
        self.assertRegex(policy, r"\| Issue spec review \| A \| [^|\n]+ \| high \|")
        self.assertRegex(policy, r"\| Code and integration review \| B \| [^|\n]+ \| high \|")
        normalized_policy = " ".join(policy.split()).lower()
        self.assertIn(
            "design and issue spec authorship, including each revision of a spec, are class s "
            "work for a designer session",
            normalized_policy,
        )
        self.assertIn(
            "the manager routes every new issue spec to a class s session, a bug fix or a tidy-up "
            "included, and writes none itself",
            normalized_policy,
        )
        self.assertIn(
            "the manager dispatches each code and integration review to a class b reviewer session "
            "in an existing tab",
            normalized_policy,
        )
        self.assertNotIn("until class b code review works for all three brands", normalized_policy)

    def test_h02_mixed_history_with_an_on_class_current_is_accepted_with_a_full_mapping(
        self,
    ) -> None:
        master_sha = self.fixture_master()
        content = self.client_log("copilot", self.OPUS_H, self.LUNA, self.ASTRA, self.SOL)
        mapping, current = self.readiness_of("copilot", "manager", content)
        self.assertEqual(current, {"model": "gpt-6.1-sol", "effort": "high"})
        self.assertEqual(
            mapping,
            {
                "class": "A",
                "family": "multi-family",
                "families": ["claude", "codex"],
                "current_family": "codex",
                "model": "gpt-6.1-sol",
                "effort": "high",
                "master_sha256": master_sha,
                "off_class": [
                    {"model": "claude-opus-5-5", "effort": "high", "events": 1, "family": "claude"},
                    {"model": "gpt-6-astra", "effort": "high", "events": 1, "family": "codex"},
                    {"model": "gpt-6-luna", "effort": "high", "events": 1, "family": "codex"},
                ],
            },
        )

    def test_h03_unknown_model_in_history_then_an_on_class_current(self) -> None:
        self.fixture_master()
        mystery = ("mystery-9", "high")
        mapping, _ = self.readiness_of(
            "codex", "manager", self.client_log("codex", mystery, self.SOL)
        )
        # Today's exact classification, kept: multi-family with both history families.
        self.assertEqual(
            (mapping["family"], mapping["families"]), ("multi-family", ["codex", "unknown"])
        )
        self.assertEqual(mapping["current_family"], "codex")
        self.assertEqual(
            (mapping["class"], mapping["model"], mapping["effort"]), ("A", "gpt-6.1-sol", "high")
        )
        self.assertEqual(
            mapping["off_class"],
            [{"model": "mystery-9", "effort": "high", "events": 1, "family": "unknown"}],
        )
        log = Path(self.temp.name) / "unknown-history.jsonl"
        log.write_text(self.client_log("codex", mystery, self.SOL))
        models, _, _, _ = sessions.parse(log, "codex")
        verified = classes.verify("manager", "codex", models)
        self.assertEqual({k: dict(mapping)[k] for k in verified}, verified)
        # Coverage still needs both reviewer families.
        author: Author = {
            "identity": "a",
            "family": mapping["family"],
            "families": mapping["families"],
        }
        self.assertEqual(reviews.requirements([author]), ALL_FAMILIES_TWICE)

    def test_h03a_an_all_unknown_history_is_refused_as_unresolved(self) -> None:
        self.fixture_master()
        for client in ("claude", "codex", "copilot"):
            with self.subTest(client):
                content = self.client_log(client, ("mystery-9", "high"), ("mystery-8", "high"))
                with self.assertRaisesRegex(
                    RuntimeError, "Session current model family is unresolved for role worker"
                ):
                    self.readiness_of(client, "worker", content)

    def test_h04_an_unknown_current_model_is_refused_as_unresolved(self) -> None:
        self.fixture_master()
        for role, pairs in (
            ("manager", (self.OPUS_H, ("mystery-9", "high"))),
            ("worker", (self.LUNA, ("mystery-9", "high"))),
            ("reviewer", (self.SOL, ("mystery-9", "high"))),
        ):
            with (
                self.subTest(role),
                self.assertRaisesRegex(
                    RuntimeError, f"Session current model family is unresolved for role {role}"
                ),
            ):
                self.readiness_of("codex", role, self.client_log("codex", *pairs))

    def test_h05_a_mixed_history_reviewer_cannot_review_regardless_of_class(
        self,
    ) -> None:
        self.fixture_master()
        off = self.client_log("copilot", self.OPUS_H, self.LUNA)
        off_mapping, _ = self.readiness_of("copilot", "reviewer", off)
        self.assertEqual((off_mapping["class"], off_mapping["family"]), ("B", "multi-family"))
        self.bound("copilot", "reviewer", off, name="reviewer-off")
        with self.assertRaisesRegex(RuntimeError, "Unknown or multi-family sessions cannot review"):
            reviews._reviewer("reviewer")
        on = self.client_log("copilot", self.OPUS_H, self.SOL)
        mapping, _ = self.readiness_of("copilot", "reviewer", on)
        self.assertEqual(
            (mapping["family"], mapping["families"]), ("multi-family", ["claude", "codex"])
        )
        self.bound("copilot", "reviewer", on, name="reviewer-on")
        with self.assertRaisesRegex(RuntimeError, "Unknown or multi-family sessions cannot review"):
            reviews._reviewer("reviewer")

    def test_h06_coverage_of_a_mixed_history_author_is_unchanged(self) -> None:
        self.fixture_master()
        self.bound(
            "copilot",
            "manager",
            self.client_log("copilot", self.OPUS_H, self.ASTRA, self.SOL),
            name="mixed",
        )
        (author,) = meta._authors()
        self.assertEqual(
            (author["family"], author["families"]), ("multi-family", ["claude", "codex"])
        )
        subject = subject_of("S")

        def approvals(*families: str) -> list[ReviewRow]:
            return [
                row_of(
                    subject,
                    reviewer_of(f"{family}-reviewer", f"{family}-1", family=family),
                )
                for family in families
            ]

        self.assertFalse(reviews.coverage([author], approvals("claude"), subject))
        self.assertFalse(reviews.coverage([author], approvals("codex"), subject))
        self.assertTrue(reviews.coverage([author], approvals("claude", "codex"), subject))

    def test_h07_every_client_parser_flows_through_session_and_authors(self) -> None:
        self.fixture_master()
        for client in ("claude", "codex", "copilot"):
            for role, expected, other, wrong in (
                ("worker", self.SOL, self.OPUS_H, self.ASTRA),
                ("manager", self.SOL, self.OPUS_H, self.ASTRA),
            ):
                with self.subTest(client=client, role=role):
                    self.check_client_flow(client, role, expected, other, wrong)

    def check_client_flow(
        self,
        client: str,
        role: str,
        expected: tuple[str, str],
        other: tuple[str, str],
        wrong: tuple[str, str],
    ) -> None:
        name = f"{client}-{role}"
        low = (expected[0], "low")
        # Accepted with off_class recorded: low effort and wrong-class model on known brand.
        for label, pairs in (("low effort", (other, low)), ("wrong class", (other, wrong))):
            log = self.bound(client, role, self.client_log(client, *pairs), name=f"{name}-{label}")
            report = json.loads(self.run_cli("session", "--role", role))
            self.assertNotIn("error", report, label)
            self.assertEqual(report["current"]["effort"], pairs[-1][1])
            (mixed_author,) = meta._authors()
            self.assertEqual(mixed_author["family"], "multi-family")
            self.assertTrue(log.exists())
        # Accepted: on-class current, full history and evidence preserved.
        pairs = (other, expected)
        content = self.client_log(client, *pairs)
        log = self.bound(client, role, content, name=f"{name}-ok")
        report = json.loads(self.run_cli("session", "--role", role))
        self.assertNotIn("error", report)
        self.assertEqual(report["current"]["effort"], "high")
        mapping = report["mapping"]
        self.assertEqual(mapping["family"], "multi-family")
        self.assertEqual((mapping["model"], mapping["effort"]), expected)
        (author,) = meta._authors()
        self.assertEqual(author["families"], ["claude", "codex"])
        self.assertEqual(author["family"], "multi-family")
        self.assertEqual([entry["model"] for entry in author["off_class"]], [other[0]])
        self.assertEqual(author["off_class"][0]["family"], self.family_of(other))
        raw = log.read_bytes()
        self.assertEqual(
            author["evidence"],
            {"path": str(log), "offset": len(raw), "sha256": hashlib.sha256(raw).hexdigest()},
        )
        parsed, _, _, _ = sessions.parse(log, client)
        self.assertEqual(sessions.expand_history(author["models"]), parsed)
        self.assertEqual(len(author["models"]), 2)
        # Unknown history then an on-class current: accepted; unknown current: refused.
        mystery = ("mystery-9", "high")
        self.bound(client, role, self.client_log(client, mystery, expected), name=f"{name}-unk")
        (unknown_author,) = meta._authors()
        self.assertEqual(
            (unknown_author["family"], unknown_author["families"]),
            ("multi-family", sorted([self.family_of(expected), "unknown"])),
        )
        self.bound(client, role, self.client_log(client, expected, mystery), name=f"{name}-cur")
        self.assertIn(
            "current model family is unresolved",
            json.loads(self.run_cli("session", "--role", role))["error"],
        )
        with self.assertRaisesRegex(RuntimeError, "current model family is unresolved"):
            meta._authors()

    @staticmethod
    def family_of(pair: tuple[str, str]) -> str:
        return "codex" if pair[0].startswith("gpt") else "claude"

    def test_h07a_a_copilot_current_that_is_not_confirmed_refuses_before_readiness(self) -> None:
        self.fixture_master()
        opus, luna = "claude-opus-5.5", "gpt-6-luna"
        unconfirmed = self.copilot_log(
            self.selection(opus), self.spoke(opus), self.spoke(luna), self.change(opus)
        )
        self.bound("copilot", "manager", unconfirmed, name="unconfirmed")
        report = json.loads(self.run_cli("session", "--role", "manager"))
        self.assertIsNone(report["current"])
        self.assertIn("Session current model selection is unresolved", report["error"])
        with self.assertRaisesRegex(RuntimeError, "current model selection is unresolved"):
            meta._authors()


GEMINI_SESSION = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d"
GEMINI_PID = 4242
GEMINI_STARTED = "Mon Dec 7 10:00:00 2026"  # as `ps -o lstart=` writes it, single-spaced


class RegistryStartOrdering(unittest.TestCase):
    START_PAIRS = (
        (
            ("Sat Dec 12 09:00:00 2026", datetime(2026, 12, 12, 9)),
            ("Mon Dec 14 09:00:00 2026", datetime(2026, 12, 14, 9)),
        ),
        (
            ("Mon Jan  4 09:00:00 2027", datetime(2027, 1, 4, 9)),
            ("Mon Feb  1 09:00:00 2027", datetime(2027, 2, 1, 9)),
        ),
        (
            ("Thu Dec 31 09:00:00 2026", datetime(2026, 12, 31, 9)),
            ("Fri Jan  1 09:00:00 2027", datetime(2027, 1, 1, 9)),
        ),
        (
            ("Mon Dec 7 09:00:00 2026", datetime(2026, 12, 7, 9)),
            ("Mon Dec 14 09:00:00 2026", datetime(2026, 12, 14, 9)),
        ),
    )
    INNER_PID = 4242
    OUTER_PID = 4343
    GERMAN = "Sa. 12 Dez. 10:06:37 2026"
    FRENCH = "sam. 12 déc. 10:06:37 2026"
    JAPANESE = "土 12/12 10:06:37 2026"
    C_START = "Sat Dec 12 10:06:37 2026"

    def setUp(self) -> None:
        root = self.enterContext(tempfile.TemporaryDirectory(prefix="ck-registry-order-"))
        self.registry = Path(root) / "registry.json"
        self.enterContext(
            mock.patch.dict(os.environ, {"CK_CHAT_REGISTRY": str(self.registry)}, clear=True)
        )
        self.enterContext(
            mock.patch.object(
                sessions, "_ancestors", return_value=[9999, self.INNER_PID, self.OUTER_PID]
            )
        )
        self.enterContext(mock.patch.object(sessions, "_executable", return_value="python3"))
        self.enterContext(
            mock.patch.object(lease, "run", side_effect=AssertionError("unexpected ps read"))
        )

    def bound(
        self, outer_start: str | None, inner_start: str | None, *, outer_first: bool = True
    ) -> str | None:
        rows: list[dict[str, object]] = []
        for name, pid, start in (
            ("outer", self.OUTER_PID, outer_start),
            ("inner", self.INNER_PID, inner_start),
        ):
            row: dict[str, object] = {"session_id": name, "pid": pid, "status": "active"}
            if start is not None:
                row["pid_start"] = start
            rows.append(row)
        self.registry.write_text(json.dumps(rows if outer_first else rows[::-1]))
        selected = sessions.bound_session()
        return selected.get("session_id") if selected else None

    def test_c_start_parser(self) -> None:
        for pair in self.START_PAIRS:
            for value, expected in pair:
                with self.subTest(value=value):
                    self.assertEqual(sessions._parse_lstart(value), expected)
        self.assertEqual(
            sessions._parse_lstart("Mon Dec  7 09:00:00 2026"), datetime(2026, 12, 7, 9)
        )
        for invalid in (
            "Sat Xxx 12 09:00:00 2026",
            "Sat Dec 12 09:00:00",
            "",
            123,
            self.GERMAN,
            self.FRENCH,
            self.JAPANESE,
        ):
            with self.subTest(value=invalid):
                self.assertIsNone(sessions._parse_lstart(invalid))

    def test_newest_start_wins_in_either_listing_order(self) -> None:
        for (older, _), (newer, _) in self.START_PAIRS:
            for outer_first in (True, False):
                with self.subTest(older=older, newer=newer, outer_first=outer_first):
                    self.assertEqual(self.bound(older, newer, outer_first=outer_first), "inner")

    def test_equal_starts_go_to_the_nearer_process(self) -> None:
        for outer_first in (True, False):
            with self.subTest(outer_first=outer_first):
                self.assertEqual(
                    self.bound(self.C_START, self.C_START, outer_first=outer_first), "inner"
                )

    def test_unknown_starts_are_oldest(self) -> None:
        with mock.patch.object(lease, "run") as ps:
            ps.return_value = subprocess.CompletedProcess([], 1, stdout="")
            self.assertEqual(self.bound("unreadable", self.C_START), "inner")
            self.assertEqual(self.bound(self.C_START, None), "outer")
            self.assertEqual(self.bound("unreadable", ""), "inner")

    def test_localized_start_requires_three_reads_of_the_same_instance(self) -> None:
        c = self.C_START
        german = self.GERMAN
        older = "Sat Dec 12 09:00:00 2026"
        command = ["ps", "-o", "lstart=", "-p", str(self.INNER_PID)]
        c_read = mock.call(
            command, capture_output=True, text=True, check=False, env={**os.environ, "LC_ALL": "C"}
        )
        local_read = mock.call(command, capture_output=True, text=True, check=False)
        for label, saved, reads, winner in (
            ("German", german, (c, german, c), "inner"),
            ("French", self.FRENCH, (c, self.FRENCH, c), "inner"),
            ("Japanese", self.JAPANESE, (c, self.JAPANESE, c), "inner"),
            ("gone before first read", german, ("", german, c), "outer"),
            ("gone before middle read", german, (c, "", ""), "outer"),
            ("blank row and empty middle read", "   ", (c, "", c), "outer"),
            ("gone before last read", german, (c, german, ""), "outer"),
            ("different process", german, (c, german, "Sat Dec 12 10:06:39 2026"), "outer"),
            ("different localized text", german, (c, "Sa. 12 Dez. 10:06:39 2026", c), "outer"),
            ("third locale", self.FRENCH, (c, german, c), "outer"),
            ("no live PID", german, ("", "", ""), "outer"),
        ):
            with self.subTest(label=label), mock.patch.object(lease, "run") as ps:
                ps.side_effect = [
                    subprocess.CompletedProcess(command, 0 if value else 1, stdout=value)
                    for value in reads
                ]
                self.assertEqual(self.bound(older, saved), winner)
                self.assertEqual(ps.call_args_list, [c_read, local_read, c_read])


class GeminiGate(unittest.TestCase):
    """Gemini (Antigravity, `agy`) as the third family: session evidence, parsing, classes and coverage.

    Every input is a disposable file under a temporary directory; the fixture class master is the one the
    module sets (`GateCriteria.MASTER`: Class S `gemini-4-neon`, A `gemini-4-carbon`, B `gemini-4-hydrogen`)."""

    def setUp(self) -> None:
        no_agent(self)
        self.temp = tempfile.TemporaryDirectory(prefix="ck-gemini-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)

    # ---- fixtures ----

    @staticmethod
    def planner(model: str | None, **extra: object) -> dict[str, object]:
        event: dict[str, object] = {"type": "PLANNER_RESPONSE", "content": "text"}
        if model is not None:
            event["model"] = model
        return {**event, **extra}

    @staticmethod
    def lines(*events: Mapping[str, object]) -> str:
        return "".join(json.dumps(event) + "\n" for event in events)

    def parse(self, *events: Mapping[str, object]) -> tuple[list[ModelUse], ModelUse | None]:
        path = self.root / "transcript.jsonl"
        path.write_text(self.lines(*events))
        models, _, _, current = sessions.parse(path, "gemini")
        return models, current

    def environment(self, **values: str) -> None:
        patcher = mock.patch.dict(os.environ, values)
        patcher.start()
        self.addCleanup(patcher.stop)

    def bind(self, models: Sequence[str], role: str, *, session: str = GEMINI_SESSION) -> None:
        """A bound Gemini session whose transcript is `<root>/<session>.jsonl` under `CK_SESSION_ROOTS`."""
        logs = self.root / "logs"
        logs.mkdir(exist_ok=True)
        (logs / f"{session}.jsonl").write_text(self.lines(*(self.planner(m) for m in models)))
        row = {"name": "gemini-identity", "brand": "gemini", "session_id": session, "role": role}
        registry = self.root / "registry.json"
        registry.write_text(json.dumps(row))
        self.environment(
            CK_SESSION_EVIDENCE=str(registry), CK_SESSION_ROOTS=json.dumps({"gemini": str(logs)})
        )

    @staticmethod
    def live_row(**override: object) -> dict[str, object]:
        """The active registry row of the live `agy` process instance (`agy_ancestor` gives it STARTED as its start time)."""
        return {
            "name": "gemini-identity",
            "brand": "gemini",
            "session_id": GEMINI_SESSION,
            "role": "manager",
            "pid": GEMINI_PID,
            "pid_start": GEMINI_STARTED,
            "status": "active",
            **override,
        }

    def agy_ancestor(
        self,
        rows: list[dict[str, object]],
        others: Mapping[int, str] | None = None,
        *,
        exits_during_lookup: bool = False,
        starts: Mapping[int, str] | None = None,
    ) -> None:
        """This process has an `agy` ancestor (and the `others` named by pid); `pchat agent list` lists `rows`.

        The registry is fed through the source the live code reads, the output of the `pchat`
        command; the process facts (ancestry, executable, start time) are the only other fakes."""
        names = {GEMINI_PID: "agy", **(others or {})}
        start_times = {GEMINI_PID: GEMINI_STARTED, **(starts or {})}
        alive = [True]  # the agy process, which can exit while the registry is being read
        patch = mock.patch("gate.sessions._ancestors", return_value=[os.getpid(), *names])
        patch.start()
        self.addCleanup(patch.stop)

        def executable(pid: int) -> str:
            return "" if pid == GEMINI_PID and not alive[0] else names.get(pid, "python3")

        def started(pid: int) -> str:
            if pid == GEMINI_PID and not alive[0]:
                return ""  # `ps` finds no such process
            return start_times.get(pid, "Mon Dec 7 11:00:00 2026")

        for target, effect in (
            ("gate.sessions._executable", executable),
            ("gate.sessions._started", started),
        ):
            patch = mock.patch(target, side_effect=effect)
            patch.start()
            self.addCleanup(patch.stop)
        real = lease.run

        def pchat(
            command: list[str],
            *args: Any,  # noqa: ANN401  # forwards lease.run's own options unchanged
            **kwargs: Any,  # noqa: ANN401  # forwards lease.run's own options unchanged
        ) -> Any:  # noqa: ANN401  # the CompletedProcess of whichever command ran
            if command[:3] == ["pchat", "agent", "list"]:
                alive[0] = alive[0] and not exits_during_lookup
                return subprocess.CompletedProcess(command, 0, stdout=json.dumps(rows), stderr="")
            return real(command, *args, **kwargs)

        listing = mock.patch("gate.sessions.lease.run", pchat)
        listing.start()
        self.addCleanup(listing.stop)

    # ---- session evidence ----

    def test_g01_agy_is_an_agent_client_and_owner_signoff_is_refused_inside_it(self) -> None:
        self.assertIn("agy", sessions.AGENT_CLIENTS)
        self.agy_ancestor([])
        self.assertEqual(sessions.agent_ancestor(), f"agy (pid {GEMINI_PID})")

    def test_g02_an_unbound_agy_ancestor_is_refused_and_never_the_owner(self) -> None:
        self.agy_ancestor([])
        for call in (sessions.resolve, sessions.bound_session):
            with (
                self.subTest(call=call.__name__),
                self.assertRaisesRegex(
                    RuntimeError, "Antigravity ancestor without a bound session"
                ),
            ):
                call()
        with self.assertRaisesRegex(RuntimeError, "Antigravity ancestor without a bound session"):
            reviews.require_owner(["summary"], "abc123")
        # A row that binds some other client does not bind the Antigravity process.
        other = {"name": "x", "brand": "claude", "session_id": "s", "pid": GEMINI_PID}
        self.agy_ancestor([other])
        with self.assertRaisesRegex(RuntimeError, "Antigravity ancestor without a bound session"):
            sessions.resolve()

    def native_agy_log(self, *models: str, session: str = GEMINI_SESSION) -> Path:
        """Write a native Antigravity brain transcript under `self.root` and patch `Path.home`."""
        path = (
            self.root
            / ".gemini/antigravity-cli/brain"
            / session
            / ".system_generated/logs/transcript.jsonl"
        )
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(self.lines(*(self.planner(m) for m in models)))
        patch = mock.patch("pathlib.Path.home", return_value=self.root)
        patch.start()
        self.addCleanup(patch.stop)
        return path

    def test_g03_a_bound_agy_session_resolves_as_an_agent_from_its_transcript(self) -> None:
        self.native_agy_log("gemini-4-carbon-high")
        # Even with a conflicting fixture root set, a live bound `agy` reads its native transcript.
        decoy = self.root / "decoy-g03"
        decoy.mkdir()
        (decoy / f"{GEMINI_SESSION}.jsonl").write_text(
            self.lines(self.planner("gemini-4-hydrogen-high"))
        )
        self.agy_ancestor([self.live_row()])
        self.environment(CK_SESSION_ROOTS=json.dumps({"agy": str(decoy), "gemini": str(decoy)}))
        session = sessions.resolve()
        if not is_agent(session):
            self.fail("a bound Antigravity session is an agent, never the owner")
        self.assertEqual((session["client"], session["session"]), ("gemini", GEMINI_SESSION))
        self.assertEqual(session["models"], [{"model": "gemini-4-carbon", "effort": "high"}])

    def test_g03a_the_selected_row_must_bind_the_live_agy_process_and_its_uuid(self) -> None:
        good = self.live_row()
        refusal = "Antigravity ancestor without a bound session"
        claude = {
            "name": "claude-identity",
            "brand": "claude",
            "session_id": "c",
            "pid": 4343,
            "status": "active",
        }
        # A newer row of another ancestor is the one a plain selection would take; it does not bind agy.
        self.agy_ancestor(
            [good, {**claude, "pid_start": "Tue Dec 8 00:00:00 2026"}], {4343: "claude"}
        )
        with self.assertRaisesRegex(RuntimeError, refusal):
            sessions.resolve()
        # A Gemini row for some other process, or two active rows for the agy process, bind nothing sure.
        self.agy_ancestor([{**good, "pid": 4343}], {4343: "claude"})
        with self.assertRaisesRegex(RuntimeError, refusal):
            sessions.resolve()
        # Even a row of another ancestor that is active, Gemini-branded, with a UUID and that process's
        # own start time binds nothing: only a row of the detected agy process counts, on both paths.
        elsewhere = {**good, "pid": 4343, "pid_start": "Mon Dec 7 11:00:00 2026"}
        evidence = self.root / "elsewhere.json"
        evidence.write_text(json.dumps(elsewhere))
        for kind in ("ordinary", "evidence"):
            self.environment(CK_SESSION_EVIDENCE=str(evidence) if kind == "evidence" else "")
            self.agy_ancestor([elsewhere], {4343: "claude"})
            with self.subTest(kind), self.assertRaisesRegex(RuntimeError, refusal):
                sessions.resolve()
        self.environment(CK_SESSION_EVIDENCE="")
        self.agy_ancestor([good, {**good, "name": "other"}])
        with self.assertRaisesRegex(RuntimeError, "more than one registry row"):
            sessions.resolve()
        # The brain directory is the canonical lowercase UUID, whatever else the row says.
        self.agy_ancestor([{**good, "session_id": GEMINI_SESSION.upper()}])
        with self.assertRaisesRegex(RuntimeError, "canonical lowercase UUID"):
            sessions.resolve()

    def test_g03b_a_retired_stale_or_recycled_row_binds_nothing(self) -> None:
        refusal = "Antigravity ancestor without a bound session"
        for label, row in (
            ("retired", self.live_row(status="retired")),
            ("no status", {k: v for k, v in self.live_row().items() if k != "status"}),
            (
                "start of another process instance",
                self.live_row(pid_start="Sun Dec 6 09:00:00 2026"),
            ),
            ("no start identity", {k: v for k, v in self.live_row().items() if k != "pid_start"}),
        ):
            self.agy_ancestor([row])
            with self.subTest(label), self.assertRaisesRegex(RuntimeError, refusal):
                sessions.resolve()
        # The start time is compared as `ps` writes it, whatever spacing the registry used.
        self.native_agy_log("gemini-4-carbon-high")
        self.agy_ancestor([self.live_row(pid_start="Mon Dec  7 10:00:00 2026")])
        self.assertEqual(sessions.resolve().get("client"), "gemini")

    def test_ck552_agy_binds_only_the_row_with_the_latest_stated_start(self) -> None:
        self.native_agy_log("gemini-4-carbon-high")
        older = "Sat Dec 5 10:00:00 2026"
        outer = {
            "name": "claude-identity",
            "brand": "claude",
            "session_id": "c",
            "pid": 4343,
            "pid_start": older,
            "status": "active",
        }
        self.agy_ancestor([outer, self.live_row()], {4343: "claude"}, starts={4343: older})
        with self.subTest("older outer row"):
            session = sessions.resolve()
            self.assertEqual(
                (session.get("client"), session.get("session")), ("gemini", GEMINI_SESSION)
            )

        stale = {**outer, "pid_start": "Fri Dec 11 00:00:00 2026"}
        self.agy_ancestor([stale, self.live_row()], {4343: "claude"}, starts={4343: older})
        with (
            self.subTest("stale later outer row"),
            self.assertRaisesRegex(RuntimeError, "Antigravity ancestor without a bound session"),
        ):
            sessions.resolve()

    def test_g03c_disposable_evidence_does_not_stand_in_for_a_live_agy_binding(self) -> None:
        self.native_agy_log("gemini-4-carbon-high")
        base: dict[str, object] = {
            "name": "gemini-identity",
            "brand": "gemini",
            "session_id": GEMINI_SESSION,
            "role": "manager",
        }
        registry = self.root / "registry.json"
        self.environment(CK_SESSION_EVIDENCE=str(registry))
        refusal = "Antigravity ancestor without a bound session"
        # Whatever the file says, an empty or retired registry binds nothing.
        for label, rows in (
            ("an empty registry", []),
            ("a retired row", [self.live_row(status="retired")]),
            (
                "a row of another session",
                [self.live_row(session_id="1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d")],
            ),
        ):
            self.agy_ancestor(rows)
            for row in (
                base,
                {**base, "pid": GEMINI_PID, "pid_start": GEMINI_STARTED, "status": "active"},
            ):
                registry.write_text(json.dumps(row))
                with (
                    self.subTest(label, evidence=sorted(row)),
                    self.assertRaisesRegex(RuntimeError, refusal),
                ):
                    sessions.resolve()
        # With the live row in the registry, evidence naming that same session is accepted, and the
        # role is the registry's: a role the file claims beyond it is never the resolved role.
        for claimed in ("manager", "reviewer", None):
            self.agy_ancestor([self.live_row(role="worker")])
            registry.write_text(json.dumps({**base, "role": claimed}))
            resolved = sessions.resolve()
            if not is_agent(resolved):
                self.fail("a bound Antigravity session is an agent")
            with self.subTest(claimed=claimed):
                self.assertEqual(resolved["session"], GEMINI_SESSION)
                self.assertEqual(resolved["role"], "worker")
        # The ordinary path takes the live row too, not any other row of the same process.
        self.agy_ancestor(
            [
                {**self.live_row(role="worker", status="retired"), "role": "manager"},
                self.live_row(role="worker"),
            ]
        )
        self.environment(CK_SESSION_EVIDENCE="")
        resolved = sessions.resolve()
        if not is_agent(resolved):
            self.fail("a bound Antigravity session is an agent")
        self.assertEqual(resolved["role"], "worker")

    def test_g03f_an_agy_process_that_exits_during_resolution_is_refused_never_the_owner(
        self,
    ) -> None:
        self.native_agy_log("gemini-4-carbon-high")
        evidence = self.root / "evidence.json"
        evidence.write_text(json.dumps(self.live_row()))
        # The same invocation binds while the process is alive (a row that would bind) ...
        self.agy_ancestor([self.live_row()])
        self.assertEqual(sessions.resolve().get("client"), "gemini")
        # ... but once Antigravity was detected, its exit during the lookup refuses, on both paths.
        for kind in ("ordinary", "evidence"):
            self.environment(CK_SESSION_EVIDENCE=str(evidence) if kind == "evidence" else "")
            for call in (sessions.resolve, sessions.bound_session):
                self.agy_ancestor([self.live_row()], exits_during_lookup=True)
                with (
                    self.subTest(kind, call=call.__name__),
                    self.assertRaisesRegex(
                        RuntimeError, "Antigravity ancestor without a bound session"
                    ),
                ):
                    call()

    def test_g03d_only_the_actual_pchat_registry_binds_a_live_agy_process(self) -> None:
        self.native_agy_log("gemini-4-carbon-high")
        decoy_logs = self.root / "decoy-g03d"
        decoy_logs.mkdir()
        (decoy_logs / f"{GEMINI_SESSION}.jsonl").write_text(
            self.lines(self.planner("gemini-4-hydrogen-high"))
        )
        override = self.root / "registry-override.json"
        evidence = self.root / "evidence.json"
        self.environment(
            CK_SESSION_ROOTS=json.dumps({"gemini": str(decoy_logs)}),
            CK_CHAT_REGISTRY=str(override),
        )
        # The test override holds a perfectly matching active row; pchat itself has none.
        override.write_text(json.dumps([self.live_row()]))
        self.agy_ancestor([])
        refusal = "Antigravity ancestor without a bound session"
        with self.assertRaisesRegex(RuntimeError, refusal):
            sessions.resolve()  # the ordinary path
        evidence.write_text(json.dumps(self.live_row()))
        self.environment(CK_SESSION_EVIDENCE=str(evidence))
        with self.assertRaisesRegex(RuntimeError, refusal):
            sessions.resolve()  # the fixture-evidence path
        # Once pchat lists the active row, both paths bind it and read the native transcript (ignoring decoy CK_SESSION_ROOTS).
        self.agy_ancestor([self.live_row()])
        for kind in ("evidence", "ordinary"):
            self.environment(CK_SESSION_EVIDENCE=str(evidence) if kind == "evidence" else "")
            with self.subTest(kind):
                resolved = sessions.resolve()
                if not is_agent(resolved):
                    self.fail("a bound Antigravity session is an agent")
                self.assertEqual(resolved["session"], GEMINI_SESSION)
                self.assertEqual(
                    resolved["models"], [{"model": "gemini-4-carbon", "effort": "high"}]
                )

    def test_g03e_the_pchat_loader_asks_pchat_and_never_reads_the_test_override(self) -> None:
        override = self.root / "registry-override.json"
        override.write_text(json.dumps([self.live_row()]))
        self.environment(CK_CHAT_REGISTRY=str(override))
        calls: list[list[str]] = []

        def fake_pchat(command: list[str], **_: object) -> subprocess.CompletedProcess[str]:
            calls.append(command)
            return subprocess.CompletedProcess(command, 0, stdout="[]", stderr="")

        with mock.patch("gate.sessions.lease.run", fake_pchat):
            self.assertEqual(sessions._pchat_registry(), [])
        self.assertEqual(calls[0][:3], ["pchat", "agent", "list"])

    def test_g04_the_transcript_path_is_exact_and_never_searched(self) -> None:
        brain = self.root / ".gemini/antigravity-cli/brain"
        exact = brain / GEMINI_SESSION / ".system_generated/logs/transcript.jsonl"
        exact.parent.mkdir(parents=True)
        exact.write_text(self.lines(self.planner("gemini-4-carbon-high")))
        (exact.parent / "transcript_full.jsonl").write_text("not read\n")
        with mock.patch("pathlib.Path.home", return_value=self.root):
            for client in ("gemini", "agy"):
                with self.subTest(client=client):
                    self.assertEqual(sessions._session_log(client, GEMINI_SESSION), exact)
            # A file elsewhere that names the session is never accepted.
            other = "1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d"
            decoy = brain / f"{other}-copy" / ".system_generated/logs"
            decoy.mkdir(parents=True)
            (decoy / "transcript.jsonl").write_text(
                self.lines(self.planner("gemini-4-carbon-high"))
            )
            (brain / f"{other}.jsonl").write_text("decoy\n")
            with self.assertRaisesRegex(RuntimeError, "transcript is missing"):
                sessions._session_log("gemini", other)

    def test_g04a_a_link_in_the_exact_path_is_never_the_sessions_transcript(self) -> None:
        elsewhere = self.root / "elsewhere"
        elsewhere.mkdir()
        outside = elsewhere / "transcript.jsonl"
        outside.write_text(self.lines(self.planner("gemini-4-carbon-high")))
        brain = self.root / ".gemini/antigravity-cli/brain"
        brain.mkdir(parents=True)
        with mock.patch("pathlib.Path.home", return_value=self.root):
            # The session directory is a link to a tree holding a real transcript.
            tree = elsewhere / "tree/.system_generated/logs"
            tree.mkdir(parents=True)
            (tree / "transcript.jsonl").write_text(self.lines(self.planner("gemini-4-carbon-high")))
            (brain / GEMINI_SESSION).symlink_to(elsewhere / "tree")
            with self.assertRaisesRegex(RuntimeError, "symbolic link"):
                sessions._session_log("gemini", GEMINI_SESSION)
            # The transcript itself is a link to a file elsewhere.
            other = "1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d"
            logs = brain / other / ".system_generated/logs"
            logs.mkdir(parents=True)
            (logs / "transcript.jsonl").symlink_to(outside)
            with self.assertRaisesRegex(RuntimeError, "symbolic link"):
                sessions._session_log("agy", other)
        # Under a named root the session file may not be a link either; a regular file is read.
        named = self.root / "named"
        named.mkdir()
        (named / f"{GEMINI_SESSION}.jsonl").symlink_to(outside)
        self.environment(CK_SESSION_ROOTS=json.dumps({"gemini": str(named)}))
        with self.assertRaisesRegex(RuntimeError, "symbolic link"):
            sessions._session_log("gemini", GEMINI_SESSION)
        (named / f"{GEMINI_SESSION}.jsonl").unlink()
        (named / f"{GEMINI_SESSION}.jsonl").write_text(
            self.lines(self.planner("gemini-4-carbon-high"))
        )
        self.assertEqual(
            sessions._session_log("gemini", GEMINI_SESSION), named / f"{GEMINI_SESSION}.jsonl"
        )

    def test_g04b_the_bytes_read_are_those_of_the_file_that_passed_validation(self) -> None:
        logs = self.root / "logs"
        logs.mkdir()
        target = logs / f"{GEMINI_SESSION}.jsonl"
        target.write_text(self.lines(self.planner("gemini-4-carbon-high")))
        self.agy_ancestor([self.live_row()])
        self.environment(CK_SESSION_ROOTS=json.dumps({"gemini": str(logs)}))
        # `_gemini_read` opens and checks one file and returns its bytes; replacing the path afterwards
        # changes nothing already read.
        path, raw = sessions._gemini_read("gemini", GEMINI_SESSION, {"gemini": str(logs)})
        self.assertEqual(path, target)
        target.unlink()
        target.write_text(self.lines(self.planner("gemini-4-neon-high")))
        self.assertIn(b"gemini-4-carbon-high", raw)
        # `resolve` hands those bytes to the parser: the native path is not opened a second time.
        native_target = self.native_agy_log("gemini-4-carbon-high")
        original = Path.read_bytes

        def guarded(self: Path) -> bytes:
            if self in (target, native_target):
                raise AssertionError("the transcript was opened a second time")
            return original(self)

        with mock.patch("pathlib.Path.read_bytes", guarded):
            resolved = sessions.resolve()
        if not is_agent(resolved):
            self.fail("a bound Antigravity session is an agent")
        self.assertEqual(resolved["models"], [{"model": "gemini-4-carbon", "effort": "high"}])
        # Not a regular file: refused, never read.
        target.unlink()
        os.mkfifo(target)
        with self.assertRaisesRegex(RuntimeError, "not a regular file|missing"):
            sessions._gemini_read("gemini", GEMINI_SESSION, {"gemini": str(logs)})

    def test_g04c_bootstrap_verification_reads_the_checked_bytes_too(self) -> None:
        logs = self.root / "logs"
        logs.mkdir()
        target = logs / f"{GEMINI_SESSION}.jsonl"
        target.write_text(self.lines(self.planner("gemini-4-carbon-high")))
        self.environment(CK_SESSION_ROOTS=json.dumps({"gemini": str(logs)}))
        expected = sessions.parse(target, "gemini")
        original = Path.read_bytes

        def guarded(self: Path) -> bytes:
            if self == target:
                raise AssertionError("the transcript was opened a second time")
            return original(self)

        # The receipt verifier's history of a named Gemini session is the checked handle's bytes.
        with mock.patch("pathlib.Path.read_bytes", guarded):
            self.assertEqual(sessions.session_history("gemini", GEMINI_SESSION), expected[:3])
        # The verifier asks for it by name, never by a path it would open again.
        source = inspect.getsource(bootstrap_core.Bootstrap._verify_receipts)
        self.assertIn("session_history(", source)
        self.assertNotIn("_session_log", source)
        self.assertNotIn("sessions.history(", source)
        # Links and pipes are refused by name as well.
        target.unlink()
        os.mkfifo(target)
        with self.assertRaisesRegex(RuntimeError, "not a regular file|missing"):
            sessions.session_history("gemini", GEMINI_SESSION)

    def test_g05_a_root_named_in_the_environment_holds_the_session_file(self) -> None:
        logs = self.root / "named"
        logs.mkdir()
        (logs / f"{GEMINI_SESSION}.jsonl").write_text(
            self.lines(self.planner("gemini-4-carbon-high"))
        )
        for key in ("gemini", "agy"):
            for client in ("gemini", "agy"):
                with self.subTest(key=key, client=client):
                    self.environment(CK_SESSION_ROOTS=json.dumps({key: str(logs)}))
                    self.assertEqual(
                        sessions._session_log(client, GEMINI_SESSION),
                        logs / f"{GEMINI_SESSION}.jsonl",
                    )
        # Missing under a named root, though a file elsewhere in it names the session: refused.
        nested = logs / "nested"
        nested.mkdir()
        (nested / "other-0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4e.jsonl").write_text("x\n")
        self.environment(CK_SESSION_ROOTS=json.dumps({"gemini": str(logs)}))
        with self.assertRaisesRegex(RuntimeError, "transcript is missing"):
            sessions._session_log("gemini", "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4e")

    def test_g06_a_session_that_is_not_a_canonical_lowercase_uuid_is_refused(self) -> None:
        logs = self.root / "named"
        logs.mkdir()
        self.environment(CK_SESSION_ROOTS=json.dumps({"gemini": str(logs)}))
        for session in ("native", GEMINI_SESSION.upper(), "../" + GEMINI_SESSION, "0a1b2c3d"):
            (logs / f"{session.replace('/', '_')}.jsonl").write_text("x\n")
            with (
                self.subTest(session=session),
                self.assertRaisesRegex(RuntimeError, "not a canonical lowercase UUID"),
            ):
                sessions._session_log("gemini", session)

    # ---- PLANNER_RESPONSE parsing ----

    def test_g07_the_effort_is_a_suffix_split_only_when_the_rest_is_a_known_model(self) -> None:
        models, current = self.parse(
            self.planner("gemini-4-carbon-high"),
            self.planner("gemini-4-carbon", effort="medium"),
            self.planner("gemini-4-carbon", reasoning_effort="low"),
        )
        self.assertEqual(
            models,
            [
                {"model": "gemini-4-carbon", "effort": "high"},
                {"model": "gemini-4-carbon", "effort": "medium"},
                {"model": "gemini-4-carbon", "effort": "low"},
            ],
        )
        self.assertEqual(current, {"model": "gemini-4-carbon", "effort": "low"})
        for suffix in ("low", "medium", "high", "xhigh", "max"):
            with self.subTest(suffix=suffix):
                models, _ = self.parse(self.planner(f"gemini-4-neon-{suffix}"))
                self.assertEqual(models, [{"model": "gemini-4-neon", "effort": suffix}])

    def test_g08_an_event_without_a_model_or_a_known_model_without_an_effort_fails_closed(
        self,
    ) -> None:
        for label, events in (
            ("no model", [self.planner(None)]),
            ("a model string that is empty", [self.planner("")]),
            ("a known model with no effort", [self.planner("gemini-4-carbon")]),
            ("a later malformed event", [self.planner("gemini-4-carbon-high"), self.planner(None)]),
        ):
            with (
                self.subTest(label),
                self.assertRaisesRegex(RuntimeError, r"Unresolvable Gemini effort at event \d"),
            ):
                self.parse(*events)
        with self.assertRaisesRegex(RuntimeError, "Unresolvable Gemini effort at event 2"):
            self.parse(self.planner("gemini-4-carbon-high"), self.planner("gemini-4-carbon"))

    def test_g09_a_claude_model_run_through_agy_classifies_as_claude(self) -> None:
        models, current = self.parse(self.planner("claude-opus-5-5-high"))
        self.assertEqual(models, [{"model": "claude-opus-5-5", "effort": "high"}])
        data, _ = classes.master()
        self.assertEqual(classes.family_for_model(data, "gemini", "claude-opus-5-5"), "claude")
        mapping = classes.readiness("manager", "gemini", models, current)
        self.assertEqual((mapping["class"], mapping["family"]), ("A", "claude"))

    def test_g10_an_unresolved_model_is_an_unknown_contribution_not_a_parse_error(self) -> None:
        models, current = self.parse(
            self.planner("gemini-3-old-high"),
            self.planner("gemini-3-old"),
            self.planner("gemini-4-carbon-high"),
        )
        self.assertEqual(
            models,
            [
                {"model": "gemini-3-old-high", "effort": "high"},
                {"model": "gemini-3-old", "effort": "unknown"},
                {"model": "gemini-4-carbon", "effort": "high"},
            ],
        )
        self.assertEqual(current, {"model": "gemini-4-carbon", "effort": "high"})
        data, _ = classes.master()
        for item in models[:2]:
            self.assertEqual(classes.family_for_model(data, "gemini", item["model"]), "unknown")
        # The suffixed name is not accepted as its base: "gemini-3-old" never became a recognised model.
        self.assertNotIn(
            "gemini-3-old", [item["model"] for item in models if item["effort"] == "high"]
        )

    # ---- classes ----

    def test_g11_gemini_resolves_in_every_class_and_the_roles_hold_their_effort(self) -> None:
        for role, model in (
            ("manager", "gemini-4-carbon"),
            ("worker", "gemini-4-carbon"),
            ("reviewer", "gemini-4-carbon"),
        ):
            with self.subTest(role=role):
                models, current = self.parse(self.planner(f"{model}-high"))
                mapping = classes.readiness(role, "gemini", models, current)
                self.assertEqual((mapping["family"], mapping["model"]), ("gemini", model))
                self.assertEqual(mapping["effort"], "high")
                self.assertNotIn("off_class", mapping)
        data, _ = classes.master()
        self.assertEqual(classes.resolve_class(data, "S", "gemini")["model"], "gemini-4-neon")
        for label, role, event, expected_class, expected_effort in (
            ("low effort", "manager", self.planner("gemini-4-carbon-low"), "A", "low"),
            (
                "Class B model on a manager",
                "manager",
                self.planner("gemini-4-hydrogen-high"),
                "B",
                "high",
            ),
            (
                "Class S model on a worker",
                "worker",
                self.planner("gemini-4-neon-high"),
                "S",
                "high",
            ),
            ("low effort reviewer", "reviewer", self.planner("gemini-4-carbon-low"), "A", "low"),
        ):
            with self.subTest(label):
                models, current = self.parse(event)
                mapping = classes.readiness(role, "gemini", models, current)
                self.assertEqual(
                    (mapping["family"], mapping["class"], mapping["effort"]),
                    ("gemini", expected_class, expected_effort),
                )

    def test_g11a_unbound_agy_resolves_directly_from_native_descriptors(self) -> None:
        other_session = "9f8e7d6c-5b4a-4321-8765-0123456789ab"
        agy_home = self.root / ".gemini/antigravity-cli"
        native_log = agy_home / "brain" / GEMINI_SESSION / ".system_generated/logs/transcript.jsonl"
        native_log.parent.mkdir(parents=True)
        native_log.write_text(self.lines(self.planner("gemini-4-neon-high")))
        other_log = agy_home / "brain" / other_session / ".system_generated/logs/transcript.jsonl"
        other_log.parent.mkdir(parents=True)
        other_log.write_text(self.lines(self.planner("gemini-4-carbon-high")))
        # Decoy fixture root and decoy registry override must both be ignored on the live branch.
        decoy_logs = self.root / "decoy-agy-logs"
        decoy_logs.mkdir()
        (decoy_logs / f"{GEMINI_SESSION}.jsonl").write_text(
            self.lines(self.planner("gemini-4-hydrogen-high"))
        )
        decoy_registry = self.root / "decoy-registry.json"
        decoy_registry.write_text(json.dumps([self.live_row(name="decoy-agy")]))
        self.agy_ancestor([])
        self.environment(
            ANTIGRAVITY_CONVERSATION_ID=GEMINI_SESSION,
            CK_SESSION_ROOTS=json.dumps({"agy": str(decoy_logs), "gemini": str(decoy_logs)}),
            CK_CHAT_REGISTRY=str(decoy_registry),
        )
        descriptor_sets = {
            "presence_lock": [str(agy_home / "presence" / f"{GEMINI_SESSION}.lock")],
            "brain_dir": [str(agy_home / "brain" / GEMINI_SESSION)],
            "conversation_db": [
                str(agy_home / "conversations" / f"{GEMINI_SESSION}.db"),
                str(agy_home / "presence" / f"{GEMINI_SESSION}.lock"),
                str(agy_home / "brain" / GEMINI_SESSION / ".system_generated"),
            ],
        }
        with mock.patch("pathlib.Path.home", return_value=self.root):
            for label, paths in descriptor_sets.items():
                with (
                    self.subTest(descriptor=label),
                    mock.patch("gate.sessions._open_paths", return_value=paths),
                ):
                    session = sessions.resolve()
                    if not is_agent(session):
                        self.fail("standalone Antigravity with native descriptor resolves as agent")
                    self.assertEqual(
                        (
                            session["identity"],
                            session["client"],
                            session["session"],
                            session["role"],
                        ),
                        (f"agy:{GEMINI_SESSION}", "gemini", GEMINI_SESSION, None),
                    )
                    # Proves native transcript (Class S gemini-4-neon) was read, not decoy (Class B).
                    payload = provenance.make_payload(["CK-1"])
                    self.assertEqual(
                        (
                            payload["role"],
                            payload["families"],
                            payload["mapping"]["class"],
                            payload["mapping"]["model"],
                        ),
                        ("worker", ["gemini"], "S", "gemini-4-neon"),
                    )
            open_native = descriptor_sets["presence_lock"]
            with (
                mock.patch("gate.sessions._open_paths", return_value=open_native),
                self.assertRaisesRegex(RuntimeError, "bound agent session, not the owner"),
            ):
                reviews.require_owner(["summary"], "abc123")
            # Conflicting second UUID in native open descriptors is refused.
            conflicting = [
                str(agy_home / "presence" / f"{GEMINI_SESSION}.lock"),
                str(agy_home / "brain" / other_session),
            ]
            with (
                mock.patch("gate.sessions._open_paths", return_value=conflicting),
                self.assertRaisesRegex(RuntimeError, "does not unambiguously hold session"),
            ):
                sessions.resolve()
            # Wrong/stale or inherited outer UUID pointing to another valid transcript is refused.
            self.environment(ANTIGRAVITY_CONVERSATION_ID=other_session)
            with (
                mock.patch("gate.sessions._open_paths", return_value=open_native),
                self.assertRaisesRegex(RuntimeError, "does not unambiguously hold session"),
            ):
                sessions.resolve()
            # Conflicting/retired or missing/null/blank-role pchat rows for live agy refuse without fallback.
            self.environment(ANTIGRAVITY_CONVERSATION_ID=GEMINI_SESSION)
            for label, bad_agy, expected_err in (
                (
                    "retired",
                    self.live_row(status="retired"),
                    "Antigravity ancestor without a bound session",
                ),
                (
                    "missing_role",
                    {k: v for k, v in self.live_row().items() if k != "role"},
                    "missing a role",
                ),
                ("null_role", self.live_row(role=None), "missing a role"),
                ("blank_role", self.live_row(role="  "), "missing a role"),
            ):
                self.agy_ancestor([bad_agy])
                with (
                    self.subTest(bad_agy=label),
                    mock.patch("gate.sessions._open_paths", return_value=open_native),
                    self.assertRaisesRegex(RuntimeError, expected_err),
                ):
                    reviews._reviewer(None)
            # A registered worker UUID resumed under a new PID (old row still in pchat via session_id or keys)
            # must NOT fall back to standalone unbound resolution and drop its registered worker role.
            resumed_rows: tuple[tuple[str, dict[str, object]], ...] = (
                ("session_id", self.live_row(pid=99999, role="worker", status="active")),
                (
                    "historical_key",
                    {
                        "name": "ck-worker-old",
                        "brand": "gemini",
                        "session_id": None,
                        "keys": [f"gemini:{GEMINI_SESSION}"],
                        "role": "worker",
                        "pid": 99999,
                        "status": "retired",
                    },
                ),
            )
            for label, old_row in resumed_rows:
                self.agy_ancestor([old_row])
                with (
                    self.subTest(resumed=label),
                    mock.patch("gate.sessions._open_paths", return_value=open_native),
                    self.assertRaisesRegex(RuntimeError, "already registered to"),
                ):
                    reviews._reviewer(None)

    def test_codex_binding_ignores_retired_rows_but_does_not_fall_back(self) -> None:
        codex_pid = 87878
        codex_id = "1b2c3d4e-5f6a-4b7c-8d9e-0f1a2b3c4d5e"
        started = "Mon Dec 7 12:00:00 2026"
        active = {
            "name": "ck-worker-live",
            "brand": "codex",
            "session_id": codex_id,
            "role": "worker",
            "pid": codex_pid,
            "pid_start": started,
            "status": "active",
        }
        retired = {**active, "name": "ck-designer-old", "status": "retired"}
        del retired["session_id"]
        self.environment(CODEX_THREAD_ID=codex_id)
        with (
            mock.patch("gate.sessions._ancestors", return_value=[os.getpid(), codex_pid]),
            mock.patch("gate.sessions._nearest_agent", return_value=("codex", codex_pid)),
            mock.patch("gate.sessions._started", return_value=started),
            mock.patch("gate.sessions._pchat_registry") as registry,
            mock.patch("gate.sessions._codex_direct_evidence") as direct,
        ):
            for rows in ([retired, active], [active, retired]):
                with self.subTest(rows=rows):
                    registry.return_value = rows
                    self.assertEqual(sessions.bound_session(), active)
            registry.return_value = [retired]
            with self.assertRaisesRegex(RuntimeError, "Codex ancestor without a bound session"):
                sessions.resolve()
            registry.return_value = [active, {**active, "name": "ck-other-active"}]
            with self.assertRaisesRegex(RuntimeError, "more than one registry row"):
                sessions.resolve()
            direct.assert_not_called()

    def test_g11b_nested_unbound_codex_resolves_from_native_evidence(self) -> None:
        codex_id = "1b2c3d4e-5f6a-4b7c-8d9e-0f1a2b3c4d5e"
        other_id = "2b2c3d4e-5f6a-4b7c-8d9e-0f1a2b3c4d5e"
        codex_home = self.root / ".codex"
        sessions_dir = codex_home / "sessions/2026/12/08"
        sessions_dir.mkdir(parents=True)
        transcript = sessions_dir / f"rollout-2026-12-08T07-00-00-{codex_id}.jsonl"
        transcript.write_text(
            json.dumps({"type": "session_meta", "payload": {"id": codex_id}})
            + "\n"
            + json.dumps(
                {"type": "turn_context", "payload": {"model": "gpt-6.1-sol", "effort": "high"}}
            )
            + "\n"
        )
        mismatched = sessions_dir / f"rollout-2026-12-08T07-05-00-{other_id}.jsonl"
        mismatched.write_text(
            json.dumps({"type": "session_meta", "payload": {"id": codex_id}})
            + "\n"
            + json.dumps(
                {"type": "turn_context", "payload": {"model": "gpt-6.1-sol", "effort": "high"}}
            )
            + "\n"
        )
        # Decoy fixture root and decoy registry override must both be ignored on the live branch.
        decoy_logs = self.root / "decoy-codex-logs"
        decoy_logs.mkdir()
        (decoy_logs / f"rollout-decoy-{codex_id}.jsonl").write_text(
            json.dumps({"type": "session_meta", "payload": {"id": codex_id}})
            + "\n"
            + json.dumps(
                {"type": "turn_context", "payload": {"model": "gpt-6.1-luna", "effort": "medium"}}
            )
            + "\n"
        )
        codex_pid = 5151
        decoy_registry = self.root / "decoy-codex-registry.json"
        decoy_registry.write_text(
            json.dumps(
                [
                    {
                        "name": "decoy-codex",
                        "brand": "codex",
                        "session_id": other_id,
                        "role": "worker",
                        "pid": codex_pid,
                        "status": "active",
                    }
                ]
            )
        )
        # Codex is nested inside an active registered outer `agy` host with outer env vars present.
        names = {codex_pid: "codex", GEMINI_PID: "agy"}
        open_lock = [str(codex_home / "thread-writer-locks" / f"{codex_id}.lock")]
        open_both = [*open_lock, str(transcript)]
        self.environment(
            CODEX_THREAD_ID=codex_id,
            ANTIGRAVITY_CONVERSATION_ID=GEMINI_SESSION,
            CK_SESSION_ROOTS=json.dumps({"codex": str(decoy_logs)}),
            CK_CHAT_REGISTRY=str(decoy_registry),
        )
        with (
            mock.patch("pathlib.Path.home", return_value=self.root),
            mock.patch(
                "gate.sessions._ancestors", return_value=[os.getpid(), codex_pid, GEMINI_PID]
            ),
            mock.patch(
                "gate.sessions._executable", side_effect=lambda pid: names.get(pid, "python3")
            ),
            mock.patch("gate.sessions._pchat_registry", return_value=[self.live_row()]),
            mock.patch("gate.sessions._open_paths", return_value=open_both),
        ):
            session = sessions.resolve()
            if not is_agent(session):
                self.fail("nested Codex with native lock/rollout resolves as a Codex agent")
            self.assertEqual(
                (session["identity"], session["client"], session["session"]),
                (f"codex:{codex_id}", "codex", codex_id),
            )
            # Proves native transcript (gpt-6.1-sol A/high) was read, not decoy (luna medium).
            reviewer, _ = reviews._reviewer(None)
            self.assertEqual(
                (reviewer["family"], reviewer["class"], reviewer["model"], reviewer["role"]),
                ("codex", "A", "gpt-6.1-sol", "reviewer"),
            )
        # Conflicting lock vs rollout UUID and two open locks (post-/clear) are both refused.
        for label, bad_paths in (
            (
                "lock_vs_rollout",
                [str(codex_home / "thread-writer-locks" / f"{other_id}.lock"), str(transcript)],
            ),
            (
                "two_locks",
                [
                    str(codex_home / "thread-writer-locks" / f"{codex_id}.lock"),
                    str(codex_home / "thread-writer-locks" / f"{other_id}.lock"),
                ],
            ),
        ):
            with (
                self.subTest(conflict=label),
                mock.patch("pathlib.Path.home", return_value=self.root),
                mock.patch("gate.sessions._ancestors", return_value=[os.getpid(), codex_pid]),
                mock.patch(
                    "gate.sessions._executable", side_effect=lambda pid: names.get(pid, "python3")
                ),
                mock.patch("gate.sessions._pchat_registry", return_value=[]),
                mock.patch("gate.sessions._open_paths", return_value=bad_paths),
                self.assertRaisesRegex(RuntimeError, "does not unambiguously hold session"),
            ):
                sessions.resolve()
        # Inherited outer CODEX_THREAD_ID naming another thread than the inner live lock is refused.
        self.environment(CODEX_THREAD_ID=other_id)
        with (
            mock.patch("pathlib.Path.home", return_value=self.root),
            mock.patch("gate.sessions._ancestors", return_value=[os.getpid(), codex_pid, 6161]),
            mock.patch(
                "gate.sessions._executable",
                side_effect=lambda pid: {codex_pid: "codex", 6161: "codex"}.get(pid, "python3"),
            ),
            mock.patch("gate.sessions._pchat_registry", return_value=[]),
            mock.patch("gate.sessions._open_paths", return_value=open_lock),
            self.assertRaisesRegex(RuntimeError, "does not unambiguously hold session"),
        ):
            sessions.resolve()
        # Retired, missing-status, missing-pid_start, wrong-pid_start, wrong-brand, or non-UUID
        # pchat rows for the live codex PID all refuse without falling back to standalone resolution.
        self._assert_registered_live_codex(codex_pid, codex_id, names, open_lock)
        # Resumed registered worker Codex UUID under a NEW PID (old row still in pchat via session_id or keys)
        # is refused from standalone resolution so it can never drop its registered worker role.
        self.environment(CODEX_THREAD_ID=codex_id)
        for label, old_codex in (
            (
                "session_id",
                {
                    "name": "ck-worker-1",
                    "brand": "codex",
                    "session_id": codex_id,
                    "role": "worker",
                    "pid": 88888,
                    "status": "active",
                },
            ),
            (
                "historical_key",
                {
                    "name": "ck-worker-1",
                    "brand": "codex",
                    "session_id": None,
                    "keys": [f"codex:{codex_id}"],
                    "role": "worker",
                    "pid": 88888,
                    "status": "retired",
                },
            ),
        ):
            with (
                self.subTest(resumed_codex=label),
                mock.patch("pathlib.Path.home", return_value=self.root),
                mock.patch("gate.sessions._ancestors", return_value=[os.getpid(), codex_pid]),
                mock.patch(
                    "gate.sessions._executable", side_effect=lambda pid: names.get(pid, "python3")
                ),
                mock.patch("gate.sessions._pchat_registry", return_value=[old_codex]),
                mock.patch("gate.sessions._open_paths", return_value=open_lock),
                self.assertRaisesRegex(RuntimeError, "already registered to ck-worker-1"),
            ):
                reviews._reviewer(None)
        # Mismatched session_meta inside native transcript is refused even when live lock matches.
        self.environment(CODEX_THREAD_ID=other_id)
        with (
            mock.patch("pathlib.Path.home", return_value=self.root),
            mock.patch("gate.sessions._ancestors", return_value=[os.getpid(), codex_pid]),
            mock.patch(
                "gate.sessions._executable", side_effect=lambda pid: names.get(pid, "python3")
            ),
            mock.patch("gate.sessions._pchat_registry", return_value=[]),
            mock.patch(
                "gate.sessions._open_paths",
                return_value=[str(codex_home / "thread-writer-locks" / f"{other_id}.lock")],
            ),
            self.assertRaisesRegex(RuntimeError, "does not identify session"),
        ):
            sessions.resolve()

    def _assert_registered_live_codex(
        self, codex_pid: int, codex_id: str, names: Mapping[int, str], open_lock: list[str]
    ) -> None:
        self.environment(CODEX_THREAD_ID=codex_id)
        codex_started = "Mon Dec 7 12:00:00 2026"
        good_codex = {
            "name": "ck-reviewer-live",
            "brand": "codex",
            "session_id": codex_id,
            "role": "reviewer",
            "pid": codex_pid,
            "pid_start": codex_started,
            "status": "active",
        }
        bad_codex_rows: tuple[tuple[str, dict[str, object], str], ...] = (
            (
                "retired",
                {**good_codex, "status": "retired"},
                "Codex ancestor without a bound session",
            ),
            (
                "missing_status",
                {k: v for k, v in good_codex.items() if k != "status"},
                "Codex ancestor without a bound session",
            ),
            (
                "missing_pid_start",
                {k: v for k, v in good_codex.items() if k != "pid_start"},
                "Codex ancestor without a bound session",
            ),
            (
                "wrong_pid_start",
                {**good_codex, "pid_start": "Sun Dec  6 09:00:00 2026"},
                "Codex ancestor without a bound session",
            ),
            (
                "wrong_brand",
                {**good_codex, "brand": "claude"},
                "Codex ancestor without a bound session",
            ),
            (
                "non_uuid",
                {**good_codex, "session_id": codex_id.upper()},
                "canonical lowercase UUID",
            ),
            (
                "missing_role",
                {k: v for k, v in good_codex.items() if k != "role"},
                "missing a role",
            ),
            (
                "null_role",
                {**good_codex, "role": None},
                "missing a role",
            ),
            (
                "blank_role",
                {**good_codex, "role": "   "},
                "missing a role",
            ),
        )
        for label, bad_row, expected_err in bad_codex_rows:
            with (
                self.subTest(bad_codex=label),
                mock.patch("pathlib.Path.home", return_value=self.root),
                mock.patch("gate.sessions._ancestors", return_value=[os.getpid(), codex_pid]),
                mock.patch(
                    "gate.sessions._executable", side_effect=lambda pid: names.get(pid, "python3")
                ),
                mock.patch("gate.sessions._started", return_value=codex_started),
                mock.patch("gate.sessions._pchat_registry", return_value=[bad_row]),
                mock.patch("gate.sessions._open_paths", return_value=open_lock),
                self.assertRaisesRegex(RuntimeError, expected_err),
            ):
                sessions.resolve()
        # Registered live Codex row reads ONLY the native transcript and live role, even if
        # conflicting CK_SESSION_EVIDENCE and CK_SESSION_ROOTS are set.
        evidence_file = self.root / "codex-evidence.json"
        evidence_file.write_text(json.dumps({**good_codex, "role": "worker"}))
        for use_evidence in (False, True):
            self.environment(CK_SESSION_EVIDENCE=str(evidence_file) if use_evidence else "")
            with (
                self.subTest(registered_codex_evidence=use_evidence),
                mock.patch("pathlib.Path.home", return_value=self.root),
                mock.patch("gate.sessions._ancestors", return_value=[os.getpid(), codex_pid]),
                mock.patch(
                    "gate.sessions._executable", side_effect=lambda pid: names.get(pid, "python3")
                ),
                mock.patch("gate.sessions._started", return_value=codex_started),
                mock.patch("gate.sessions._pchat_registry", return_value=[good_codex]),
            ):
                reg_session = sessions.resolve()
                if not is_agent(reg_session):
                    self.fail("registered live Codex resolves as an agent")
                self.assertEqual(
                    (reg_session["identity"], reg_session["role"], reg_session["current"]),
                    ("ck-reviewer-live", "reviewer", {"model": "gpt-6.1-sol", "effort": "high"}),
                )
        # Unverified live Codex with forged CK_SESSION_EVIDENCE refuses instead of trusting the fixture.
        self.environment(CK_SESSION_EVIDENCE=str(evidence_file))
        with (
            mock.patch("pathlib.Path.home", return_value=self.root),
            mock.patch("gate.sessions._ancestors", return_value=[os.getpid(), codex_pid]),
            mock.patch(
                "gate.sessions._executable", side_effect=lambda pid: names.get(pid, "python3")
            ),
            mock.patch("gate.sessions._started", return_value=codex_started),
            mock.patch("gate.sessions._pchat_registry", return_value=[]),
            self.assertRaisesRegex(RuntimeError, "Codex ancestor without a bound session"),
        ):
            sessions.resolve()
        self.environment(CK_SESSION_EVIDENCE="")

    def test_g11c_unverified_agent_ancestry_refused_in_shared_resolver(self) -> None:
        claude_pid = 5151
        claude_id = "3c4d5e6f-7a8b-4c9d-8e0f-1a2b3c4d5e6f"
        claude_started = "Mon Dec 7 13:00:00 2026"
        names = {claude_pid: "claude", GEMINI_PID: "agy"}
        with (
            mock.patch("gate.sessions._ancestors", return_value=[os.getpid(), claude_pid]),
            mock.patch(
                "gate.sessions._executable", side_effect=lambda pid: names.get(pid, "python3")
            ),
            mock.patch("gate.sessions._pchat_registry", return_value=[]),
        ):
            with self.assertRaisesRegex(RuntimeError, "an agent client is an ancestor: claude"):
                sessions.resolve()
            with self.assertRaisesRegex(RuntimeError, "an agent client is an ancestor: claude"):
                meta._authors()
        # Registered live Claude requires active status, verified pid_start, brand, and UUID, and
        # ignores conflicting CK_SESSION_EVIDENCE role and CK_SESSION_ROOTS decoy transcripts.
        claude_native = self.root / ".claude/projects/proj" / f"{claude_id}.jsonl"
        claude_native.parent.mkdir(parents=True)
        claude_native.write_text(
            json.dumps(
                {
                    "type": "assistant",
                    "payload": {"message": {"model": "claude-opus-5-5"}, "effort": "high"},
                }
            )
            + "\n"
        )
        claude_decoy = self.root / "claude-decoy"
        claude_decoy.mkdir()
        (claude_decoy / f"{claude_id}.jsonl").write_text(
            json.dumps(
                {
                    "type": "assistant",
                    "payload": {"message": {"model": "claude-sonnet-5-5"}, "effort": "low"},
                }
            )
            + "\n"
        )
        good_claude = {
            "name": "ck-worker-claude",
            "brand": "claude",
            "session_id": claude_id,
            "role": "worker",
            "pid": claude_pid,
            "pid_start": claude_started,
            "status": "active",
        }
        claude_evidence = self.root / "claude-evidence.json"
        claude_evidence.write_text(json.dumps({**good_claude, "role": "reviewer"}))
        self.environment(CK_SESSION_ROOTS=json.dumps({"claude": str(claude_decoy)}))
        for use_evidence in (False, True):
            self.environment(CK_SESSION_EVIDENCE=str(claude_evidence) if use_evidence else "")
            with (
                self.subTest(registered_claude_evidence=use_evidence),
                mock.patch("pathlib.Path.home", return_value=self.root),
                mock.patch("gate.sessions._ancestors", return_value=[os.getpid(), claude_pid]),
                mock.patch(
                    "gate.sessions._executable", side_effect=lambda pid: names.get(pid, "python3")
                ),
                mock.patch("gate.sessions._started", return_value=claude_started),
                mock.patch("gate.sessions._pchat_registry", return_value=[good_claude]),
            ):
                resolved = sessions.resolve()
                if not is_agent(resolved):
                    self.fail("registered live Claude resolves as an agent")
                self.assertEqual(
                    (resolved["identity"], resolved["role"], resolved["current"]),
                    ("ck-worker-claude", "worker", {"model": "claude-opus-5-5", "effort": "high"}),
                )
        # Unverified live Claude with forged CK_SESSION_EVIDENCE refuses instead of trusting the fixture.
        self.environment(CK_SESSION_EVIDENCE=str(claude_evidence))
        with (
            mock.patch("gate.sessions._ancestors", return_value=[os.getpid(), claude_pid]),
            mock.patch(
                "gate.sessions._executable", side_effect=lambda pid: names.get(pid, "python3")
            ),
            mock.patch("gate.sessions._started", return_value=claude_started),
            mock.patch("gate.sessions._pchat_registry", return_value=[]),
            self.assertRaisesRegex(RuntimeError, "Claude ancestor without a bound session"),
        ):
            sessions.resolve()
        self.environment(CK_SESSION_EVIDENCE="")
        # Incomplete/stale/mismatched Claude registry rows are refused.
        for label, bad_row, expected_err in (
            (
                "missing_status",
                {k: v for k, v in good_claude.items() if k != "status"},
                "Claude ancestor without a bound session",
            ),
            (
                "missing_pid_start",
                {k: v for k, v in good_claude.items() if k != "pid_start"},
                "Claude ancestor without a bound session",
            ),
            (
                "wrong_brand",
                {**good_claude, "brand": "codex"},
                "Claude ancestor without a bound session",
            ),
            ("non_uuid", {**good_claude, "session_id": "not-a-uuid"}, "canonical lowercase UUID"),
            (
                "missing_role",
                {k: v for k, v in good_claude.items() if k != "role"},
                "missing a role",
            ),
            ("null_role", {**good_claude, "role": None}, "missing a role"),
            ("blank_role", {**good_claude, "role": ""}, "missing a role"),
        ):
            with (
                self.subTest(bad_claude=label),
                mock.patch("gate.sessions._ancestors", return_value=[os.getpid(), claude_pid]),
                mock.patch(
                    "gate.sessions._executable", side_effect=lambda pid: names.get(pid, "python3")
                ),
                mock.patch("gate.sessions._started", return_value=claude_started),
                mock.patch("gate.sessions._pchat_registry", return_value=[bad_row]),
                self.assertRaisesRegex(RuntimeError, expected_err),
            ):
                sessions.resolve()
        # A nested unbound claude under an active registered outer agy host cannot inherit the outer row.
        with (
            mock.patch(
                "gate.sessions._ancestors", return_value=[os.getpid(), claude_pid, GEMINI_PID]
            ),
            mock.patch(
                "gate.sessions._executable", side_effect=lambda pid: names.get(pid, "python3")
            ),
            mock.patch("gate.sessions._pchat_registry", return_value=[self.live_row()]),
            self.assertRaisesRegex(RuntimeError, "an agent client is an ancestor: claude"),
        ):
            sessions.resolve()
        # Inherited outer COPILOT_AGENT_SESSION_ID cannot stand in for a nested unbound codex process.
        copilot = CopilotSession(self, "claude-opus-5.5")
        copilot.activate(
            chain=[os.getpid(), 5151, copilot.pid],
            executable="copilot",
        )
        nested_names = {5151: "codex", copilot.pid: "copilot"}
        with (
            mock.patch(
                "gate.sessions._executable",
                side_effect=lambda pid: nested_names.get(pid, "python3"),
            ),
            mock.patch("gate.sessions._pchat_registry", return_value=[]),
            self.assertRaisesRegex(RuntimeError, "an agent client is an ancestor: codex"),
        ):
            sessions.resolve()

    def test_g11d_human_provenance_roundtrips_capture_and_policy_matches(self) -> None:
        human_payload = provenance.make_payload(["CK-530"])
        description = (
            provenance.PREFIX
            + provenance.payload_digest(human_payload)
            + "\n"
            + pointer.canonical(human_payload).decode()
        )
        parsed = provenance.parse_description(description)
        self.assertIsNotNone(parsed)
        loaded = provenance.load_provenance_or_unknown(parsed, "")
        self.assertEqual(loaded["schema"], "ck-provenance/1")
        assert loaded["schema"] == "ck-provenance/1"
        self.assertEqual(loaded["issues"], ["CK-530"])
        authors = provenance.authors({"h1": loaded})
        self.assertEqual(len(authors), 1)
        self.assertEqual((authors[0]["identity"], authors[0]["family"]), ("human", "human"))
        self.assertEqual(reviews.requirements(authors), ALL_FAMILIES_TWICE)
        # Malformed human-marked variants (including spoofed identity or human markers paired with an
        # AI family) degrade conservatively to unknown and never reduce coverage to a single brand.
        for label, bad in (
            ("spoofed_identity", {**human_payload, "identity": "spoofed"}),
            ("human_with_ai_family", {**human_payload, "families": ["claude"]}),
            (
                "owner_role_with_ai_family",
                {
                    **human_payload,
                    "identity": "w",
                    "client": "claude",
                    "session": "s",
                    "families": ["claude"],
                    "mapping": {"class": "B", "family": "claude"},
                },
            ),
            (
                "human_identity_with_ai_family",
                {
                    **human_payload,
                    "client": "claude",
                    "session": "s",
                    "role": "worker",
                    "families": ["claude"],
                    "mapping": {"class": "B", "family": "claude"},
                },
            ),
        ):
            with self.subTest(malformed_human=label):
                self.assertEqual(
                    provenance.load_provenance_or_unknown(bad, "d"),
                    {"schema": "unknown", "digest": "d"},
                )
        # Non-strict verify records actual mapping and off_class audit metadata across single, mixed,
        # and unknown-then-known histories, and refuses an unresolved last model; strict stays strict.
        relaxed = classes.verify(
            "worker",
            "gemini",
            [{"model": "gemini-4-neon", "effort": "high"}],
            strict=False,
        )
        self.assertEqual((relaxed["family"], relaxed["class"]), ("gemini", "S"))
        self.assertEqual(
            relaxed.get("off_class"),
            [{"model": "gemini-4-neon", "effort": "high", "events": 1}],
        )
        mixed_verify = classes.verify(
            "worker",
            "copilot",
            [
                {"model": "claude-opus-5-5", "effort": "high"},
                {"model": "gpt-6.1-sol", "effort": "medium"},
            ],
            strict=False,
        )
        self.assertEqual(
            (
                mixed_verify["family"],
                mixed_verify["class"],
                mixed_verify["model"],
                mixed_verify["effort"],
                mixed_verify.get("current_family"),
            ),
            ("multi-family", "A", "gpt-6.1-sol", "medium", "codex"),
        )
        self.assertEqual(len(mixed_verify.get("off_class", [])), 2)
        unknown_then_known = classes.verify(
            "worker",
            "gemini",
            [
                {"model": "gemini-3-old", "effort": "high"},
                {"model": "gemini-4-neon", "effort": "high"},
            ],
            strict=False,
        )
        self.assertEqual(
            (
                unknown_then_known["family"],
                unknown_then_known["families"],
                unknown_then_known["class"],
                unknown_then_known["model"],
                unknown_then_known.get("current_family"),
            ),
            ("multi-family", ["gemini", "unknown"], "S", "gemini-4-neon", "gemini"),
        )
        self.assertEqual(len(unknown_then_known.get("off_class", [])), 2)
        with self.assertRaisesRegex(RuntimeError, "current model family is unresolved"):
            classes.verify(
                "worker",
                "gemini",
                [
                    {"model": "gemini-4-hydrogen", "effort": "high"},
                    {"model": "gemini-3-old", "effort": "high"},
                ],
                strict=False,
            )
        # Readiness refuses an unresolved current model even when observed history is a single known brand.
        with self.assertRaisesRegex(RuntimeError, "current model family is unresolved"):
            classes.readiness(
                "worker",
                "gemini",
                [{"model": "gemini-4-hydrogen", "effort": "high"}],
                {"model": "gemini-3-old", "effort": "high"},
            )
        with self.assertRaisesRegex(RuntimeError, "does not match role"):
            classes.verify(
                "reviewer",
                "gemini",
                [{"model": "gemini-4-neon", "effort": "high"}],
                strict=True,
            )
        # The gate and session references distinguish routine launches, eligibility, and bootstrap.
        repo_root = Path(__file__).resolve().parents[1]
        gate = (repo_root / "skills/references/review-gate.md").read_text()
        sessions = (repo_root / "skills/references/sessions.md").read_text()
        self.assertIn("Post-activation eligibility", gate)
        self.assertIn("bootstrap_core.py", gate)
        self.assertIn("ANTIGRAVITY_CONVERSATION_ID", sessions)
        self.assertIn("CODEX_THREAD_ID", sessions)
        self.assertIn("live-process verification", gate)
        self.assertIn("submitter's brand does not affect coverage", " ".join(gate.split()))
        self.assertNotIn("distinct brand from every author and submitter", gate)

    def test_g12_unknown_history_proceeds_for_manager_and_worker_but_never_as_a_reviewer(
        self,
    ) -> None:
        for role, model in (("manager", "gemini-4-carbon"), ("worker", "gemini-4-carbon")):
            with self.subTest(role=role):
                models, current = self.parse(
                    self.planner("gemini-3-old-high"), self.planner(f"{model}-high")
                )
                mapping = classes.readiness(role, "gemini", models, current)
                self.assertEqual(mapping["model"], model)
                self.assertIn("unknown", mapping["families"])
                self.assertEqual(mapping["off_class"][0]["model"], "gemini-3-old-high")
        self.bind(["gemini-3-old-high", "gemini-4-carbon-high"], "reviewer")
        with self.assertRaisesRegex(RuntimeError, "Unknown or multi-family sessions cannot review"):
            reviews._reviewer("reviewer")
        self.bind(["gemini-4-carbon-high", "gemini-4-carbon-high"], "reviewer")
        identity, _ = reviews._reviewer("reviewer")
        self.assertEqual((identity["family"], identity["class"]), ("gemini", "A"))
        # An unknown current model is refused for every role.
        models, current = self.parse(
            self.planner("gemini-4-carbon-high"), self.planner("gemini-3-old-high")
        )
        for role in ("manager", "worker", "reviewer"):
            with (
                self.subTest(current_unknown=role),
                self.assertRaisesRegex(RuntimeError, "current model family is unresolved"),
            ):
                classes.readiness(role, "gemini", models, current)

    def test_g13_a_master_without_a_gemini_entry_still_loads(self) -> None:
        path = self.root / "model-classes.toml"
        path.write_text(
            '[classes.A]\nclaude = { model = "claude-opus-5-5", effort = "high" }\n'
            'codex = { model = "gpt-6.1-sol", effort = "high" }\n'
        )
        self.environment(CK_MODEL_CLASSES=str(path))
        data, _ = classes.master()
        self.assertEqual(classes.resolve_class(data, "A", "claude")["model"], "claude-opus-5-5")
        with self.assertRaisesRegex(RuntimeError, "no gemini model and effort"):
            classes.resolve_class(data, "A", "gemini")
        self.assertEqual(classes.family_for_model(data, "gemini", "gemini-4-carbon"), "unknown")
        self.assertEqual(classes.family_for_model(data, "gemini", "gpt-6.1-sol"), "codex")

    # ---- review coverage ----

    def test_g14_three_brand_coverage(self) -> None:
        subject = subject_of("sub")

        def covered(authors: list[Author], *reviewers: AiReviewer) -> bool:
            return reviews.coverage(
                authors, [row_of(subject, reviewer) for reviewer in reviewers], subject
            )

        def one(session: str, family: str) -> AiReviewer:
            return reviewer_of(f"{session}-i", session, family=family)

        for author in ("claude", "codex", "gemini"):
            for reviewer in ("claude", "codex", "gemini"):
                with self.subTest(author=author, reviewer=reviewer):
                    self.assertEqual(
                        covered([person("a", "as", author)], one("r1", reviewer)),
                        author != reviewer,
                    )
        # Unknown, human and multi-family authorship: two distinct families and two distinct sessions.
        mixed: Author = {"identity": "m", "family": "unknown", "families": ["claude", "codex"]}
        for unknown in (mixed, person("a", "as", "unknown"), person("a", "as", "human")):
            with self.subTest(author=unknown):
                self.assertTrue(covered([unknown], one("r1", "codex"), one("r2", "gemini")))
                self.assertTrue(covered([unknown], one("r1", "claude"), one("r2", "gemini")))
                self.assertTrue(covered([unknown], one("r1", "claude"), one("r2", "codex")))
                self.assertFalse(covered([unknown], one("r1", "gemini")))
                self.assertFalse(covered([unknown], one("r1", "gemini"), one("r2", "gemini")))
                self.assertFalse(covered([unknown], one("r1", "codex"), one("r2", "codex")))
                # The same session cannot count twice, even under two families' names.
                self.assertFalse(covered([unknown], one("r1", "codex"), one("r1", "gemini")))
        requirement = reviews.requirements([person("a", "as", "gemini")])
        self.assertEqual(requirement, reviews.Requirement(frozenset({"claude", "codex"}), 1))
        self.assertEqual(reviews.requirements([mixed]), ALL_FAMILIES_TWICE)
        with self.assertRaises(AttributeError):
            requirement.count = 2  # type: ignore[misc]  # frozen

    def test_g15_only_an_actual_unknown_family_is_unknown_provenance(self) -> None:
        payload = {
            "schema": "ck-provenance/1",
            "issues": ["CK-1"],
            "identity": "w",
            "client": "gemini",
            "session": GEMINI_SESSION,
            "role": "worker",
            "families": ["gemini"],
            "mapping": {
                "class": "B",
                "family": "gemini",
                "model": "gemini-4-hydrogen",
                "effort": "high",
            },
            "models": [{"model": "gemini-4-hydrogen", "effort": "high", "turns": 1}],
            "evidence": {"path": "/fixture/t.jsonl", "offset": 0, "sha256": "0" * 64},
            "recorded": "2026-12-07T00:00:00+00:00",
        }
        loaded = provenance.load_provenance_or_unknown(payload, "d")
        self.assertEqual(loaded["schema"], "ck-provenance/1")
        self.assertEqual(loaded.get("families"), ["gemini"])
        # An earlier contribution no class resolves is kept as the explicit `unknown` marker; the author stays attached.
        marked = provenance.load_provenance_or_unknown(
            {**payload, "families": ["gemini", "unknown"]}, "d"
        )
        self.assertEqual(marked.get("families"), ["gemini", "unknown"])
        self.assertEqual(marked.get("identity"), "w")
        for family in ("unknown-brand", "copilot"):
            with self.subTest(family=family):
                bad = provenance.load_provenance_or_unknown({**payload, "families": [family]}, "d")
                self.assertEqual(bad, {"schema": "unknown", "digest": "d"})


if __name__ == "__main__":
    unittest.main()
