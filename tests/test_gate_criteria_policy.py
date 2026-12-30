"""Per-criterion class-policy, mixed-history and client-parser flow tests on real Pijul metadata."""

import json
import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gate import classes, meta, pointer, provenance, reviews, sessions
from gate.records import (
    Author,
    ReviewRow,
)
from gate_criteria_fix import (
    ALL_FAMILIES_TWICE,
    GateCriteriaBase,
    reviewer_of,
    row_of,
    set_up_gate_module,
    subject_of,
)

setUpModule = set_up_gate_module


class GateCriteriaPolicy(GateCriteriaBase):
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


if __name__ == "__main__":
    unittest.main()
