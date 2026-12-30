"""Per-criterion issue, provenance, review coverage and model-history tests on real Pijul metadata."""

import hashlib
import json
import sys
import threading
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gate import classes, meta, pointer, provenance, reviews, sessions
from gate.records import (
    Author,
    ManifestInfo,
    MetaEvent,
    ModelUse,
    RecordError,
    Subject,
    load_author,
    load_provenance,
)
from gate_criteria_fix import (
    ALL_FAMILIES_TWICE,
    GateCriteriaBase,
    legacy,
    person,
    reviewer_of,
    row_of,
    set_up_gate_module,
    subject_of,
)
from pipeline import doc_path

setUpModule = set_up_gate_module


class GateCriteriaProvenance(GateCriteriaBase):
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


if __name__ == "__main__":
    unittest.main()
