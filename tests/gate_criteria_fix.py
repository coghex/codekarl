"""Shared fixtures and base classes for the gate-criteria test suite."""

import contextlib
import hashlib
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import Any, ClassVar
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from environment import signing
from gate import classes, cli, lease, meta, reviews, sessions
from gate.records import (
    AiReviewer,
    Author,
    Fingerprint,
    Issue,
    IssueEvent,
    ManifestLegacy,
    ManifestV2,
    ModelUse,
    ReviewRow,
    RoleMapping,
    SubmissionSubject,
    is_agent,
    is_manifest_v2,
    load_issue_event,
    load_manifest,
)
from pipeline import pijul
from sessionfix import no_agent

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


def set_up_gate_module() -> None:
    """Every test of this module reads the fixture class master (`GateCriteriaBase.MASTER`) through `CK_MODEL_CLASSES`, never the owner's
    `~/.config/model-classes.toml`, so that re-pointing a class to another model changes no test."""
    directory = tempfile.TemporaryDirectory(prefix="ck-criteria-classes-")
    unittest.addModuleCleanup(directory.cleanup)
    path = Path(directory.name) / "model-classes.toml"
    path.write_text(GateCriteriaBase.MASTER)
    patcher = mock.patch.dict(os.environ, {"CK_MODEL_CLASSES": str(path)})
    patcher.start()
    unittest.addModuleCleanup(patcher.stop)


GEMINI_SESSION = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d"
GEMINI_PID = 4242
GEMINI_STARTED = "Mon Dec 7 10:00:00 2026"  # as `ps -o lstart=` writes it, single-spaced


class GateCriteriaBase(unittest.TestCase):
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


class GeminiGateBase(unittest.TestCase):
    """Shared harness for Gemini (Antigravity, `agy`) gate tests."""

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
