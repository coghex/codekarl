"""Batch gate manifests, submissions and initial acceptance checks."""

import json
import sys
import threading
import unittest
from collections.abc import Callable
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import pipeline
from batch_fix import BatchGateBase, complete_receipt
from gate import (
    batch,
    docsqueue,
    locks,
    meta,
    pointer,
    reviews,
)
from gate import cli as gate_cli
from gate.records import (
    DocsEntry,
)


class BatchGateSpecification(BatchGateBase):
    def test_c11_manager_excludes_revoked_withdrawn_superseded_and_edited_submissions(self) -> None:
        manager = batch.Manager(self.hub, self.passing)
        self.submission("revoked-member")
        self.store.write(
            self.store.repo / "events/revoke-member.json",
            pointer.canonical(
                {"kind": "revocation", "review": "review-revoked-member", "reason": "fixture"}
            ),
            "Revoke member review",
        )
        self.assertNotIn("revoked-member", {item["id"] for item in manager.eligible()})

        withdrawn = self.submission("withdrawn-member")
        self.store.write(
            self.store.repo / "events/withdraw-member.json",
            pointer.canonical(
                {"kind": "withdrawn", "submission": withdrawn["id"], "reason": "fixture"}
            ),
            "Withdraw member",
        )
        self.assertNotIn("withdrawn-member", {item["id"] for item in manager.eligible()})

        superseded = self.submission("superseded-member")
        self.store.write(
            self.store.repo / "events/supersede-member.json",
            pointer.canonical(
                {"kind": "supersession", "submission": superseded["id"], "by": "successor"}
            ),
            "Supersede member",
        )
        self.assertNotIn("superseded-member", {item["id"] for item in manager.eligible()})

        edited = self.submission("edited-capture")
        capture = Path(edited["repo"])
        (capture / "edited-capture.txt").write_text("edited after capture\n")
        self.record(capture, "edit immutable capture")
        self.assertNotIn("edited-capture", {item["id"] for item in manager.eligible()})

    def test_c14_two_eligible_submissions_use_one_ci_run_and_wait_for_review(self) -> None:
        left = self.submission("left")
        right = self.submission("right")

        def validate(repo: Path, log: Path, fd: int) -> bool:
            self.calls.append(
                ("left.txt" in pipeline.files(repo), "right.txt" in pipeline.files(repo))
            )
            log.write_text("passed\n")
            self.chat_inputs(log)
            return True

        manager = batch.Manager(self.hub, validate)
        bid = manager.prepare()
        state = pointer.read_pointer(self.hub)
        self.assertNotIn("left", state.get("submissions", []))
        self.assertEqual(self.calls, [(True, True)])
        status = manager.status(bid)
        # the batch's records, plus CK-38's advisory publication basis (two members: needs review)
        self.assertEqual(
            set(status),
            {"frozen", "validating", "validated", "publication_basis", "publication_basis_reason"},
        )
        self.assertEqual(status["publication_basis"], "integration-review")
        validated = json.loads((batch.batch_path(self.hub, bid) / "validated.json").read_bytes())
        self.assertCountEqual(validated["members"], [left["id"], right["id"]])
        with locks.ci(self.hub):
            pass

        self.integration_receipt(bid)
        manager.approve(bid)
        manager.publish(bid)
        self.assertCountEqual(pointer.read_pointer(self.hub)["submissions"], ["left", "right"])
        self.assertIn("published", manager.status(bid))
        with locks.ci(self.hub):
            pass

    def test_c16_mixed_family_batch_requires_both_integration_reviewers(self) -> None:
        manifest = self.submission("mixed", authors=[self.CODEX, self.CLAUDE])
        path = self.hub / ".pipeline/queue/mixed.json"
        subject = reviews.subject_for_submission(path, manifest)
        for family, identity in (("claude", "claude-reviewer"), ("codex", "codex-reviewer")):
            receipt = {
                "schema": "ck-review/1",
                "id": f"mixed-{family}",
                "kind": "submission",
                "subject": subject,
                "verdict": "approved",
                "reviewer": {
                    "identity": identity,
                    "session": f"mixed-{family}-session",
                    "role": "reviewer",
                    "class": "A",
                    "family": family,
                    "effort": "high",
                },
            }
            self.store.write(
                self.store.repo / "reviews" / f"mixed-{family}.json",
                pointer.canonical(complete_receipt(receipt)),
                "Mixed author review",
            )
        manager = batch.Manager(self.hub, self.passing)
        bid = manager.prepare()
        self.integration_receipt(bid, "mixed-integration-claude")
        with self.assertRaisesRegex(RuntimeError, "does not have fresh independent"):
            manager.approve(bid)
        receipt = {
            "schema": "ck-review/1",
            "id": "mixed-integration-codex",
            "kind": "batch",
            "subject": batch.subject(self.hub, bid),
            "verdict": "approved",
            "reviewer": {
                "identity": "codex-integration",
                "session": "mixed-integration-codex-session",
                "role": "reviewer",
                "class": "A",
                "family": "codex",
                "effort": "high",
            },
        }
        self.store.write(
            self.store.repo / "reviews/mixed-integration-codex.json",
            pointer.canonical(complete_receipt(receipt)),
            "Codex integration review",
        )
        manager.approve(bid)
        self.assertTrue((batch.batch_path(self.hub, bid) / "approved.json").exists())

    def test_c19_publish_pointer_crash_is_completed_by_rerun(self) -> None:
        self.submission("recovery")
        base_manager = batch.Manager(self.hub, self.passing)
        bid = base_manager.prepare()
        self.integration_receipt(bid, "recovery-integration")
        base_manager.approve(bid)

        def crash(point: str, **_: object) -> None:
            if point == "after_pointer_write":
                raise RuntimeError("injected pointer interruption")

        with self.assertRaisesRegex(RuntimeError, "injected pointer interruption"):
            batch.Manager(self.hub, self.passing, hook=crash).publish(bid)
        self.assertIn("recovery", pointer.read_pointer(self.hub)["submissions"])
        batch.Manager(self.hub, self.passing).publish(bid)
        self.assertTrue((batch.batch_path(self.hub, bid) / "published.json").exists())

    def test_c19_crash_before_publishing_intent_leaves_pointer_unchanged(self) -> None:
        self.submission("before-intent")
        manager = batch.Manager(self.hub, self.passing)
        bid = manager.prepare()
        self.integration_receipt(bid, "before-intent-integration")
        manager.approve(bid)
        before = (self.hub / ".pipeline/accepted-v2.json").read_bytes()

        def crash(point: str, **_: object) -> None:
            if point == "before_publish_intent":
                raise RuntimeError("before intent")

        with self.assertRaisesRegex(RuntimeError, "before intent"):
            batch.Manager(self.hub, hook=crash).publish(bid)
        self.assertFalse((batch.batch_path(self.hub, bid) / "publishing.json").exists())
        self.assertEqual((self.hub / ".pipeline/accepted-v2.json").read_bytes(), before)
        manager.publish(bid)

    def test_c20_freeze_keeps_ci_owner_until_interrupted_recovery(self) -> None:
        self.submission("owned")
        manager = batch.Manager(self.hub, self.passing)
        captured: dict[str, str] = {}

        class FreezePause(Exception):
            pass

        def pause(point: str, *, bid: str, **_: object) -> None:
            if point != "after_frozen":
                return
            captured["bid"] = bid
            errors: list[str] = []

            def attempt(operation: Callable[[], object]) -> None:
                try:
                    operation()
                except RuntimeError as error:
                    errors.append(str(error))

            attempts = [
                threading.Thread(
                    target=attempt,
                    args=(lambda: batch.Manager(self.hub, self.passing).prepare(),),
                ),
                threading.Thread(
                    target=attempt,
                    args=(lambda: batch.Manager(self.hub).cancel(bid, "racing cancel"),),
                ),
            ]
            for thread in attempts:
                thread.start()
            for thread in attempts:
                thread.join()
            self.assertEqual(len(errors), 2)
            self.assertTrue(all("Already running" in error for error in errors), errors)
            raise FreezePause()

        with self.assertRaises(FreezePause):
            batch.Manager(self.hub, self.passing, hook=pause).prepare()
        # Once the interrupted owner releases CI, the next prepare records the
        # prior freeze as interrupted before considering the same member again.
        bid = manager.prepare()
        self.assertIn("failed", manager.status(captured["bid"]))
        self.assertIn("validated", manager.status(bid))
        manager.cancel(bid, "finish owner test")
        self.submission("validating")

        class ValidatingPause(Exception):
            pass

        def pause_validating(point: str, **_: object) -> None:
            if point == "after_validating":
                raise ValidatingPause()

        with self.assertRaises(ValidatingPause):
            batch.Manager(self.hub, self.passing, hook=pause_validating).prepare()
        validating = sorted((self.hub / ".pipeline/batches").glob("*/validating.json"))[
            -1
        ].parent.name
        with self.assertRaisesRegex(RuntimeError, "validating batch"):
            manager.cancel(validating, "must not cancel CI")

    def test_c21_docs_capture_flushes_immediately_and_is_a_verified_descendant(self) -> None:
        original = (self.hub / ".pipeline/accepted-v2.json").read_bytes()
        copy = Path(self.temp.name) / "docs-copy"
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), copy, self.hub)
        (copy / "README.md").write_text("Updated docs\n")
        did = docsqueue.Queue(self.hub).capture(copy, "Update docs", ["README.md"])
        row = json.loads((self.hub / ".pipeline/docs" / f"{did}.json").read_bytes())
        self.assertEqual(row["state"], "published")
        current = (self.hub / ".pipeline/accepted-v2.json").read_bytes()
        self.assertTrue(docsqueue.is_docs_descendant(self.hub, current, original))
        self.assertIn("README.md", pointer.read_pointer(self.hub)["fingerprint"]["files"])

    def test_c21_docs_during_active_batch_queue_without_publishing(self) -> None:
        batch_dir = self.hub / ".pipeline/batches/B-HOLD"
        batch_dir.mkdir(parents=True)
        pointer.atomic_bytes(batch_dir / "frozen.json", b"{}")
        copy = Path(self.temp.name) / "queued-docs-copy"
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), copy, self.hub)
        (copy / "README.md").write_text("Queued docs\n")
        did = docsqueue.Queue(self.hub).capture(copy, "Queue docs", ["README.md"])
        row = json.loads((self.hub / ".pipeline/docs" / f"{did}.json").read_bytes())
        self.assertEqual(row["state"], "pending")
        self.assertEqual(docsqueue.Queue(self.hub).flush(), 0)

    def test_c21_flush_and_prepare_lock_schedules_are_serialized(self) -> None:  # noqa: PLR0915  # long scenario test: the statements are the scenario
        dummy = self.hub / ".pipeline/batches/FLUSH-FIRST"
        dummy.mkdir(parents=True)
        pointer.atomic_bytes(dummy / "frozen.json", b"{}")
        source = Path(self.temp.name) / "flush-first-docs"
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), source, self.hub)
        (source / "README.md").write_text("flush gets state first\n")
        did = docsqueue.Queue(self.hub).capture(source, "flush first", ["README.md"])
        pointer.atomic_bytes(dummy / "failed.json", b"{}")
        self.submission("after-flush")

        flush_holds_state = threading.Event()
        prepare_attempted_state = threading.Event()
        prepare_result: dict[str, str] = {}
        prepare_thread: dict[str, threading.Thread] = {}
        original_state = locks.state

        def observed_state(hub: Path) -> object:
            if threading.current_thread() is prepare_thread.get("thread"):
                prepare_attempted_state.set()
            return original_state(hub)

        def prepare_worker() -> None:
            prepare_result["bid"] = batch.Manager(self.hub, self.passing).prepare()

        def pause_flush(point: str, **_: object) -> None:
            if point != "after_journal":
                return
            prepare_thread["thread"] = threading.Thread(target=prepare_worker)
            prepare_thread["thread"].start()
            self.assertTrue(prepare_attempted_state.wait(2))
            flush_holds_state.set()

        with mock.patch.object(locks, "state", observed_state):
            docsqueue.Queue(self.hub, hook=pause_flush).flush()
        prepare_thread["thread"].join()
        self.assertTrue(flush_holds_state.is_set())
        bid = prepare_result["bid"]
        frozen = json.loads((batch.batch_path(self.hub, bid) / "frozen.json").read_bytes())
        self.assertEqual(
            frozen["base_pointer_sha256"],
            pointer.file_digest(Path(pointer.read_pointer(self.hub)["_pointer_path"])),
        )
        self.assertEqual(
            json.loads((self.hub / ".pipeline/docs" / f"{did}.json").read_bytes())["state"],
            "published",
        )
        batch.Manager(self.hub).cancel(bid, "finish flush-first schedule")

        self.submission("after-prepare")
        before = (self.hub / ".pipeline/accepted-v2.json").read_bytes()
        source = Path(self.temp.name) / "prepare-first-docs"
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), source, self.hub)
        (source / "README.md").write_text("prepare gets state first\n")
        capture_attempted = threading.Event()
        capture_result: dict[str, str] = {}
        capture_thread: dict[str, threading.Thread] = {}

        def observed_capture_state(hub: Path) -> object:
            if threading.current_thread() is capture_thread.get("thread"):
                capture_attempted.set()
            return original_state(hub)

        def capture_worker() -> None:
            capture_result["id"] = docsqueue.Queue(self.hub).capture(
                source, "prepare first", ["README.md"]
            )

        def pause_prepare(point: str, **_: object) -> None:
            if point != "after_frozen":
                return
            capture_thread["thread"] = threading.Thread(target=capture_worker)
            capture_thread["thread"].start()
            self.assertTrue(capture_attempted.wait(2))

        with mock.patch.object(locks, "state", observed_capture_state):
            bid = batch.Manager(
                self.hub,
                self.passing,
                hook=pause_prepare,
            ).prepare()
        capture_thread["thread"].join()
        self.assertEqual(docsqueue.Queue(self.hub).flush(), 0)
        self.assertEqual((self.hub / ".pipeline/accepted-v2.json").read_bytes(), before)
        self.assertEqual(
            json.loads((self.hub / ".pipeline/docs" / f"{capture_result['id']}.json").read_bytes())[
                "state"
            ],
            "pending",
        )
        batch.Manager(self.hub).cancel(bid, "finish prepare-first schedule")

    def test_c22_docs_journal_crashes_resume_in_fifo_order(self) -> None:  # noqa: PLR0915  # long scenario test: the statements are the scenario
        sentinel = self.hub / ".pipeline/batches/JOURNAL-HOLD"
        sentinel.mkdir(parents=True)
        pointer.atomic_bytes(sentinel / "frozen.json", b"{}")
        base = Path(pointer.read_pointer(self.hub)["repo"])
        first_copy = Path(self.temp.name) / "journal-docs-one"
        pipeline.clone(base, first_copy, self.hub)
        (first_copy / "README.md").write_text("one\n")
        first = docsqueue.Queue(self.hub).capture(first_copy, "one", ["README.md"])
        second_copy = Path(self.temp.name) / "journal-docs-two"
        pipeline.clone(base, second_copy, self.hub)
        (second_copy / "docs").mkdir(exist_ok=True)
        (second_copy / "docs/two.md").write_text("two\n")
        second = docsqueue.Queue(self.hub).capture(second_copy, "two", ["docs/two.md"])
        pointer.atomic_bytes(sentinel / "failed.json", b"{}")

        def first_crash(point: str, *, entry: DocsEntry, **_: object) -> None:
            if point == "after_journal" and entry["id"] == first:
                raise RuntimeError("after journal")

        with self.assertRaisesRegex(RuntimeError, "after journal"):
            docsqueue.Queue(self.hub, hook=first_crash).flush()

        def second_crash(point: str, *, entry: DocsEntry, **_: object) -> None:
            if point == "after_pointer" and entry["id"] == second:
                raise RuntimeError("after pointer")

        with self.assertRaisesRegex(RuntimeError, "after pointer"):
            docsqueue.Queue(self.hub, hook=second_crash).flush()
        docsqueue.Queue(self.hub).flush()
        rows = [
            json.loads((self.hub / ".pipeline/docs" / f"{identifier}.json").read_bytes())
            for identifier in (first, second)
        ]
        self.assertEqual([row["state"] for row in rows], ["published", "published"])
        journals = sorted((self.hub / ".pipeline/docs/journal").glob("*.json"))
        self.assertEqual(
            [json.loads(path.read_bytes())["entries"] for path in journals], [[first], [second]]
        )

        third_source = Path(self.temp.name) / "journal-docs-three"
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), third_source, self.hub)
        (third_source / "docs").mkdir(exist_ok=True)
        (third_source / "docs/three.md").write_text("three\n")
        third: dict[str, str] = {}

        def final_crash(point: str, *, entry: DocsEntry, **_: object) -> None:
            if point == "after_ack":
                third["id"] = entry["id"]
                raise RuntimeError("after final publication")

        with self.assertRaisesRegex(RuntimeError, "after final publication"):
            docsqueue.Queue(self.hub, hook=final_crash).capture(
                third_source, "three", ["docs/three.md"]
            )
        self.assertEqual(docsqueue.Queue(self.hub).flush(), 0)
        self.assertEqual(
            json.loads((self.hub / ".pipeline/docs" / f"{third['id']}.json").read_bytes())["state"],
            "published",
        )

        hold = self.hub / ".pipeline/batches/TERMINAL-PREPARE"
        hold.mkdir(parents=True)
        pointer.atomic_bytes(hold / "frozen.json", b"{}")
        queued_source = Path(self.temp.name) / "terminal-prepare-docs"
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), queued_source, self.hub)
        (queued_source / "docs/prepare.md").write_text("before next prepare\n")
        queued_id = docsqueue.Queue(self.hub).capture(
            queued_source, "before prepare", ["docs/prepare.md"]
        )
        self.submission("next-prepare")
        pointer.atomic_bytes(hold / "failed.json", b"{}")
        next_bid = batch.Manager(self.hub, self.passing).prepare()
        current = pointer.read_pointer(self.hub)
        frozen = json.loads((batch.batch_path(self.hub, next_bid) / "frozen.json").read_bytes())
        self.assertEqual(
            frozen["base_pointer_sha256"], pointer.file_digest(Path(current["_pointer_path"]))
        )
        self.assertEqual(
            json.loads((self.hub / ".pipeline/docs" / f"{queued_id}.json").read_bytes())["state"],
            "published",
        )

    def test_c13_submit_refuses_doc_path_changes_and_queued_doc_dependencies(self) -> None:
        # First reject a net README edit through the actual submit entry point.
        docs = Path(self.temp.name) / "submit-docs"
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), docs, self.hub)
        (docs / "README.md").write_text("ordinary docs\n")
        self.record(docs, "ordinary docs")
        args = type(
            "Args", (), {"issue": "CK-1", "spec": "fixture", "supersedes": None, "role": None}
        )()
        with (
            mock.patch.object(meta.Store, "show", return_value={"id": "CK-1"}),
            mock.patch.object(meta, "ready", return_value=True),
            self.assertRaisesRegex(RuntimeError, "Ordinary documentation"),
        ):
            gate_cli._submit(docs, self.hub, self.store, args)

        # A revert can leave the working tree's net docs unchanged while the
        # recorded closure still depends on the queued docs patch.
        sentinel = self.hub / ".pipeline/batches/SUBMIT-DOCS-HOLD"
        sentinel.mkdir(parents=True)
        pointer.atomic_bytes(sentinel / "frozen.json", b"{}")
        docs_source = Path(self.temp.name) / "queued-source"
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), docs_source, self.hub)
        (docs_source / "README.md").write_text("queued docs\n")
        did = docsqueue.Queue(self.hub).capture(docs_source, "queued", ["README.md"])
        row = json.loads((self.hub / ".pipeline/docs" / f"{did}.json").read_bytes())
        dependent = Path(self.temp.name) / "dependent-code"
        pipeline.clone(Path(row["repo"]), dependent, self.hub)
        (dependent / "README.md").write_text("base docs\n")
        (dependent / "dependent.txt").write_text("code\n")
        self.record(dependent, "revert docs and add code")
        with (
            mock.patch.object(meta.Store, "show", return_value={"id": "CK-1"}),
            mock.patch.object(meta, "ready", return_value=True),
            self.assertRaisesRegex(RuntimeError, "depends on queued documentation"),
        ):
            gate_cli._submit(dependent, self.hub, self.store, args)


if __name__ == "__main__":
    unittest.main()
