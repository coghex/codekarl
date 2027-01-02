"""Per-criterion tracker, identity, role and registry-start ordering tests on real Pijul metadata."""

import json
import os
import subprocess
import sys
import tempfile
import unittest
from datetime import datetime
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gate import classes, cli, lease, meta, pointer, postpublish, provenance, reviews, sessions
from gate.records import (
    ReviewRow,
    is_manifest_v2,
    load_manifest,
    load_provenance,
)
from gate_criteria_fix import (
    ALL_FAMILIES_TWICE,
    GateCriteriaBase,
    reviewer_of,
    row_of,
    set_up_gate_module,
)
from pipeline import pijul
from sessionfix import CopilotSession

setUpModule = set_up_gate_module


class GateCriteria(GateCriteriaBase):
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
        with mock.patch.object(postpublish, "_start_gc") as maintenance:
            sid = self.run_cli("submit", "--issue", submit_issue, "--spec", "owner change").strip()
        maintenance.assert_called_once_with(
            self.hub, Path(postpublish.__file__).resolve().parent.parent, "workers"
        )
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


if __name__ == "__main__":
    unittest.main()
