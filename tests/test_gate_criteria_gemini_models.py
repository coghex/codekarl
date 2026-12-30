"""Gemini (Antigravity, `agy`) model-effort parsing and native descriptor resolution gate tests."""

import json
import os
import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gate import classes, provenance, reviews, sessions
from gate.records import (
    is_agent,
)
from gate_criteria_fix import (
    GEMINI_PID,
    GEMINI_SESSION,
    GeminiGateBase,
    set_up_gate_module,
)

setUpModule = set_up_gate_module


class GeminiGateModels(GeminiGateBase):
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


if __name__ == "__main__":
    unittest.main()
