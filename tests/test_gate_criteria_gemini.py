"""Gemini (Antigravity, `agy`) live binding and transcript validation gate tests."""

import inspect
import json
import os
import subprocess
import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gate import bootstrap_core, reviews, sessions
from gate.records import (
    is_agent,
)
from gate_criteria_fix import (
    GEMINI_PID,
    GEMINI_SESSION,
    GEMINI_STARTED,
    GeminiGateBase,
    set_up_gate_module,
)

setUpModule = set_up_gate_module


class GeminiGateBinding(GeminiGateBase):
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


if __name__ == "__main__":
    unittest.main()
