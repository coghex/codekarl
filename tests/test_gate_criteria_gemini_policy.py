"""Gemini (Antigravity, `agy`) ancestry refusal, human provenance and three-brand coverage gate tests."""

import json
import os
import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gate import classes, meta, pointer, provenance, reviews, sessions
from gate.records import (
    AiReviewer,
    Author,
    is_agent,
)
from gate_criteria_fix import (
    ALL_FAMILIES_TWICE,
    GEMINI_PID,
    GEMINI_SESSION,
    GeminiGateBase,
    person,
    reviewer_of,
    row_of,
    set_up_gate_module,
    subject_of,
)
from sessionfix import CopilotSession

setUpModule = set_up_gate_module


class GeminiGatePolicy(GeminiGateBase):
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
