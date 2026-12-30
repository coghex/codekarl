"""Batch gate publishing, pointer advancement and post-publish hooks."""

import contextlib
import io
import json
import subprocess
import sys
import threading
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import pipeline
from batch_fix import BatchGateBase, complete_receipt
from gate import (
    batch,
    docs_orphans,
    docsqueue,
    locks,
    pointer,
    procscan,
    reviews,
)
from gate.records import (
    ManifestV2,
)


class BatchGatePublish(BatchGateBase):
    def test_c18_publish_refuses_a_recorded_candidate_mutation(self) -> None:
        self.submission("candidate-change")
        manager = batch.Manager(self.hub, self.passing)
        bid = manager.prepare()
        self.integration_receipt(bid)
        manager.approve(bid)
        before = (self.hub / ".pipeline/accepted-v2.json").read_bytes()
        candidate = Path(
            json.loads((batch.batch_path(self.hub, bid) / "validated.json").read_bytes())[
                "candidate"
            ]
        )
        (candidate / "source.txt").write_text("tampered candidate\n")
        self.record(candidate, "Tamper candidate")
        with self.assertRaisesRegex(RuntimeError, "candidate fingerprint changed"):
            manager.publish(bid)
        self.assertEqual((self.hub / ".pipeline/accepted-v2.json").read_bytes(), before)

    def test_c18_publish_refuses_base_advance_after_review(self) -> None:
        self.submission("base-advance")
        manager = batch.Manager(self.hub, self.passing)
        bid = manager.prepare()
        self.integration_receipt(bid, "base-advance-integration")
        manager.approve(bid)
        docs_source = Path(self.temp.name) / "docs-before-publish"
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), docs_source, self.hub)
        (docs_source / "README.md").write_text("advance base\n")
        did = docsqueue.Queue(self.hub).capture(docs_source, "advance", ["README.md"])
        pointer.atomic_bytes(
            batch.batch_path(self.hub, bid) / "cancelled.json",
            pointer.canonical({"reason": "advance fixture"}),
        )
        self.assertEqual(docsqueue.Queue(self.hub).flush(), 1)
        self.assertEqual(
            json.loads((self.hub / ".pipeline/docs" / f"{did}.json").read_bytes())["state"],
            "published",
        )
        with self.assertRaisesRegex(RuntimeError, "base advanced"):
            manager.publish(bid)

    def test_c18_publish_refuses_revoked_integration_receipt(self) -> None:
        self.submission("revoked-integration")
        manager = batch.Manager(self.hub, self.passing)
        bid = manager.prepare()
        self.integration_receipt(bid, "integration-to-revoke")
        manager.approve(bid)
        self.store.write(
            self.store.repo / "events/revoke-integration.json",
            pointer.canonical(
                {"kind": "revocation", "review": "integration-to-revoke", "reason": "fixture"}
            ),
            "Revoke integration fixture",
        )
        with self.assertRaisesRegex(RuntimeError, "fresh independent integration review"):
            manager.publish(bid)

    def test_c18_spec_revision_after_approval_makes_member_ineligible(self) -> None:
        spec = Path(self.temp.name) / "issue-spec.md"
        spec.write_text("spec r1\n")
        with mock.patch(
            "gate.meta._authors",
            return_value=[{"identity": "author", "session": "author-session", "family": "codex"}],
        ):
            issue_id = self.store.new_issue("Spec issue", "task", "P2", spec)
        issue = self.store.show(issue_id)
        assert issue is not None
        self.store.write(
            self.store.repo / "reviews/spec-approval.json",
            pointer.canonical(
                complete_receipt(
                    {
                        "id": "spec-approval",
                        "kind": "spec",
                        "subject": reviews.subject_for_spec(issue),
                        "verdict": "approved",
                        "reviewer": {
                            "identity": "claude-reviewer",
                            "session": "spec-reviewer",
                            "role": "reviewer",
                            "class": "A",
                            "family": "claude",
                            "effort": "high",
                        },
                    }
                )
            ),
            "Approve spec fixture",
        )
        manifest = self.submission("spec-bound")
        manifest["issues"] = [
            {"id": issue_id, "revision": issue["revision"], "spec_sha256": issue["spec_sha256"]}
        ]
        manifest_path = self.hub / ".pipeline/queue/spec-bound.json"
        pointer.atomic_bytes(manifest_path, pointer.canonical(manifest))
        subject = reviews.subject_for_submission(manifest_path, manifest)
        self.store.write(
            self.store.repo / "reviews/spec-bound.json",
            pointer.canonical(
                complete_receipt(
                    {
                        "id": "spec-bound-review",
                        "kind": "submission",
                        "subject": subject,
                        "verdict": "approved",
                        "reviewer": {
                            "identity": "claude-reviewer",
                            "session": "submission-reviewer",
                            "role": "reviewer",
                            "class": "A",
                            "family": "claude",
                            "effort": "high",
                        },
                    }
                )
            ),
            "Review spec-bound submission",
        )
        manager = batch.Manager(self.hub, self.passing)
        bid = manager.prepare()
        self.integration_receipt(bid, "spec-bound-integration")
        manager.approve(bid)
        revised = Path(self.temp.name) / "issue-spec-r2.md"
        revised.write_text("spec r2\n")
        self.store.append_issue_event(issue_id, "spec", {}, revised.read_bytes())
        with self.assertRaisesRegex(RuntimeError, "no longer eligible"):
            manager.publish(bid)

    def test_c18_spec_edit_waits_for_publish_locks_then_invalidates_next_member(self) -> None:
        spec = Path(self.temp.name) / "locked-spec.md"
        spec.write_text("locked spec r1\n")
        with mock.patch(
            "gate.meta._authors",
            return_value=[{"identity": "author", "session": "author-session", "family": "codex"}],
        ):
            issue_id = self.store.new_issue("Locked issue", "task", "P2", spec)
        issue = self.store.show(issue_id)
        assert issue is not None
        self.store.write(
            self.store.repo / "reviews/locked-spec.json",
            pointer.canonical(
                complete_receipt(
                    {
                        "id": "locked-spec",
                        "kind": "spec",
                        "subject": reviews.subject_for_spec(issue),
                        "verdict": "approved",
                        "reviewer": {
                            "identity": "claude-reviewer",
                            "session": "locked-spec-reviewer",
                            "role": "reviewer",
                            "class": "A",
                            "family": "claude",
                            "effort": "high",
                        },
                    }
                )
            ),
            "Approve locked spec",
        )

        def bound_submission(name: str) -> ManifestV2:
            manifest = self.submission(name)
            manifest["issues"] = [
                {"id": issue_id, "revision": issue["revision"], "spec_sha256": issue["spec_sha256"]}
            ]
            path = self.hub / ".pipeline/queue" / f"{name}.json"
            pointer.atomic_bytes(path, pointer.canonical(manifest))
            self.store.write(
                self.store.repo / "reviews" / f"{name}-bound.json",
                pointer.canonical(
                    complete_receipt(
                        {
                            "id": f"{name}-bound",
                            "kind": "submission",
                            "subject": reviews.subject_for_submission(path, manifest),
                            "verdict": "approved",
                            "reviewer": {
                                "identity": "claude-reviewer",
                                "session": f"{name}-reviewer",
                                "role": "reviewer",
                                "class": "A",
                                "family": "claude",
                                "effort": "high",
                            },
                        }
                    )
                ),
                f"Review {name}",
            )
            return manifest

        bound_submission("locked-first")
        manager = batch.Manager(self.hub, self.passing)
        bid = manager.prepare()
        self.integration_receipt(bid, "locked-integration")
        manager.approve(bid)
        second = bound_submission("locked-second")
        edit_started = threading.Event()
        edit_done = threading.Event()
        edit_errors: list[Exception] = []
        editor_thread: dict[str, threading.Thread] = {}
        original_meta_lock = locks.meta

        def observed_meta_lock(repo: Path) -> object:
            if threading.current_thread() is editor_thread.get("thread"):
                edit_started.set()
            return original_meta_lock(repo)

        revised = Path(self.temp.name) / "locked-spec-r2.md"
        revised.write_text("locked spec r2\n")

        def edit_spec() -> None:
            try:
                self.store.append_issue_event(issue_id, "spec", {}, revised.read_bytes())
            except Exception as error:  # pragma: no cover - surfaced below
                edit_errors.append(error)
            finally:
                edit_done.set()

        def publish_hook(point: str, **_: object) -> None:
            if point != "before_publish_intent":
                return
            editor_thread["thread"] = threading.Thread(target=edit_spec)
            editor_thread["thread"].start()
            self.assertTrue(edit_started.wait(2))
            self.assertFalse(edit_done.is_set())

        with mock.patch.object(locks, "meta", observed_meta_lock):
            batch.Manager(self.hub, hook=publish_hook).publish(bid)
        editor_thread["thread"].join()
        self.assertEqual(edit_errors, [])
        self.assertTrue(edit_done.is_set())
        self.assertNotIn(second["id"], {item["id"] for item in manager.eligible()})

    def test_c17_rejection_quarantines_only_blame_and_drains_queued_docs(self) -> None:
        self.submission("blamed")
        self.submission("unblamed")
        manager = batch.Manager(self.hub, self.passing)
        bid = manager.prepare()
        source = Path(self.temp.name) / "rejection-docs"
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), source, self.hub)
        (source / "README.md").write_text("docs survive rejection\n")
        did = docsqueue.Queue(self.hub).capture(source, "Docs during rejected batch", ["README.md"])
        manager.reject(bid, ["blamed"])
        self.assertTrue((self.hub / ".pipeline/quarantine/blamed.json").exists())
        self.assertFalse((self.hub / ".pipeline/quarantine/unblamed.json").exists())
        row = json.loads((self.hub / ".pipeline/docs" / f"{did}.json").read_bytes())
        self.assertEqual(row["state"], "published")
        accepted = pointer.read_pointer(self.hub)
        self.assertIn("README.md", accepted["fingerprint"]["files"])
        self.assertNotIn("blamed", accepted["submissions"])

    def test_ck527_orphans_recover_and_publish_once(self) -> None:
        for mode in ("legacy", "partial", "renamed", "receipt"):
            with self.subTest(mode=mode):
                hold = self.hold(f"HOLD-{mode}")
                did = self.queue_docs(f"ck527-{mode}", {"README.md": f"{mode} docs\n"})
                pointer.atomic_bytes(hold / "published.json", b"{}")
                checkpoints = self.hub / ".pipeline/checkpoints"
                final = checkpoints / f"docs-{did}"
                if mode in ("legacy", "partial"):
                    orphan = (
                        final if mode == "legacy" else checkpoints / f".partial-docs-{did}-abcd"
                    )
                    (orphan / ".pijul").mkdir(parents=True)
                else:

                    def interrupt(point: str, *, variant: str = mode, **_: object) -> None:
                        if point == (
                            "after_candidate_rename" if variant == "renamed" else "after_receipt"
                        ):
                            raise RuntimeError("simulated interruption")

                    with self.assertRaisesRegex(RuntimeError, "simulated interruption"):
                        docsqueue.Queue(self.hub, hook=interrupt).flush()
                    self.assertTrue(final.is_dir())
                with contextlib.redirect_stdout(io.StringIO()) as log:
                    self.assertEqual(docsqueue.Queue(self.hub).flush(), 1)
                self.assertIn("moved orphan", log.getvalue())
                self.assertEqual(self.docs_row(did)["state"], "published")
                published = pointer.read_pointer(self.hub)
                receipt = json.loads(
                    (self.hub / ".pipeline/docs/receipts" / f"{did}.json").read_text()
                )
                self.assertEqual(receipt["fingerprint"], published["fingerprint"])
                journals = [
                    json.loads(path.read_text())
                    for path in (self.hub / ".pipeline/docs/journal").glob("*.json")
                ]
                self.assertEqual(sum(did in journal["entries"] for journal in journals), 1)
                self.assertEqual(
                    (Path(published["repo"]) / "README.md").read_text(),
                    f"{mode} docs\n",
                )
                self.assertEqual(docsqueue.Queue(self.hub).flush(), 0)

    def test_ck527_interrupted_staging_has_no_final_candidate(self) -> None:
        hold = self.hold("CK527-STAGING")
        did = self.queue_docs("ck527-staging", {"README.md": "staging\n"})
        pointer.atomic_bytes(hold / "published.json", b"{}")

        def interrupt_clone(_source: Path, checkout: Path, _hub: Path) -> None:
            self.assertRegex(checkout.parent.name, rf"^\.partial-docs-{did}-[0-9a-f]+$")
            self.assertEqual(list(checkout.parent.iterdir()), [])
            (checkout / ".pijul").mkdir(parents=True)
            raise RuntimeError("interrupted during clone")

        with (
            mock.patch.object(pipeline, "clone", side_effect=interrupt_clone),
            self.assertRaisesRegex(RuntimeError, "interrupted during clone"),
        ):
            docsqueue.Queue(self.hub).flush()
        checkpoints = self.hub / ".pipeline/checkpoints"
        self.assertFalse((checkpoints / f"docs-{did}").exists())
        staging = list(checkpoints.glob(f".partial-docs-{did}-*"))
        self.assertEqual(len(staging), 1)
        self.assertTrue((staging[0] / "checkout/.pijul").is_dir())
        self.assertEqual(docsqueue.Queue(self.hub).flush(), 1)

    def test_ck527_orphan_inspection_failure_keeps_every_candidate(self) -> None:
        hold = self.hold("CK527-INSPECT")
        did = self.queue_docs("ck527-inspect", {"README.md": "inspect\n"})
        pointer.atomic_bytes(hold / "published.json", b"{}")
        orphan = self.hub / ".pipeline/checkpoints" / f"docs-{did}"
        orphan.mkdir()
        with (
            mock.patch.object(
                procscan, "users_of_except_fds", side_effect=RuntimeError("unavailable")
            ),
            self.assertRaisesRegex(RuntimeError, "process inspection failed"),
        ):
            docsqueue.Queue(self.hub).flush()
        self.assertTrue(orphan.is_dir())
        self.assertEqual(self.docs_row(did)["state"], "pending")

    def test_ck527_blocked_replay_recovers_but_unresolved_conflict_keeps_orphan(self) -> None:
        hold = self.hold("CK527-BLOCKED")
        earlier = self.queue_docs("ck527-conflict", {"README.md": "conflict\n"})
        source = self.accepted_clone("ck527-dependent-base")
        prior = self.docs_row(earlier)
        self.assertEqual(pipeline.pull(source, Path(prior["repo"]), prior["hashes"]), [])
        later = self.queue_docs("ck527-dependent", {"README.md": "replayed\n"}, source)
        root = self.hub / ".pipeline/docs"
        for did, state in ((earlier, "conflict"), (later, "blocked")):
            row = self.docs_row(did)
            row["state"] = state
            pointer.atomic_bytes(root / f"{did}.json", pointer.canonical(row))
        orphan = self.hub / ".pipeline/checkpoints" / f"docs-{later}"
        orphan.mkdir()
        pointer.atomic_bytes(hold / "published.json", b"{}")
        self.assertEqual(docsqueue.Queue(self.hub).flush(), 0)
        self.assertTrue(orphan.is_dir())
        row = self.docs_row(earlier)
        row["state"] = "resolved-by D123"
        pointer.atomic_bytes(root / f"{earlier}.json", pointer.canonical(row))

        def interrupt(point: str, **_: object) -> None:
            if point == "after_candidate_rename":
                raise RuntimeError("interrupted replay")

        with self.assertRaisesRegex(RuntimeError, "interrupted replay"):
            docsqueue.Queue(self.hub, hook=interrupt).flush()
        self.assertEqual(self.docs_row(later)["state"], "blocked")
        self.assertEqual(docsqueue.Queue(self.hub).flush(), 1)
        self.assertEqual(self.docs_row(later)["state"], "published")
        self.assertEqual(
            (Path(pointer.read_pointer(self.hub)["repo"]) / "README.md").read_text(), "replayed\n"
        )
        self.assertEqual(docsqueue.Queue(self.hub).flush(), 0)

    def test_ck527_blocked_replay_journal_finishes_without_replaying_twice(self) -> None:
        hold = self.hold("CK527-BLOCKED-JOURNAL")
        did = self.queue_docs("ck527-blocked-journal", {"README.md": "one replay\n"})
        following = self.queue_docs("ck527-after-journal", {"docs/after.md": "after\n"})
        entry = self.docs_row(did)
        entry["state"] = "blocked"
        pointer.atomic_bytes(self.hub / ".pipeline/docs" / f"{did}.json", pointer.canonical(entry))
        pointer.atomic_bytes(hold / "published.json", b"{}")

        def interrupt(point: str, **_: object) -> None:
            if point == "after_journal":
                raise RuntimeError("journal written")

        with self.assertRaisesRegex(RuntimeError, "journal written"):
            docsqueue.Queue(self.hub, hook=interrupt).flush()
        self.assertEqual(self.docs_row(did)["state"], "blocked")
        self.assertEqual(docsqueue.Queue(self.hub).flush(), 2)
        self.assertEqual(self.docs_row(did)["state"], "published")
        self.assertEqual(self.docs_row(following)["state"], "published")
        self.assertEqual(docsqueue.Queue(self.hub).flush(), 0)
        self.assertEqual(
            (Path(pointer.read_pointer(self.hub)["repo"]) / "README.md").read_text(), "one replay\n"
        )

    def test_ck527_refuses_live_lease_and_cwd_and_keeps_unrelated_paths(self) -> None:
        hold = self.hold("CK527-LIVE")
        did = self.queue_docs("ck527-live", {"README.md": "safe\n"})
        pointer.atomic_bytes(hold / "published.json", b"{}")
        root = self.hub / ".pipeline/checkpoints"
        orphan = root / f"docs-{did}"
        orphan.mkdir()
        other = root / "docs-D987654321"
        other.mkdir()
        malformed = root / ".partial-docs-invalid-zz"
        malformed.mkdir()
        outside = self.hub / f"docs-{did}"
        outside.mkdir()
        locker = subprocess.Popen(
            [
                sys.executable,
                "-c",
                "import fcntl,os,sys,time; fd=os.open(sys.argv[1],os.O_RDONLY); fcntl.flock(fd,fcntl.LOCK_EX); print('locked',flush=True); time.sleep(60)",
                str(orphan),
            ],
            stdout=subprocess.PIPE,
            text=True,
        )
        try:
            assert locker.stdout is not None
            self.assertEqual(locker.stdout.readline().strip(), "locked")
            with self.assertRaisesRegex(RuntimeError, "exclusive lease unavailable"):
                docsqueue.Queue(self.hub).flush()
        finally:
            locker.terminate()
            locker.wait()
            if locker.stdout is not None:
                locker.stdout.close()
        extra = root / f".partial-docs-{did}-abcd"
        extra.mkdir()
        held_file = extra / "open"
        held_file.write_text("in use")
        with held_file.open() as opened:
            self.assertFalse(opened.closed)
            with self.assertRaisesRegex(RuntimeError, "process in use"):
                docsqueue.Queue(self.hub).flush()
            self.assertTrue(orphan.is_dir(), "no candidate moves when another fails")
            self.assertTrue(extra.is_dir())
        child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"], cwd=orphan)
        try:
            with self.assertRaisesRegex(RuntimeError, "process in use"):
                docsqueue.Queue(self.hub).flush()
        finally:
            child.terminate()
            child.wait()
        with self.assertRaisesRegex(RuntimeError, "invalid docs entry id"):
            docs_orphans.recover(self.hub, "../bad")
        self.assertTrue(all(path.is_dir() for path in (orphan, other, malformed, outside)))
        self.assertEqual(docsqueue.Queue(self.hub).flush(), 1)
        self.assertTrue(all(path.is_dir() for path in (other, malformed, outside)))

    def test_ck527_journal_candidate_is_protected_and_recovers_first(self) -> None:
        hold = self.hold("CK527-JOURNAL")
        did = self.queue_docs("ck527-journal", {"README.md": "journal\n"})
        pointer.atomic_bytes(hold / "published.json", b"{}")

        def interrupt(point: str, **_: object) -> None:
            if point == "after_journal":
                raise RuntimeError("after durable journal")

        with self.assertRaisesRegex(RuntimeError, "after durable journal"):
            docsqueue.Queue(self.hub, hook=interrupt).flush()
        candidate = self.hub / ".pipeline/checkpoints" / f"docs-{did}"
        self.assertTrue(candidate.is_dir())
        with self.assertRaisesRegex(RuntimeError, "named by a pointer or journal"):
            docs_orphans.recover(self.hub, did)
        self.assertEqual(docsqueue.Queue(self.hub).flush(), 1)
        self.assertTrue(candidate.is_dir())
        self.assertEqual(Path(pointer.read_pointer(self.hub)["repo"]), candidate)
        self.assertEqual(self.docs_row(did)["state"], "published")

    def test_ck527_refuses_symlink_as_final_candidate(self) -> None:
        hold = self.hold("CK527-SYMLINK")
        did = self.queue_docs("ck527-symlink", {"README.md": "safe\n"})
        pointer.atomic_bytes(hold / "published.json", b"{}")
        outside = self.hub / "outside"
        outside.mkdir()
        link = self.hub / ".pipeline/checkpoints" / f"docs-{did}"
        link.symlink_to(outside, target_is_directory=True)
        with self.assertRaisesRegex(RuntimeError, "not a real checkpoint directory"):
            docsqueue.Queue(self.hub).flush()
        self.assertTrue(link.is_symlink())
        self.assertTrue(outside.is_dir())
        self.assertEqual(self.docs_row(did)["state"], "pending")


if __name__ == "__main__":
    unittest.main()
