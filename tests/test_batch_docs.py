"""Batch gate docs queue, orphan handling and metadata integrity."""

import json
import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import pipeline
from batch_fix import BatchGateBase
from gate import (
    batch,
    docsqueue,
    pointer,
)
from gate.records import (
    DocsEntry,
)


class BatchGateDocs(BatchGateBase):
    def test_g1_sync_delivers_pending_docs_and_followup_capture_queues_behind_them(self) -> None:
        self.hold()
        first = self.queue_docs("g1-first", {"README.md": "first\n"})
        row = self.docs_row(first)
        self.assertEqual(row["state"], "pending")
        reader = self.accepted_clone("g1-reader")
        docsqueue.sync(reader, self.hub)
        docsqueue.sync(reader, self.hub)
        self.assertTrue(set(row["hashes"]) <= pipeline.hashes(reader))
        self.assertEqual((reader / "README.md").read_text(), "first\n")
        pipeline.clean(reader)
        (reader / "README.md").write_text("first\nsecond\n")
        second = docsqueue.Queue(self.hub).capture(reader, "second", ["README.md"])
        followup = self.docs_row(second)
        self.assertEqual(followup["state"], "pending")
        self.assertTrue(set(row["hashes"]) < set(followup["hashes"]))

    def test_g1_sync_skips_conflict_and_blocked_entries_but_keeps_what_a_copy_has(self) -> None:
        base_lines = self.queue_docs("g1-lines", {"README.md": "one\ntwo\nthree\n"})
        self.assertEqual(self.docs_row(base_lines)["state"], "published")
        hold = self.hold("G1-CONFLICT-HOLD")
        accepted_hashes = set(pointer.read_pointer(self.hub)["fingerprint"]["hashes"])
        winner = self.queue_docs("g1-winner", {"README.md": "winner\ntwo\nthree\n"})
        rivals: dict[str, DocsEntry] = {}
        for name, text in (
            ("D999999999999999999996", "rival\ntwo\nthree\n"),
            ("D999999999999999999997", "one\ntwo\nblocked\n"),
        ):
            repo = self.hub / ".pipeline/docs/captures" / name
            pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), repo, self.hub)
            (repo / "README.md").write_text(text)
            self.record(repo, name)
            rivals[name] = {
                "id": name,
                "state": "pending",
                "created": 1,
                "repo": str(repo),
                "hashes": sorted(pipeline.hashes(repo) - accepted_hashes),
                "files": ["README.md"],
                "fingerprint": pipeline.fingerprint(repo),
                "message": name,
            }
            pointer.atomic_bytes(
                self.hub / ".pipeline/docs" / f"{name}.json", pointer.canonical(rivals[name])
            )
        pointer.atomic_bytes(hold / "published.json", b"{}")
        self.assertEqual(docsqueue.Queue(self.hub).flush(), 1)
        self.assertEqual(self.docs_row(winner)["state"], "published")
        self.assertEqual(self.docs_row("D999999999999999999996")["state"], "conflict")
        self.assertEqual(self.docs_row("D999999999999999999997")["state"], "blocked")
        self.hold("G1-LIVE-HOLD")
        live = self.queue_docs("g1-live", {"docs/live.md": "live\n"})
        live_hashes = set(self.docs_row(live)["hashes"])

        fresh = self.accepted_clone("g1-fresh")
        docsqueue.sync(fresh, self.hub)
        have = pipeline.hashes(fresh)
        self.assertTrue(live_hashes <= have)
        self.assertFalse(set(rivals["D999999999999999999996"]["hashes"]) & have)
        self.assertFalse(set(rivals["D999999999999999999997"]["hashes"]) & have)
        pipeline.clean(fresh)

        holder = Path(self.temp.name) / "g1-holder"
        pipeline.clone(Path(rivals["D999999999999999999997"]["repo"]), holder, self.hub)
        docsqueue.sync(holder, self.hub)
        have = pipeline.hashes(holder)
        self.assertTrue(set(rivals["D999999999999999999997"]["hashes"]) <= have)
        self.assertTrue(live_hashes <= have)
        self.assertFalse(set(rivals["D999999999999999999996"]["hashes"]) & have)
        with self.assertRaisesRegex(RuntimeError, "ck docs resolve"):
            docsqueue.Queue(self.hub).capture(fresh, "blocked", ["README.md"])

    def test_g1_code_submission_excludes_queued_docs_and_refuses_dependencies(self) -> None:
        self.queue_docs("g1-seed", {"docs/seed.md": "seed\n"})
        self.hold()
        queued = self.queue_docs("g1-queued", {"README.md": "queued\n", "docs/sub/guide.md": "g\n"})
        queued_hashes = set(self.docs_row(queued)["hashes"])

        worker = self.accepted_clone("g1-code")
        docsqueue.sync(worker, self.hub)
        self.assertTrue(queued_hashes <= pipeline.hashes(worker))
        (worker / "code.txt").write_text("code\n")
        self.record(worker, "code only")
        manifest = self.submit_closure(worker)
        self.assertFalse(set(manifest["hashes"]) & queued_hashes)
        self.assertEqual(len(manifest["hashes"]), 1)
        self.assertEqual(manifest["files"], ["code.txt"])
        candidate = self.frozen_candidate(manifest)
        self.assertFalse(queued_hashes & pipeline.hashes(candidate))
        self.assertEqual((candidate / "README.md").read_text(), "base docs\n")
        self.assertFalse((candidate / "docs/sub").exists())

        dependent = self.accepted_clone("g1-dependent")
        docsqueue.sync(dependent, self.hub)
        (dependent / "docs/sub/helper.rs").write_text("fn main() {}\n")
        self.record(dependent, "code inside a queued directory")
        self.refused_submit(dependent, "depends on queued documentation")

        touching = self.accepted_clone("g1-touching")
        docsqueue.sync(touching, self.hub)
        (touching / "docs/new.md").write_text("new\n")
        self.record(touching, "ordinary docs in a closure")
        self.refused_submit(touching, "Ordinary documentation must use ck docs")

        only_docs = self.accepted_clone("g1-only-docs")
        docsqueue.sync(only_docs, self.hub)
        self.refused_submit(only_docs, "No new recorded changes")

    def test_g1_closure_replay_refuses_a_directory_renamed_to_docs_and_back(self) -> None:
        copy = self.accepted_clone("g1-rename-cycle")
        (copy / "assets").mkdir()
        (copy / "assets/guide.md").write_text("guide\n")
        self.record(copy, "add guide outside docs")
        pipeline.pijul(copy, "move", "assets", "docs")
        self.assertTrue(pipeline.doc_path("docs/guide.md") and (copy / "docs/guide.md").exists())
        self.record(copy, "rename assets to docs")
        pipeline.pijul(copy, "move", "docs", "assets")
        self.record(copy, "rename docs back")
        self.assertFalse((copy / "docs").exists())
        self.refused_submit(copy, "Ordinary documentation must use ck docs")

    def test_g1_closure_replay_refuses_directory_moves_through_docs(self) -> None:
        self.queue_docs("g1-seed", {"docs/seed.md": "seed\n"})
        into = self.accepted_clone("g1-move-in")
        (into / "assets").mkdir()
        (into / "assets/guide.md").write_text("guide\n")
        self.record(into, "add guide outside docs")
        pipeline.pijul(into, "move", "assets", "docs/assets")
        self.record(into, "move guide into docs")
        pipeline.pijul(into, "move", "docs/assets", "assets")
        self.record(into, "move guide back out")
        self.assertFalse((into / "docs/assets").exists())
        self.refused_submit(into, "Ordinary documentation must use ck docs")

        cycle = self.accepted_clone("g1-move-cycle")
        (cycle / "assets").mkdir()
        (cycle / "assets/guide.md").write_text("guide\n")
        self.record(cycle, "add guide outside docs")
        pipeline.pijul(cycle, "move", "assets/guide.md", "docs/guide.md")
        self.record(cycle, "move guide into docs")
        pipeline.pijul(cycle, "move", "docs/guide.md", "assets/guide.md")
        self.record(cycle, "move guide back out")
        self.refused_submit(cycle, "Ordinary documentation must use ck docs")

        out = self.accepted_clone("g1-move-out")
        pipeline.pijul(out, "move", "docs/seed.md", "assets-seed.md")
        self.record(out, "move docs out")
        self.refused_submit(out, "Ordinary documentation must use ck docs")

        reverted = self.accepted_clone("g1-readme-revert")
        (reverted / "README.md").write_text("edited\n")
        self.record(reverted, "edit README")
        (reverted / "README.md").write_text("base docs\n")
        self.record(reverted, "revert README")
        self.refused_submit(reverted, "Ordinary documentation must use ck docs")

        legitimate = self.accepted_clone("g1-move-code")
        (legitimate / "src").mkdir()
        (legitimate / "src/a.rs").write_text("a\n")
        self.record(legitimate, "add code")
        pipeline.pijul(legitimate, "move", "src", "lib")
        self.record(legitimate, "move code")
        manifest = self.submit_closure(legitimate)
        self.assertEqual(manifest["files"], ["lib/a.rs"])

    def test_g1_closure_replay_refuses_a_permission_only_docs_change(self) -> None:
        alone = self.accepted_clone("g1-chmod-docs")
        (alone / "README.md").chmod(0o755)
        self.record(alone, "make README executable")
        self.refused_submit(alone, "Ordinary documentation must use ck docs")

    def test_g1_closure_replay_refuses_a_docs_executable_bit_set_and_cleared(self) -> None:
        cycle = self.accepted_clone("g1-chmod-cycle")
        (cycle / "README.md").chmod(0o755)
        self.record(cycle, "make README executable")
        (cycle / "README.md").chmod(0o644)
        self.record(cycle, "make README plain again")
        (cycle / "code.txt").write_text("code\n")
        self.record(cycle, "add code")
        self.refused_submit(cycle, "Ordinary documentation must use ck docs")

    def test_g1_closure_replay_allows_a_permission_change_to_code(self) -> None:
        code = self.accepted_clone("g1-chmod-code")
        (code / "code.txt").write_text("code\n")
        self.record(code, "add code")
        (code / "code.txt").chmod(0o755)
        self.record(code, "make code executable")
        manifest = self.submit_closure(code)
        self.assertEqual(manifest["files"], ["code.txt"])

    def test_g1_partially_published_prefix_keeps_accepted_prerequisites_legitimate(self) -> None:
        hold = self.hold()
        first = self.queue_docs("g1-d1", {"docs/guide.md": "d1\n"})
        first_row = self.docs_row(first)
        source = self.accepted_clone("g1-d2")
        pipeline.pull(source, Path(first_row["repo"]), first_row["hashes"])
        second = self.queue_docs(
            "g1-d2", {"docs/guide.md": "d2\n", "docs/sub/page.md": "p\n"}, source
        )
        pointer.atomic_bytes(hold / "published.json", b"{}")

        def interrupt(point: str, *, entry: DocsEntry, **_: object) -> None:
            if point == "after_ack" and entry["id"] == first:
                raise RuntimeError("interrupted after D1")

        with self.assertRaisesRegex(RuntimeError, "interrupted after D1"):
            docsqueue.Queue(self.hub, hook=interrupt).flush()
        accepted = set(pointer.read_pointer(self.hub)["fingerprint"]["hashes"])
        second_row = self.docs_row(second)
        self.assertEqual(self.docs_row(first)["state"], "published")
        self.assertEqual(second_row["state"], "pending")
        self.assertTrue(set(first_row["hashes"]) <= accepted & set(second_row["hashes"]))
        outstanding = set(second_row["hashes"]) - accepted

        worker = self.accepted_clone("g1-prefix-code")
        docsqueue.sync(worker, self.hub)
        self.assertTrue(outstanding <= pipeline.hashes(worker))
        (worker / "docs/helper.rs").write_text("fn main() {}\n")
        self.record(worker, "code in the accepted docs directory")
        manifest = self.submit_closure(worker)
        self.assertFalse(set(manifest["hashes"]) & (outstanding | set(first_row["hashes"])))
        self.assertEqual(manifest["files"], ["docs/helper.rs"])
        candidate = self.frozen_candidate(manifest)
        self.assertEqual((candidate / "docs/guide.md").read_text(), "d1\n")
        self.assertFalse(outstanding & pipeline.hashes(candidate))
        self.assertFalse((candidate / "docs/sub").exists())

        dependent = self.accepted_clone("g1-prefix-dependent")
        docsqueue.sync(dependent, self.hub)
        (dependent / "docs/sub/x.rs").write_text("fn main() {}\n")
        self.record(dependent, "code inside D2's directory")
        self.refused_submit(dependent, "depends on queued documentation")

    def test_single_01_a_one_member_batch_publishes_without_a_batch_receipt(self) -> None:
        manager, bid = self.single_batch("solo")
        directory = batch.batch_path(self.hub, bid)
        before = manager.status(bid)
        self.assertEqual(before["publication_basis"], "single-submission")
        self.assertNotIn("publication_basis_reason", before)
        self.assertFalse((directory / "approved.json").exists())
        manager.publish(bid)
        written = json.loads((self.hub / ".pipeline/accepted-v2.json").read_bytes())
        integration = written["integration"]
        self.assertEqual(integration["basis"], "single-submission")
        self.assertEqual(integration["batch"], bid)
        self.assertEqual(integration["submission"], "solo")
        self.assertEqual(integration["submission_receipts"], ["review-solo"])
        self.assertEqual(integration["receipts"], [])
        self.assertEqual(integration["timing"]["slowest_step"], "unittest-check")
        self.assertEqual(integration["timing"]["slowest_seconds"], 96.0)
        self.assertNotIn("bound", integration["timing"])
        self.assertNotIn("margin", integration["timing"])
        self.assertEqual(integration["timing"]["log_sha256"], self.validated(bid)["ci_log_sha256"])
        self.assertIn("solo", written["submissions"])
        published = json.loads((directory / "published.json").read_bytes())
        self.assertEqual(published["basis"], "single-submission")
        self.assertEqual(manager.status(bid)["publication_basis"], "single-submission")
        self.assertFalse((directory / "approved.json").exists())

    def test_single_02_two_members_still_need_an_integration_review(self) -> None:
        self.single_submission("left")
        self.single_submission("right")
        manager = batch.Manager(self.hub, self.timed())
        bid = manager.prepare()
        self.assertEqual(manager.status(bid)["publication_basis"], "integration-review")
        self.refused_single(manager, bid, "exactly one member")
        self.integration_receipt(bid, "two-members")  # the integration path is unchanged
        manager.approve(bid)
        manager.publish(bid)
        published = json.loads((batch.batch_path(self.hub, bid) / "published.json").read_bytes())
        self.assertEqual(published["basis"], "integration-review")
        integration = json.loads((self.hub / ".pipeline/accepted-v2.json").read_bytes())[
            "integration"
        ]
        self.assertNotIn("basis", integration)  # the pointer keeps today's form on this path
        self.assertEqual(integration["receipts"], ["two-members"])

    def test_single_03_a_candidate_that_differs_from_its_capture_needs_a_review(self) -> None:
        self.single_submission("first")
        first = batch.Manager(self.hub, self.timed())
        first_bid = first.prepare()
        self.single_submission("late")  # made on the base that the first batch is about to move
        self.integration_receipt(first_bid, "first-integration")
        first.approve(first_bid)
        first.publish(first_bid)
        manager = batch.Manager(self.hub, self.timed())
        bid = manager.prepare()
        self.assertEqual(self.validated(bid)["members"], ["late"])
        self.assertEqual(manager.status(bid)["publication_basis"], "integration-review")
        self.refused_single(manager, bid, "differs from the member's capture")

    def test_single_04_the_base_advancing_after_validation_is_still_refused(self) -> None:
        manager, bid = self.single_batch("moved")
        state = pointer.read_pointer(self.hub)
        advanced = {**state, "submissions": [*state.get("submissions", []), "elsewhere"]}
        advanced.pop("_pointer_path", None)
        pointer.atomic_bytes(self.hub / ".pipeline/accepted-v2.json", pointer.canonical(advanced))
        with self.assertRaisesRegex(RuntimeError, "base advanced"):
            manager.publish(bid)
        self.assertFalse((batch.batch_path(self.hub, bid) / "publishing.json").exists())

    def test_single_05_a_revoked_or_missing_submission_review_needs_a_review(self) -> None:
        manager, bid = self.single_batch("revoked")
        self.revoke("review-revoked")
        self.refused_single(manager, bid, "AI review receipts alone")
        # Unknown authors need both families; losing one of them is losing coverage.
        self.single_submission("raw", raw=True, review=False)
        self.review_as("raw", "claude", "raw-claude", rid="raw-claude")
        codex = self.review_as("raw", "codex", "raw-codex", rid="raw-codex")
        self.assertIn("raw", self.eligible_ids())
        self.retire(manager, bid, "revoked")
        second = batch.Manager(self.hub, self.timed())
        raw_bid = second.prepare()
        self.assertEqual(self.validated(raw_bid)["members"], ["raw"])
        self.assertEqual(second.status(raw_bid)["publication_basis"], "single-submission")
        self.revoke(codex)
        self.refused_single(second, raw_bid, "AI review receipts alone")

    def test_single_06_a_revised_spec_is_not_published(self) -> None:
        issue_id = self.new_issue("Single spec", approved=True)
        issue = self.store.show(issue_id)
        assert issue is not None
        self.single_submission(
            "spec-solo",
            issues=[
                {
                    "id": issue_id,
                    "revision": issue["revision"],
                    "spec_sha256": issue["spec_sha256"],
                }
            ],
        )
        manager = batch.Manager(self.hub, self.timed())
        bid = manager.prepare()
        revised = Path(self.temp.name) / "single-spec-r2.md"
        revised.write_text("spec r2\n")
        self.store.append_issue_event(issue_id, "spec", {}, revised.read_bytes())
        with self.assertRaisesRegex(RuntimeError, "no longer eligible"):
            manager.publish(bid)
        self.assertFalse((batch.batch_path(self.hub, bid) / "publishing.json").exists())

    def test_single_07_a_failed_or_altered_ci_receipt_is_not_published(self) -> None:
        manager, bid = self.single_batch("receipt")
        path = Path(self.validated(bid)["ci_receipt"])
        original = path.read_bytes()
        altered = json.loads(original)
        pointer.atomic_bytes(path, pointer.canonical({**altered, "recorded": 1}))
        with self.assertRaisesRegex(RuntimeError, "CI receipt changed"):
            manager.publish(bid)
        failed = {**altered, "passed": False}
        pointer.atomic_bytes(path, pointer.canonical(failed))
        record = batch.batch_path(self.hub, bid) / "validated.json"
        validated = json.loads(record.read_bytes())
        validated["ci_receipt_sha256"] = pointer.file_digest(path)
        pointer.atomic_bytes(record, pointer.canonical(validated))
        with self.assertRaisesRegex(RuntimeError, "CI receipt did not pass"):
            manager.publish(bid)
        self.assertFalse((batch.batch_path(self.hub, bid) / "publishing.json").exists())

    def test_single_08_a_rejected_batch_or_a_non_approving_batch_receipt_wins(self) -> None:
        manager, bid = self.single_batch("rejected-solo")
        self.assertEqual(manager.status(bid)["publication_basis"], "single-submission")
        self.integration_receipt(bid, "changes", verdict="rejected")
        self.assertEqual(manager.status(bid)["publication_basis"], "integration-review")
        self.refused_single(manager, bid, "not approved")

    def test_single_08b_a_rejected_batch_is_not_published(self) -> None:
        manager, bid = self.single_batch("rejected-batch")
        manager.reject(bid, [])
        self.refused_single(manager, bid, "rejected.json")

    def test_single_10_recovery_keeps_the_recorded_basis(self) -> None:
        # (a) the intent is written, the pointer is not: the conditions are verified again.
        _, bid = self.single_batch("intent-solo")
        with self.assertRaisesRegex(RuntimeError, "injected after_publish_intent"):
            batch.Manager(self.hub, hook=self.crash_at("after_publish_intent")).publish(bid)
        directory = batch.batch_path(self.hub, bid)
        intent_pointer = json.loads((directory / "publishing.json").read_bytes())["pointer"]
        self.assertEqual(json.loads(intent_pointer)["integration"]["basis"], "single-submission")
        self.revoke("review-intent-solo")  # the basis no longer holds
        before = (self.hub / ".pipeline/accepted-v2.json").read_bytes()
        with self.assertRaisesRegex(RuntimeError, "AI review receipts alone"):
            batch.Manager(self.hub).publish(bid)
        self.assertEqual((self.hub / ".pipeline/accepted-v2.json").read_bytes(), before)
        self.assertFalse((directory / "published.json").exists())

    def test_single_10a_an_intent_without_a_pointer_is_finished_on_the_same_basis(self) -> None:
        _, bid = self.single_batch("intent-ok")
        with self.assertRaisesRegex(RuntimeError, "injected after_publish_intent"):
            batch.Manager(self.hub, hook=self.crash_at("after_publish_intent")).publish(bid)
        batch.Manager(self.hub).publish(bid)
        directory = batch.batch_path(self.hub, bid)
        intent = json.loads((directory / "publishing.json").read_bytes())
        self.assertEqual(
            (self.hub / ".pipeline/accepted-v2.json").read_bytes(), intent["pointer"].encode()
        )
        published = json.loads((directory / "published.json").read_bytes())
        self.assertEqual(published["basis"], "single-submission")
        self.assertFalse((directory / "approved.json").exists())

    def test_single_10b_the_pointer_written_is_finished_without_the_eligibility_check(
        self,
    ) -> None:
        _, bid = self.single_batch("pointer-solo")
        with self.assertRaisesRegex(RuntimeError, "injected after_pointer_write"):
            batch.Manager(self.hub, hook=self.crash_at("after_pointer_write")).publish(bid)
        with mock.patch.object(
            batch.Manager, "eligible", side_effect=AssertionError("eligible() consulted")
        ):
            batch.Manager(self.hub).publish(bid)
        published = json.loads((batch.batch_path(self.hub, bid) / "published.json").read_bytes())
        self.assertEqual(published["basis"], "single-submission")

    def test_single_10c_recovery_after_a_docs_publication_keeps_checking_the_submission(
        self,
    ) -> None:
        _, bid = self.single_batch("docs-solo")
        with self.assertRaisesRegex(RuntimeError, "injected after_pointer_write"):
            batch.Manager(self.hub, hook=self.crash_at("after_pointer_write")).publish(bid)
        copy = self.accepted_clone("single-docs")
        (copy / "README.md").write_text("docs after the crash\n")
        docsqueue.Queue(self.hub).capture(copy, "Docs after the crash", ["README.md"])
        with mock.patch.object(docsqueue, "_active", return_value=None):
            docsqueue.Queue(self.hub).flush()
        # The submission review is read from the receipt rows: revoking it stops recovery ...
        self.revoke("review-docs-solo")
        with (
            mock.patch.object(
                batch.Manager, "eligible", side_effect=AssertionError("eligible() consulted")
            ),
            self.assertRaisesRegex(RuntimeError, "AI review receipts alone"),
        ):
            batch.Manager(self.hub).publish(bid)
        self.assertFalse((batch.batch_path(self.hub, bid) / "published.json").exists())

    def test_single_10d_recovery_after_a_docs_publication_completes_with_the_review(
        self,
    ) -> None:
        _, bid = self.single_batch("docs-ok")
        with self.assertRaisesRegex(RuntimeError, "injected after_pointer_write"):
            batch.Manager(self.hub, hook=self.crash_at("after_pointer_write")).publish(bid)
        copy = self.accepted_clone("single-docs-ok")
        (copy / "README.md").write_text("docs after the crash\n")
        docsqueue.Queue(self.hub).capture(copy, "Docs after the crash", ["README.md"])
        with mock.patch.object(docsqueue, "_active", return_value=None):
            docsqueue.Queue(self.hub).flush()
        with mock.patch.object(
            batch.Manager, "eligible", side_effect=AssertionError("eligible() consulted")
        ):
            batch.Manager(self.hub).publish(bid)
        published = json.loads((batch.batch_path(self.hub, bid) / "published.json").read_bytes())
        self.assertEqual(published["basis"], "single-submission")

    def test_single_10e_pre_write_recovery_accepts_legacy_bound_and_margin_intents(self) -> None:
        for suffix, field, value in (("bound", "bound", 270.0), ("margin", "margin", 28.125)):
            bid, raw = self._rewrite_single_intent_timing(f"intent-{suffix}", {field: value})
            batch.Manager(self.hub).publish(bid)
            directory = batch.batch_path(self.hub, bid)
            self.assertEqual((self.hub / ".pipeline/accepted-v2.json").read_bytes(), raw)
            published = json.loads((directory / "published.json").read_bytes())
            self.assertEqual(published["basis"], "single-submission")

    def test_single_10f_pre_write_recovery_refuses_legacy_intent_with_both_fields(self) -> None:
        self._assert_refuses_legacy_intent("intent-bad-both", {"bound": 270.0, "margin": 28.125})

    def test_single_10g_pre_write_recovery_refuses_legacy_intent_with_changed_timing(self) -> None:
        self._assert_refuses_legacy_intent(
            "intent-bad-changed", {"bound": 270.0, "slowest_seconds": 123.0}
        )

    def test_single_11_a_slow_step_still_publishes_without_an_integration_review(self) -> None:
        manager, bid = self.single_batch("slow", self.timed({"fmt": 1.0, "clippy": 300.0}))
        self.assertEqual(manager.status(bid)["publication_basis"], "single-submission")
        manager.publish(bid)
        written = json.loads((self.hub / ".pipeline/accepted-v2.json").read_bytes())
        timing = written["integration"]["timing"]
        self.assertEqual((timing["slowest_step"], timing["slowest_seconds"]), ("clippy", 300.0))
        self.assertNotIn("bound", timing)
        self.assertNotIn("margin", timing)

    def test_single_12_a_log_without_a_header_or_a_step_timing_needs_a_review(self) -> None:
        listed = "check: recipe full; watchdog 2700 s; steps fmt,ghost"
        for name, validator, reason in (
            ("no-header", self.timed(header="check: nothing here"), "no recipe header"),
            (
                "missing-step",
                self.timed({"fmt": 1.0}, header=listed),
                "no timing line for step ghost",
            ),
            (
                "no-summary",
                self.timed(summary=False),
                "does not end with the passing summary of the header's steps",
            ),
            (
                "quick-recipe",
                self.timed(header="check: recipe quick; watchdog 2700 s; steps fmt"),
                "not a full or planned run",
            ),
            (
                # CK-77: a planned check names itself `planned`, whatever groups it ran and however it
                # ends, and is never batch evidence.
                "planned-recipe",
                self.timed(header="check: recipe planned; watchdog 2700 s; steps fmt"),
                "which the header does not list",
            ),
        ):
            with self.subTest(name):
                manager, bid = self.single_batch(name, validator)
                self.refused_single(manager, bid, reason)
                self.retire(manager, bid, name)


if __name__ == "__main__":
    unittest.main()
