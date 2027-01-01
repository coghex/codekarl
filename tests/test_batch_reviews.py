"""Batch gate review provenance, brand independence and receipt checks."""

import contextlib
import json
import os
import re
import subprocess
import sys
import unittest
from collections.abc import Mapping
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import chatfix
import pipeline
import procfix
from batch_fix import BatchGateBase
from gate import (
    batch,
    docsqueue,
    gc,
    locks,
    pointer,
    procscan,
)
from gate.records import (
    DocsEntry,
    ProcessRow,
    load_ci_receipt,
)


class BatchGateReviews(BatchGateBase):
    def test_c23_conflicting_docs_resolution_records_a_verified_group(self) -> None:  # noqa: PLR0915  # long scenario test: the statements are the scenario
        sentinel = self.hub / ".pipeline/batches/DOCS-HOLD"
        sentinel.mkdir(parents=True)
        pointer.atomic_bytes(sentinel / "frozen.json", b"{}")
        base = Path(pointer.read_pointer(self.hub)["repo"])
        left = Path(self.temp.name) / "docs-left"
        right = Path(self.temp.name) / "docs-right"
        pipeline.clone(base, left, self.hub)
        pipeline.clone(base, right, self.hub)
        (left / "README.md").write_text("left docs\n")
        (right / "README.md").write_text("right docs\n")
        first = docsqueue.Queue(self.hub).capture(left, "Left docs", ["README.md"])
        self.record(right, "Right docs")
        second = "D999999999999999999998"
        second_repo = self.hub / ".pipeline/docs/captures" / second
        pipeline.clone(right, second_repo, self.hub)
        state = json.loads((self.hub / ".pipeline/accepted-v2.json").read_bytes())
        second_row: DocsEntry = {
            "id": second,
            "state": "pending",
            "created": 1,
            "base_pointer_sha256": "fixture",
            "repo": str(second_repo),
            "hashes": sorted(pipeline.hashes(second_repo) - set(state["fingerprint"]["hashes"])),
            "files": ["README.md"],
            "fingerprint": pipeline.fingerprint(second_repo),
            "message": "Right docs",
        }
        pointer.atomic_bytes(
            self.hub / ".pipeline/docs" / f"{second}.json", pointer.canonical(second_row)
        )
        dependent_repo = self.hub / ".pipeline/docs/captures/D999999999999999999999"
        pipeline.clone(second_repo, dependent_repo, self.hub)
        (dependent_repo / "docs").mkdir(exist_ok=True)
        (dependent_repo / "docs/dependent.md").write_text("depends on D1\n")
        self.record(dependent_repo, "Dependent docs")
        dependent_row = {
            "id": "D999999999999999999999",
            "state": "pending",
            "created": 2,
            "repo": str(dependent_repo),
            "hashes": sorted(pipeline.hashes(dependent_repo) - set(state["fingerprint"]["hashes"])),
            "files": ["docs/dependent.md"],
            "fingerprint": pipeline.fingerprint(dependent_repo),
            "message": "Dependent docs",
        }
        pointer.atomic_bytes(
            self.hub / ".pipeline/docs/D999999999999999999999.json",
            pointer.canonical(dependent_row),
        )
        pointer.atomic_bytes(sentinel / "published.json", b"{}")
        self.assertEqual(docsqueue.Queue(self.hub).flush(), 1)
        conflict = json.loads((self.hub / ".pipeline/docs" / f"{second}.json").read_bytes())
        self.assertEqual(conflict["state"], "conflict")
        self.assertEqual(
            list((self.hub / ".pipeline/checkpoints").glob(f".partial-docs-{second}-*")), []
        )
        trash = list((self.hub / ".pipeline/trash").iterdir())
        self.assertTrue(
            any(second in path.name and gc.TRASH_NAME.fullmatch(path.name) for path in trash)
        )
        blocked = json.loads((self.hub / ".pipeline/docs/D999999999999999999999.json").read_bytes())
        self.assertEqual(blocked["state"], "blocked")
        blocked_source = Path(self.temp.name) / "blocked-capture"
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), blocked_source, self.hub)
        with self.assertRaisesRegex(RuntimeError, "path is blocked"):
            docsqueue.Queue(self.hub).capture(blocked_source, "blocked D1", ["README.md"])
        with self.assertRaisesRegex(RuntimeError, "path is blocked"):
            docsqueue.Queue(self.hub).capture(blocked_source, "blocked D2", ["docs/dependent.md"])
        with self.assertRaisesRegex(RuntimeError, "only README.md and docs"):
            docsqueue.Queue(self.hub).capture(
                blocked_source, "executable markdown", ["skills/example/SKILL.md"]
            )
        disjoint_copy = Path(self.temp.name) / "disjoint-docs"
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), disjoint_copy, self.hub)
        (disjoint_copy / "docs").mkdir(exist_ok=True)
        (disjoint_copy / "docs/disjoint.md").write_text("independent\n")
        independent_id = docsqueue.Queue(self.hub).capture(
            disjoint_copy, "Independent", ["docs/disjoint.md"]
        )
        self.assertEqual(
            json.loads((self.hub / ".pipeline/docs" / f"{independent_id}.json").read_bytes())[
                "state"
            ],
            "published",
        )
        stale = Path(self.temp.name) / "stale-sync"
        pipeline.clone(base, stale, self.hub)
        docsqueue.sync(stale, self.hub)
        self.assertFalse(set(second_row["hashes"]) <= pipeline.hashes(stale))
        resolution = docsqueue.Queue(self.hub).resolve(second, left, record=False, message=None)
        resolution = Path(resolution)
        # CK-151: a resolution that admits the home path or account name is refused whole, before it is recorded
        home = Path(self.temp.name) / "someaccountname"
        (resolution / "README.md").write_text(f"resolved by {home.name}\n")
        with (
            mock.patch.object(Path, "home", return_value=home),
            self.assertRaisesRegex(RuntimeError, r"refused.*README\.md contain"),
        ):
            docsqueue.Queue(self.hub).resolve(second, resolution, record=True, message="Leaky")
        self.assertEqual(list((self.hub / ".pipeline/docs").glob("DRES*.json")), [])
        conflicted = json.loads((self.hub / ".pipeline/docs" / f"{second}.json").read_bytes())
        self.assertEqual(conflicted["state"], "conflict")
        (resolution / "README.md").write_text("resolved docs\n")
        real = docsqueue.home_offenders

        def check_then_swap(contents: Mapping[str, bytes], where: Path) -> list[str]:
            found = real(contents, where)
            (resolution / "README.md").write_text(f"swapped in {home}\n")  # after the check
            return found

        with (
            mock.patch.object(Path, "home", return_value=home),
            mock.patch.object(docsqueue, "home_offenders", check_then_swap),
        ):
            group_id = docsqueue.Queue(self.hub).resolve(
                second, resolution, record=True, message="Resolve README conflict"
            )
        self.assertEqual(
            (resolution / "README.md").read_text(), "resolved docs\n"
        )  # the bytes checked
        group = json.loads((self.hub / ".pipeline/docs" / f"{group_id}.json").read_bytes())
        self.assertEqual(group["state"], "pending")
        self.assertEqual(group["resolves"], second)
        self.assertIn("README.md", group["files"])
        self.assertEqual(
            first,
            next(row["id"] for row in docsqueue._queue(self.hub) if row["state"] == "published"),
        )
        flushed = docsqueue.Queue(self.hub).flush()
        final_rows = {
            path.stem: json.loads(path.read_bytes())
            for path in (self.hub / ".pipeline/docs").glob("*.json")
            if path.name != "counters.json"
        }
        self.assertEqual(flushed, 2, {name: row.get("state") for name, row in final_rows.items()})
        self.assertEqual(
            json.loads((self.hub / ".pipeline/docs/D999999999999999999999.json").read_bytes())[
                "state"
            ],
            "published",
        )

    def test_rc3_04b_batch_tests_run_under_the_process_table_guard(self) -> None:
        with self.assertRaises(procfix.RealProcessTableRead):
            subprocess.check_output(["ps", "-axo", "pid=,ppid=,command="])
        with self.assertRaises(procfix.RealProcessTableRead):
            procscan.scan(self.hub, lister=procfix.REAL_PROCESSES)
        self.assertEqual([row["pid"] for row in procscan.processes()], [os.getpid()])

    def test_c25_process_scan_finds_a_legacy_state_writer(self) -> None:
        fake: list[ProcessRow] = [
            {"pid": 2, "ppid": 3, "command": "bootstrap helper"},
            {"pid": 3, "ppid": 1, "command": "/tmp/tools/ck status"},
            {"pid": 7, "ppid": 1, "command": f"python {self.hub}/tools/pipeline.py submit"},
        ]
        found = procscan.scan(self.hub, self_pid=2, lister=lambda: fake)
        self.assertEqual([row["pid"] for row in found], [7])

    def test_c15_failed_combined_candidate_splits_and_quarantines_only_failure(self) -> None:
        self.submission("bad")
        self.submission("good")
        calls = []

        def validate(repo: Path, log: Path, fd: int) -> bool:
            files = pipeline.files(repo)
            calls.append(("bad.txt" in files, "good.txt" in files))
            log.write_text("failed\n" if "bad.txt" in files else "passed\n")
            self.chat_inputs(log)
            return "bad.txt" not in files

        manager = batch.Manager(self.hub, validate)
        bid = manager.prepare()
        validated = json.loads((batch.batch_path(self.hub, bid) / "validated.json").read_bytes())
        self.assertEqual(validated["members"], ["good"])
        self.assertEqual(calls[0], (True, True))
        self.assertTrue((self.hub / ".pipeline/quarantine/bad.json").exists())
        with self.assertRaisesRegex(RuntimeError, "fresh independent integration approval"):
            manager.approve(bid)
        self.integration_receipt(bid, "split-candidate-review")
        manager.approve(bid)
        manager.publish(bid)
        self.assertEqual(pointer.read_pointer(self.hub)["submissions"], ["good"])

    def test_ck186_planned_batch_uses_candidate_catalog_and_publishes(self) -> None:
        catalog = self.candidate_catalog_with_group("demo.core")
        self.submission(
            "candidate-catalog-planned",
            changed_path="tools/check.py",
            contents={"tools/check.py": catalog},
        )
        manager, bid = self.fixture_batch("candidate-catalog-planned")
        candidate = Path(self.validated(bid)["candidate"])
        candidate_names = {step.name for step in manager._checker(candidate).STEPS}
        hub_names = {
            step.name for step in batch.Manager._checker(Path(__file__).resolve().parents[1]).STEPS
        }
        self.assertIn("demo.core", candidate_names)
        self.assertNotIn("demo.core", hub_names)
        validation = self.ci_receipt(bid)["validation"]
        assert validation is not None
        self.assertIn(
            "demo.core",
            {row["name"] for row in validation["selection"] if row["selected"] is True},
        )
        self.approve(manager, bid, "candidate-catalog-planned-integration")
        manager.publish(bid)
        self.assertIn("candidate-catalog-planned", pointer.read_pointer(self.hub)["submissions"])

    def test_ck186_full_batch_uses_candidate_catalog_and_publishes(self) -> None:
        catalog = self.candidate_catalog_with_group("demo.full")
        self.submission(
            "candidate-catalog-full",
            changed_path="tools/check.py",
            contents={"tools/check.py": catalog},
        )
        manager, bid = self.fixture_batch("candidate-catalog-full", full=True)
        candidate = Path(self.validated(bid)["candidate"])
        candidate_names = {step.name for step in manager._checker(candidate).STEPS}
        hub_names = {
            step.name for step in batch.Manager._checker(Path(__file__).resolve().parents[1]).STEPS
        }
        self.assertIn("demo.full", candidate_names)
        self.assertNotIn("demo.full", hub_names)
        validation = self.ci_receipt(bid)["validation"]
        assert validation is not None
        selected = {row["name"] for row in validation["selection"] if row["selected"] is True}
        self.assertIn("demo.full", selected)
        self.assertEqual(validation["level"], "full")
        self.approve(manager, bid, "candidate-catalog-full-integration")
        manager.publish(bid)
        self.assertIn("candidate-catalog-full", pointer.read_pointer(self.hub)["submissions"])

    def test_ck186_python_only_batch_binds_its_plan_and_publishes_without_chat_sidecar(
        self,
    ) -> None:
        self.submission("python-only", changed_path="tools/gate/procscan.py")
        manager, bid = self.fixture_batch("python-only")
        receipt = self.ci_receipt(bid)
        validation = receipt["validation"]
        assert validation is not None
        selected = {row["name"] for row in validation["selection"] if row["selected"] is True}
        expected = manager._expected_selection(Path(self.validated(bid)["candidate"]), "planned")
        self.assertEqual(validation["changed_paths"], ["tools/gate/procscan.py"])
        self.assertEqual(
            selected, {row["name"] for row in expected["selection"] if row["selected"]}
        )
        self.assertIn("unittest-batch", selected)
        self.assertNotIn("chat-ci", selected)
        self.assertNotIn("chat_inputs", receipt)
        self.approve(manager, bid, "ck186-python-only-integration")
        manager.publish(bid)
        self.assertIn("python-only", pointer.read_pointer(self.hub)["submissions"])

    def test_ck186_selected_chat_ci_retains_its_required_sidecar(self) -> None:
        self.submission("chat-inputs", changed_path="tools/chat/inputs.py")
        _, bid = self.fixture_batch("chat-inputs")
        receipt = self.ci_receipt(bid)
        validation = receipt["validation"]
        assert validation is not None
        selected = {row["name"] for row in validation["selection"] if row["selected"] is True}
        self.assertIn("chat-ci", selected)
        self.assertIn("chat_inputs", receipt)

    def test_ck186_full_batch_selects_and_publishes_every_standard_group(self) -> None:
        self.submission("full-batch", changed_path="tools/gate/procscan.py")
        manager, bid = self.fixture_batch("full-batch", full=True)
        receipt = self.ci_receipt(bid)
        validation = receipt["validation"]
        assert validation is not None
        self.assertEqual(validation["level"], "full")
        selected = {row["name"] for row in validation["selection"] if row["selected"] is True}
        candidate = Path(self.validated(bid)["candidate"])
        self.assertEqual(
            selected,
            {step.name for step in manager._checker(candidate).STEPS if step.levels},
        )
        self.assertIn("chat_inputs", receipt)
        self.approve(manager, bid, "ck186-full-integration")
        manager.publish(bid)
        self.assertIn("full-batch", pointer.read_pointer(self.hub)["submissions"])

    def test_ck186_publication_rejects_a_receipt_selection_that_differs_from_its_log(self) -> None:
        self.submission("tampered-plan", changed_path="tools/gate/procscan.py")
        manager, bid = self.fixture_batch("tampered-plan")
        directory = batch.batch_path(self.hub, bid)
        validated = json.loads((directory / "validated.json").read_bytes())
        receipt_path = Path(validated["ci_receipt"])
        receipt = json.loads(receipt_path.read_bytes())
        validation = receipt["validation"]
        skipped = next(row for row in validation["selection"] if row["selected"] is False)
        skipped["selected"] = True
        pointer.atomic_bytes(receipt_path, pointer.canonical(receipt))
        validated["ci_receipt_sha256"] = pointer.file_digest(receipt_path)
        pointer.atomic_bytes(directory / "validated.json", pointer.canonical(validated))
        typed_validation = self.validated(bid)
        typed_receipt = load_ci_receipt(receipt, str(receipt_path))
        candidate = Path(typed_validation["candidate"])
        with self.assertRaisesRegex(RuntimeError, "selection no longer matches"):
            manager._verify_validation(typed_validation, typed_receipt, candidate, rederive=True)

    def test_rc1_05_prepare_embeds_the_accepted_run_record_in_the_receipt(self) -> None:
        _manager, bid = self.prepared()
        record = chatfix.record_for(chatfix.expected_inputs(self.shared))
        receipt = self.ci_receipt(bid)
        self.assertEqual(receipt["chat_inputs"], record)
        self.assertTrue(receipt["passed"])
        validated = self.validated(bid)
        self.assertEqual(
            validated["ci_receipt_sha256"], pointer.file_digest(Path(validated["ci_receipt"]))
        )

    def test_rc1_06_publication_refuses_drift_before_the_intent_and_cancel_still_works(
        self,
    ) -> None:
        manager, bid = self.prepared()
        self.approve(manager, bid)
        before = (self.hub / ".pipeline/accepted-v2.json").read_bytes()
        original = (self.shared / "chat/scripts/pchat").read_bytes()
        self.drift()
        message = "Shared chat inputs changed after batch validation; cancel and prepare again"
        with self.assertRaisesRegex(RuntimeError, message):
            manager.publish(bid)
        self.assertFalse((batch.batch_path(self.hub, bid) / "publishing.json").exists())
        self.assertEqual((self.hub / ".pipeline/accepted-v2.json").read_bytes(), before)
        # The same bytes restored: the same batch publishes.
        (self.shared / "chat/scripts/pchat").write_bytes(original)
        manager.publish(bid)
        self.assertIn("published", manager.status(bid))

    def test_rc1_06a_cancel_after_a_refused_publication_strands_nothing(self) -> None:
        manager, bid = self.prepared("strand")
        self.approve(manager, bid)
        self.drift()
        with self.assertRaisesRegex(RuntimeError, "Shared chat inputs changed"):
            manager.publish(bid)
        manager.cancel(bid, "shared chat inputs changed")
        self.assertIn("cancelled", manager.status(bid))
        self.assertNotIn("strand", pointer.read_pointer(self.hub).get("submissions", []))
        again = batch.Manager(self.hub, self.passing)
        new_bid = again.prepare()
        self.approve(again, new_bid, "rc1-second")
        again.publish(new_bid)
        self.assertEqual(pointer.read_pointer(self.hub)["submissions"], ["strand"])

    def refused_ended(self, manager: batch.Manager, bid: str, record: str) -> None:
        """A batch that has `record` is refused, and publication writes nothing."""
        directory = batch.batch_path(self.hub, bid)
        before = (self.hub / ".pipeline/accepted-v2.json").read_bytes()
        with self.assertRaisesRegex(RuntimeError, rf"{bid} has {re.escape(record)}.*prepare a new"):
            manager.publish(bid)
        self.assertEqual((self.hub / ".pipeline/accepted-v2.json").read_bytes(), before)
        self.assertFalse((directory / "publishing.json").exists())
        self.assertFalse((directory / "published.json").exists())

    def test_an_approved_batch_that_was_cancelled_is_not_published(self) -> None:
        manager, bid = self.prepared("cancelled-member")
        self.approve(manager, bid)
        manager.cancel(bid, "changed my mind")
        self.assertIn("approved", manager.status(bid))
        self.refused_ended(manager, bid, "cancelled.json")

    def test_an_approved_batch_that_was_rejected_without_blame_is_not_published(self) -> None:
        manager, bid = self.prepared("rejected-member")
        self.approve(manager, bid)
        self.integration_receipt(bid, "second-review", verdict="rejected")
        manager.reject(bid, [])
        self.assertIn("approved", manager.status(bid))
        self.refused_ended(manager, bid, "rejected.json")

    def test_a_batch_whose_validation_failed_is_not_published(self) -> None:
        self.submission("failing")

        def failing(repo: Path, log: Path, fd: int) -> bool:
            log.write_text("failed")
            return False

        manager = batch.Manager(self.hub, failing)
        with self.assertRaisesRegex(RuntimeError, "No submission group passed full CI"):
            manager.prepare()
        (directory,) = (self.hub / ".pipeline/batches").glob("*/")
        self.assertFalse((directory / "validated.json").exists())
        self.refused_ended(manager, directory.name, "failed.json")

    def test_a_cancel_that_meets_the_intent_only_at_its_locks_is_refused(self) -> None:
        manager, bid = self.prepared("raced")
        self.approve(manager, bid)
        interrupted = batch.Manager(
            self.hub, self.passing, hook=self.crash_at("after_publish_intent")
        )
        real_ci = locks.ci

        def publish_first(hub: Path) -> contextlib.AbstractContextManager[int]:
            # cancel has looked for the intent and holds no lock yet.
            with self.assertRaisesRegex(RuntimeError, "injected after_publish_intent"):
                interrupted.publish(bid)
            return real_ci(hub)

        with (
            mock.patch.object(locks, "ci", publish_first),
            self.assertRaisesRegex(RuntimeError, "Cannot cancel after publication intent"),
        ):
            manager.cancel(bid, "too late")
        self.assertFalse((batch.batch_path(self.hub, bid) / "cancelled.json").exists())
        manager.publish(bid)
        self.assertIn("published", manager.status(bid))

    def test_rc1_07_publication_refuses_a_passing_receipt_that_binds_nothing(self) -> None:
        manager, bid = self.prepared()
        self.unbind(bid)
        self.approve(manager, bid)
        with self.assertRaisesRegex(
            RuntimeError, "Batch CI receipt does not bind shared chat inputs; prepare again"
        ):
            manager.publish(bid)
        self.assertFalse((batch.batch_path(self.hub, bid) / "publishing.json").exists())

    def test_rc1_11_recovery_after_the_pointer_write_never_checks_shared_inputs(self) -> None:
        # (a) the introducing batch: an unbound receipt, first published by the old controller.
        manager, bid = self.prepared("introducing")
        self.unbind(bid)
        self.approve(manager, bid)
        with (
            mock.patch.object(batch.Manager, "_require_bound"),
            self.assertRaisesRegex(RuntimeError, "injected after_pointer_write"),
        ):
            batch.Manager(self.hub, hook=self.crash_at("after_pointer_write")).publish(bid)
        self.assertIn("introducing", pointer.read_pointer(self.hub)["submissions"])
        self.drift()
        batch.Manager(self.hub).publish(bid)
        self.assertIn("published", manager.status(bid))
        self.assertTrue((batch.batch_path(self.hub, bid) / "published.json").exists())

    def test_rc1_11b_a_bound_batch_recovers_although_the_shared_inputs_changed(self) -> None:
        manager, bid = self.prepared("bound-crash")
        self.approve(manager, bid)
        with self.assertRaisesRegex(RuntimeError, "injected after_pointer_write"):
            batch.Manager(self.hub, hook=self.crash_at("after_pointer_write")).publish(bid)
        self.drift()
        batch.Manager(self.hub).publish(bid)
        intent = json.loads((batch.batch_path(self.hub, bid) / "publishing.json").read_bytes())
        self.assertEqual(
            (self.hub / ".pipeline/accepted-v2.json").read_bytes(), intent["pointer"].encode()
        )
        self.assertTrue((batch.batch_path(self.hub, bid) / "published.json").exists())

    def test_rc1_11c_recovery_completes_after_a_verified_docs_publication(self) -> None:
        manager, bid = self.prepared("docs-crash")
        self.approve(manager, bid)
        with self.assertRaisesRegex(RuntimeError, "injected after_pointer_write"):
            batch.Manager(self.hub, hook=self.crash_at("after_pointer_write")).publish(bid)
        intent = json.loads((batch.batch_path(self.hub, bid) / "publishing.json").read_bytes())
        copy = self.accepted_clone("rc1-docs")
        (copy / "README.md").write_text("docs after the crash\n")
        did = docsqueue.Queue(self.hub).capture(copy, "Docs after the crash", ["README.md"])
        self.assertEqual(self.docs_row(did)["state"], "pending")
        with mock.patch.object(docsqueue, "_active", return_value=None):
            docsqueue.Queue(self.hub).flush()
        current = (self.hub / ".pipeline/accepted-v2.json").read_bytes()
        self.assertNotEqual(current, intent["pointer"].encode())
        self.assertTrue(docsqueue.is_docs_descendant(self.hub, current, intent["pointer"].encode()))
        self.drift()
        batch.Manager(self.hub).publish(bid)
        self.assertTrue((batch.batch_path(self.hub, bid) / "published.json").exists())
        self.assertIn("docs-crash", pointer.read_pointer(self.hub)["submissions"])

    def test_rc1_12_a_written_intent_is_completed_without_the_freshness_check(self) -> None:
        manager, bid = self.prepared("intent-written")
        self.approve(manager, bid)
        with self.assertRaisesRegex(RuntimeError, "injected after_publish_intent"):
            batch.Manager(self.hub, hook=self.crash_at("after_publish_intent")).publish(bid)
        with self.assertRaisesRegex(RuntimeError, "Cannot cancel after publication intent"):
            manager.cancel(bid, "too late")
        self.drift()
        batch.Manager(self.hub).publish(bid)
        self.assertTrue((batch.batch_path(self.hub, bid) / "published.json").exists())
        self.assertIn("intent-written", pointer.read_pointer(self.hub)["submissions"])

    def test_rc1_13_only_the_accepted_candidates_record_is_embedded(self) -> None:
        self.submission("alpha-good")
        self.submission("zeta-bad")
        shared = chatfix.expected_inputs(self.shared)
        seen = []

        def validate(repo: Path, log: Path, fd: int) -> bool:
            files = pipeline.files(repo)
            log.write_text("run\n")
            digest = pointer.canonical([log.name]).hex()[:64].ljust(64, "0")
            self.chat_inputs(log, {**shared, f"chat/ran-{log.stem}": digest})
            seen.append((log.name, "zeta-bad.txt" in files))
            return "zeta-bad.txt" not in files

        bid = batch.Manager(self.hub, validate).prepare()
        # The combined run failed, then alpha-good passed alone, then zeta-bad failed last.
        self.assertEqual([item[0] for item in seen][-1], f"{bid}-split-1.log")
        record = self.ci_receipt(bid)["chat_inputs"]
        self.assertIn(f"chat/ran-{bid}-split-0", record["files"])
        self.assertEqual(self.validated(bid)["members"], ["alpha-good"])
        self.assertTrue((self.hub / ".pipeline/quarantine/zeta-bad.json").exists())
        self.assertFalse((self.hub / ".pipeline/quarantine/alpha-good.json").exists())

    def test_rc1_13a_an_invalid_record_is_a_recording_failure_not_a_patch_failure(self) -> None:
        self.submission("recorded")
        files = chatfix.expected_inputs(self.shared)
        good = chatfix.record_for(files)
        digest = next(iter(files.values()))
        cases = {
            "malformed json": "{not json",
            "not an object": json.dumps([good]),
            "aggregate mismatch": json.dumps({**good, "aggregate": "0" * 64}),
            "non-hex digest": json.dumps(
                chatfix.record_for({**files, "chat/x": "zz" + digest[2:]})
            ),
            "empty files": json.dumps(chatfix.record_for({})),
            "wrong schema": json.dumps({**good, "schema": 2}),
        }
        for label, text in cases.items():
            with self.subTest(label):

                def validate(repo: Path, log: Path, fd: int, text: str = text) -> bool:
                    log.write_text("ok")
                    log.with_suffix(".chat-inputs.json").write_text(text)
                    return True

                with self.assertRaisesRegex(RuntimeError, "chat inputs"):
                    batch.Manager(self.hub, validate).prepare()
                self.assertEqual(list((self.hub / ".pipeline/quarantine").glob("*.json")), [])

    def test_rc1_13b_record_keys_that_are_not_relative_input_paths_fail_the_recording(self) -> None:
        self.submission("keyed")
        files = chatfix.expected_inputs(self.shared)
        digest = next(iter(files.values()))
        for index, key in enumerate(("/outside", "../escape", "chat/../../escape")):
            with self.subTest(key):
                known = {path.name for path in (self.hub / ".pipeline/batches").glob("*/")}

                def validate(repo: Path, log: Path, fd: int, key: str = key) -> bool:
                    log.write_text("ok")
                    chatfix.write_record(
                        log.with_suffix(".chat-inputs.json"), {**files, key: digest}
                    )
                    return True

                def queue_docs(point: str, index: int = index, **_: object) -> None:
                    if point == "after_validating":
                        copy = self.accepted_clone(f"rc1-keyed-docs-{index}")
                        (copy / "README.md").write_text(f"docs during rejected record {index}\n")
                        self.queued = docsqueue.Queue(self.hub).capture(
                            copy, "Queued", ["README.md"]
                        )

                with self.assertRaisesRegex(RuntimeError, "chat inputs"):
                    batch.Manager(self.hub, validate, hook=queue_docs).prepare()
                (directory,) = [
                    path
                    for path in (self.hub / ".pipeline/batches").glob("*/")
                    if path.name not in known
                ]
                failed = json.loads((directory / "failed.json").read_bytes())
                self.assertEqual(failed["reason"], "chat inputs not recorded")
                ci = json.loads((self.hub / ".pipeline/ci" / f"{directory.name}.json").read_bytes())
                self.assertFalse(ci["passed"])
                self.assertEqual(ci["reason"], "chat inputs not recorded")
                self.assertNotIn("chat_inputs", ci)
                quarantine = self.hub / ".pipeline/quarantine"
                self.assertFalse(quarantine.exists() and list(quarantine.glob("*.json")))
                self.assertEqual(self.docs_row(self.queued)["state"], "published")
        self.assertIn("keyed", {item["id"] for item in batch.Manager(self.hub).eligible()})


if __name__ == "__main__":
    unittest.main()
