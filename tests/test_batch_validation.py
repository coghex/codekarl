"""Batch gate CI validation, lease checks and candidate preparation."""

import contextlib
import io
import json
import os
import sys
import threading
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
    provenance,
    reviews,
)
from gate import cli as gate_cli
from gate.records import (
    Author,
    ProvenancePayload,
    load_provenance,
)


class BatchGateValidation(BatchGateBase):
    def test_rc1_14_a_missing_record_fails_the_batch_but_quarantines_nobody(self) -> None:
        self.submission("unrecorded")

        def silent(repo: Path, log: Path, fd: int) -> bool:
            log.write_text("ok")
            return True

        def queue_docs(point: str, **_: object) -> None:
            if point == "after_validating":
                copy = self.accepted_clone("rc1-queued-docs")
                (copy / "README.md").write_text("docs during a failed batch\n")
                self.queued = docsqueue.Queue(self.hub).capture(copy, "Queued", ["README.md"])

        with self.assertRaisesRegex(RuntimeError, "chat inputs"):
            batch.Manager(self.hub, silent, hook=queue_docs).prepare()
        (directory,) = (self.hub / ".pipeline/batches").glob("*/")
        failed = json.loads((directory / "failed.json").read_bytes())
        self.assertEqual(failed["reason"], "chat inputs not recorded")
        receipt = json.loads((self.hub / ".pipeline/ci" / f"{directory.name}.json").read_bytes())
        self.assertFalse(receipt["passed"])
        self.assertEqual(receipt["reason"], "chat inputs not recorded")
        self.assertNotIn("chat_inputs", receipt)
        quarantine = self.hub / ".pipeline/quarantine"
        self.assertFalse(quarantine.exists() and list(quarantine.glob("*.json")))
        self.assertEqual(self.docs_row(self.queued)["state"], "published")
        self.assertIn("unrecorded", {item["id"] for item in batch.Manager(self.hub).eligible()})
        # Still eligible: the next prepare, with a recording validator, succeeds.
        bid = batch.Manager(self.hub, self.passing).prepare()
        self.assertEqual(self.validated(bid)["members"], ["unrecorded"])

    def test_s4_01_a_check_that_exits_75_is_an_infrastructure_failure_not_a_patch_failure(
        self,
    ) -> None:
        self.submission("first")
        self.submission("second")
        calls = []

        def hung(repo: Path, log: Path, fd: int) -> bool:
            calls.append(log.name)
            log.write_text("step unittest exceeded the watchdog")
            raise batch.InfrastructureFailure("the batch check exited 75")

        def queue_docs(point: str, **_: object) -> None:
            if point == "after_validating":
                copy = self.accepted_clone("s4-queued-docs")
                (copy / "README.md").write_text("docs during an infrastructure failure\n")
                self.queued = docsqueue.Queue(self.hub).capture(copy, "Queued", ["README.md"])

        with self.assertRaisesRegex(RuntimeError, "infrastructure failure"):
            batch.Manager(self.hub, hung, hook=queue_docs).prepare()
        self.assertEqual(len(calls), 1, calls)  # no split: the validator ran once
        (directory,) = (self.hub / ".pipeline/batches").glob("*/")
        failed = json.loads((directory / "failed.json").read_bytes())
        self.assertEqual(failed["reason"], "infrastructure")
        self.assertEqual(failed["exit"], 75)
        quarantine = self.hub / ".pipeline/quarantine"
        self.assertFalse(quarantine.exists() and list(quarantine.glob("*.json")))
        self.assertFalse((self.hub / ".pipeline/ci" / f"{directory.name}.json").exists())
        self.assertEqual(self.docs_row(self.queued)["state"], "published")  # docs drain
        eligible = {item["id"] for item in batch.Manager(self.hub).eligible()}
        self.assertEqual(eligible, {"first", "second"})
        bid = batch.Manager(self.hub, self.passing).prepare()  # the next prepare succeeds
        self.assertEqual(sorted(self.validated(bid)["members"]), ["first", "second"])

    def test_s4_02_the_default_check_maps_exit_codes(self) -> None:
        candidate = self.base.parent / "s4-candidate"
        (candidate / "tools").mkdir(parents=True, exist_ok=True)
        manager = batch.Manager(self.hub)
        read_end, write_end = os.pipe()
        self.addCleanup(os.close, read_end)
        self.addCleanup(os.close, write_end)
        log = self.hub / "s4.log"
        for code, expected in ((0, True), (1, False)):
            (candidate / "tools/check.py").write_text(f"raise SystemExit({code})\n")
            self.assertIs(manager._full_check(candidate, log, write_end), expected)
        (candidate / "tools/check.py").write_text("print('watchdog fired')\nraise SystemExit(75)\n")
        with self.assertRaisesRegex(batch.InfrastructureFailure, "exited 75"):
            manager._full_check(candidate, log, write_end)
        self.assertIn("watchdog fired", log.read_text())  # the log is kept for the failure

    def test_s4_03_a_busy_ci_lock_names_the_batch_and_its_pid(self) -> None:
        self.submission("busy")
        seen = {}

        def contend(point: str, *, bid: str, **_: object) -> None:
            if point != "after_frozen":
                return
            seen["bid"] = bid
            errors = []

            def attempt() -> None:
                try:
                    batch.Manager(self.hub, self.passing).prepare()
                except RuntimeError as error:
                    errors.append(str(error))

            thread = threading.Thread(target=attempt)
            thread.start()
            thread.join()
            seen["error"] = errors[0]

        batch.Manager(self.hub, self.passing, hook=contend).prepare()
        self.assertIn("Already running", seen["error"])
        self.assertIn(f"batch {seen['bid']}", seen["error"])
        self.assertIn(f"pid {os.getpid()}", seen["error"])

    def test_rc2_01_a_raw_patch_submitted_by_a_codex_session_is_unknown_authored(self) -> None:
        issue = self.new_issue("raw", approved=True)
        manifest = self.real_submit(self.worker_copy("raw1", None), issue)
        (digest,) = manifest["hashes"]
        self.assertEqual(manifest["provenance"], {digest: None})
        self.assertEqual(
            manifest["authors"],
            [
                {
                    "identity": "unknown",
                    "family": "unknown",
                    "families": ["unknown"],
                    "hashes": [digest],
                }
            ],
        )
        self.assertEqual(manifest["submitter"], self.SUBMITTER)
        identifier = manifest["id"]
        self.review_as(identifier, "claude", "claude-1")
        self.assertNotIn(identifier, self.eligible_ids())
        self.review_as(identifier, "codex", "codex-1")
        self.assertIn(identifier, self.eligible_ids())

    def test_rc2_02_authors_are_the_recorder_and_the_submitter_cannot_review(self) -> None:
        issue = self.new_issue("recorded", approved=True)
        copy = self.worker_copy("rec", self.CLAUDE, issues=[issue])
        manifest = self.real_submit(copy, issue)
        (author,) = manifest["authors"]
        self.assertEqual(
            (author["identity"], author["session"], author["family"], author["families"]),
            ("claude-worker", "claude-worker-session", "claude", ["claude"]),
        )
        self.assertEqual(manifest["submitter"], self.SUBMITTER)
        (digest,) = manifest["hashes"]
        self.assertEqual(manifest["provenance"], {digest: self.digest_of(self.CLAUDE, [issue])})
        identifier = manifest["id"]
        # A Codex review by the submitter's own session does not count, nor does its identity.
        self.review_as(identifier, "codex", self.SUBMITTER["session"], "someone-else")
        self.review_as(identifier, "codex", "another-session", self.SUBMITTER["identity"])
        self.assertNotIn(identifier, self.eligible_ids())
        self.review_as(identifier, "codex", "independent-codex")
        self.assertIn(identifier, self.eligible_ids())

    def test_rc2_03_invalid_provenance_is_unknown(self) -> None:
        base = set(pointer.read_pointer(self.hub)["fingerprint"]["hashes"])
        worker = Path(self.temp.name) / "invalid"
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), worker, self.hub)
        good = self.description(self.CODEX)
        payload = json.loads(good.split("\n", 1)[1])
        cases = {
            "digest mismatch": provenance.PREFIX + "0" * 64 + "\n" + good.split("\n", 1)[1],
            "wrong schema": self.description(self.CODEX, schema="ck-provenance/2"),
            "malformed json": provenance.PREFIX + self.digest_of(self.CODEX) + "\n{not json",
            "not an object": provenance.PREFIX + "0" * 64 + "\n[1, 2]",
            "foreign description": "an ordinary patch description",
        }
        hashes = {}
        for label, description in cases.items():
            (worker / f"{label.replace(' ', '-')}.txt").write_text(label + "\n")
            before = pipeline.hashes(worker)
            self.record_as(worker, label, self.CODEX, description=description)
            (hashes[label],) = self.new_hashes(worker, before)
        (worker / "valid.txt").write_text("valid\n")
        before = pipeline.hashes(worker)
        self.record_as(worker, "valid", self.CODEX, description=good)
        (valid,) = self.new_hashes(worker, before)
        found = provenance.from_capture(worker, [*hashes.values(), valid])
        for label, digest in hashes.items():
            self.assertIsNone(found[digest], label)
        self.assertEqual(found[valid], payload)
        derived = provenance.authors(found)
        unknown = [entry for entry in derived if entry["identity"] == "unknown"]
        self.assertEqual(len(unknown), 1)
        self.assertEqual(unknown[0]["hashes"], sorted(hashes.values()))
        self.assertEqual(
            reviews.requirements(derived),
            reviews.Requirement(frozenset({"claude", "codex", "gemini"}), 2),
        )
        self.assertTrue(base)
        with self.assertRaisesRegex(RuntimeError, "does not contain"):
            provenance.from_capture(worker, ["NOSUCHHASH" + "A" * 42])

    def test_rc2_04_a_mixed_closure_requires_both_families(self) -> None:
        self.submission("mix", authors=[self.CLAUDE, self.CODEX], review=False)
        self.review_as("mix", "claude", "claude-r")
        self.assertNotIn("mix", self.eligible_ids())
        self.review_as("mix", "codex", "codex-r")
        self.assertIn("mix", self.eligible_ids())

    def test_rc2_05_a_pre_change_manifest_follows_its_patches_not_its_declared_authors(
        self,
    ) -> None:
        # Declared (submitter-derived) authors say Codex; the patch says Claude.
        declared: list[Author] = [
            {"identity": "worker", "session": "worker-session", "family": "codex"}
        ]
        self.submission(
            "pre",
            authors=[self.CLAUDE],
            declared=declared,
            slots=lambda hashes: dict.fromkeys(hashes),
        )
        self.assertNotIn("pre", self.eligible_ids())  # a Claude review cannot cover Claude
        self.review_as("pre", "codex", "codex-pre")
        self.assertIn("pre", self.eligible_ids())

    def test_rc2_06_a_mismatched_non_null_digest_makes_the_submission_ineligible(self) -> None:
        self.submission("slot", authors=[self.CODEX], slots=lambda h: dict.fromkeys(h, "0" * 64))
        self.assertNotIn("slot", self.eligible_ids())
        good = self.digest_of(self.CODEX)
        self.submission("slot-ok", authors=[self.CODEX], slots=lambda h: dict.fromkeys(h, good))
        self.assertIn("slot-ok", self.eligible_ids())

    def test_rc2_07_every_issue_a_payload_names_must_be_ready_and_is_bound(self) -> None:
        first = self.new_issue("first", approved=True)
        unready = self.new_issue("unready", approved=False)
        second = self.new_issue("second", approved=True)

        def refuse(copy: Path, issue: str) -> None:
            queue = sorted(path.name for path in (self.hub / ".pipeline").glob("queue/*.json"))
            captures = sorted(path.name for path in (self.hub / ".pipeline").glob("submissions/*"))
            with self.assertRaisesRegex(RuntimeError, "Every named issue must be open"):
                self.real_submit(copy, issue)
            self.assertEqual(
                queue, sorted(path.name for path in (self.hub / ".pipeline").glob("queue/*.json"))
            )
            self.assertEqual(
                captures,
                sorted(path.name for path in (self.hub / ".pipeline").glob("submissions/*")),
            )

        refuse(self.worker_copy("both", self.CODEX, issues=[first, unready]), first)
        refuse(self.worker_copy("only", self.CODEX, issues=[unready]), first)
        manifest = self.real_submit(
            self.worker_copy("ok", self.CODEX, issues=[first, second]), first
        )
        bound = {row["id"]: row for row in manifest["issues"]}
        self.assertEqual(set(bound), {first, second})
        for identifier, row in bound.items():
            shown = self.store.show(identifier)
            assert shown is not None
            self.assertEqual(
                (row["revision"], row["spec_sha256"]), (shown["revision"], shown["spec_sha256"])
            )

    def test_rc2_08_prepare_records_recomputed_authors_and_submitters(self) -> None:
        manager, bid = self.staged_batch("batched")
        validated = self.validated(bid)
        (author,) = validated["authors"]
        self.assertEqual((author["identity"], author["family"]), ("claude-worker", "claude"))
        self.assertEqual(validated["submitters"], [self.SUBMITTER])
        # The submitter cannot supply the integration review, whatever its family.
        self.batch_receipt(
            bid, "codex", self.SUBMITTER["session"], self.SUBMITTER["identity"], "by-submitter"
        )
        with self.assertRaisesRegex(RuntimeError, "does not have fresh independent"):
            manager.approve(bid)
        self.batch_receipt(bid, "codex", "integration-codex", "integration-codex-id", "indep")
        manager.approve(bid)

    def test_rc2_08a_a_revocation_after_a_crash_at_the_intent_stops_publication(self) -> None:
        manager, bid = self.staged_batch("state-a")
        self.batch_receipt(bid, "codex", "integration-a", "integration-a-id", "int-a")
        manager.approve(bid)
        with self.assertRaisesRegex(RuntimeError, "injected after_publish_intent"):
            batch.Manager(self.hub, hook=self.crash_at("after_publish_intent")).publish(bid)
        self.store.write(
            self.store.repo / "events/revoke-state-a.json",
            pointer.canonical(
                {"kind": "revocation", "review": "member-state-a", "reason": "after the crash"}
            ),
            "Revoke member review",
        )
        with self.assertRaisesRegex(RuntimeError, "no longer eligible"):
            batch.Manager(self.hub).publish(bid)
        self.assertNotIn("published", manager.status(bid))

    def test_rc2_08b_completion_after_the_pointer_write_does_not_rerun_eligibility(self) -> None:
        manager, bid = self.staged_batch("state-b", legacy=True)
        self.assertNotIn("submitters", self.validated(bid))
        self.batch_receipt(bid, "codex", "integration-b", "integration-b-id", "int-b")
        manager.approve(bid)
        with self.assertRaisesRegex(RuntimeError, "injected after_pointer_write"):
            batch.Manager(self.hub, hook=self.crash_at("after_pointer_write")).publish(bid)
        self.store.write(
            self.store.repo / "events/revoke-state-b.json",
            pointer.canonical(
                {"kind": "revocation", "review": "member-state-b", "reason": "after the pointer"}
            ),
            "Revoke member review",
        )
        batch.Manager(self.hub).publish(bid)
        self.assertTrue((batch.batch_path(self.hub, bid) / "published.json").exists())

    def test_rc2_08c_completion_after_a_docs_publication_does_not_rerun_eligibility(self) -> None:
        manager, bid = self.staged_batch("state-c", legacy=True)
        self.batch_receipt(bid, "codex", "integration-c", "integration-c-id", "int-c")
        manager.approve(bid)
        with self.assertRaisesRegex(RuntimeError, "injected after_pointer_write"):
            batch.Manager(self.hub, hook=self.crash_at("after_pointer_write")).publish(bid)
        copy = self.accepted_clone("rc2-docs")
        (copy / "README.md").write_text("docs after the crash\n")
        docsqueue.Queue(self.hub).capture(copy, "Docs", ["README.md"])
        with mock.patch.object(docsqueue, "_active", return_value=None):
            docsqueue.Queue(self.hub).flush()
        self.store.write(
            self.store.repo / "events/revoke-state-c.json",
            pointer.canonical({"kind": "revocation", "review": "member-state-c", "reason": "x"}),
            "Revoke member review",
        )
        batch.Manager(self.hub).publish(bid)
        self.assertTrue((batch.batch_path(self.hub, bid) / "published.json").exists())

    def test_rc2_10_an_incremental_parent_is_covered_by_its_recomputed_authors(self) -> None:
        parent = self.submission(
            "parent",
            raw=True,
            review=False,
            declared=[{"identity": "worker", "session": "worker-session", "family": "codex"}],
        )
        self.submission("child", authors=[self.CODEX], parent=parent, review=False)
        self.review_as("parent", "claude", "claude-parent")
        self.review_as("child", "claude", "claude-child", over="parent")
        self.review_as("child", "codex", "codex-child", over="parent")
        # The parent claims Codex but its raw patch is unknown: one Claude review is not enough.
        self.assertEqual(self.eligible_ids(), set())
        self.review_as("parent", "codex", "codex-parent")
        self.assertEqual(self.eligible_ids(), {"parent", "child"})

    def test_rc2_11_patches_by_one_session_merge_with_the_union_of_their_families(self) -> None:
        def payload(family: str, families: list[str] | None = None) -> ProvenancePayload:
            author: Author = {**self.CODEX, "family": family}
            text = (
                self.description(author)
                if families is None
                else self.description(author, families=families)
            )
            return load_provenance(provenance.parse_description(text), "fixture provenance")

        merged = provenance.authors(
            {
                "H1": payload("codex"),
                "H2": payload("claude", families=["claude"]),
                "H3": payload("codex"),
            }
        )
        (entry,) = merged
        self.assertEqual(
            (entry["identity"], entry["session"], entry["family"]),
            ("worker", "worker-session", "unknown"),
        )
        self.assertEqual(entry["families"], ["claude", "codex"])
        self.assertEqual(entry["hashes"], ["H1", "H2", "H3"])
        self.assertEqual(
            reviews.requirements(merged),
            reviews.Requirement(frozenset({"claude", "codex", "gemini"}), 2),
        )
        same = provenance.authors({"H1": payload("codex"), "H2": payload("codex")})
        self.assertEqual(
            (len(same), same[0]["family"], same[0]["hashes"]), (1, "codex", ["H1", "H2"])
        )

    def test_rc2_12_a_malformed_payload_is_unknown_and_never_breaks_a_scan(self) -> None:
        worker = Path(self.temp.name) / "malformed-patches"
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), worker, self.hub)
        bad = {
            "missing session": self.description(self.CODEX, session=None),
            "empty families": self.description(self.CODEX, families=[]),
            "unknown family": self.description(self.CODEX, families=["unknown-brand"]),
            "non-string identity": self.description(self.CODEX, identity=5),
            "missing client": self.description(self.CODEX, client=None),
        }
        hashes = []
        for label, description in bad.items():
            (worker / f"{label.replace(' ', '-')}.txt").write_text(label + "\n")
            before = pipeline.hashes(worker)
            self.record_as(worker, label, self.CODEX, description=description)
            hashes.extend(self.new_hashes(worker, before))
        self.assertEqual(set(provenance.from_capture(worker, hashes).values()), {None})
        self.submission("malformed", descriptions={0: bad["missing session"]})
        self.submission("well-formed", authors=[self.CLAUDE], review=False)
        self.review_as("well-formed", "codex", "codex-wf")
        self.assertEqual(self.eligible_ids(), {"well-formed"})

    def test_rc2_12a_a_gemini_patch_carries_known_provenance(self) -> None:
        worker = Path(self.temp.name) / "gemini-patches"
        pipeline.clone(Path(pointer.read_pointer(self.hub)["repo"]), worker, self.hub)
        (worker / "gemini.txt").write_text("gemini\n")
        before = pipeline.hashes(worker)
        self.record_as(worker, "gemini", self.GEMINI)
        hashes = self.new_hashes(worker, before)
        payload = provenance.from_capture(worker, hashes)[hashes[0]]
        assert payload is not None
        self.assertEqual((payload["families"], payload["client"]), (["gemini"], "gemini"))
        authors = provenance.authors({hashes[0]: payload})
        self.assertEqual(reviews.requirements(authors).families, {"claude", "codex"})

    def test_rc2_12b_each_brand_is_reviewed_by_either_other_brand_and_never_its_own(self) -> None:
        brands = {"claude": self.CLAUDE, "codex": self.CODEX, "gemini": self.GEMINI}
        for author_family, author in brands.items():
            for reviewer_family in brands:
                name = f"{author_family}-by-{reviewer_family}"
                with self.subTest(author=author_family, reviewer=reviewer_family):
                    self.submission(name, authors=[author], review=False)
                    self.review_as(name, reviewer_family, f"{reviewer_family}-reviewer-session")
                    self.assertEqual(name in self.eligible_ids(), author_family != reviewer_family)

    def test_rc2_12c_an_earlier_unknown_model_keeps_the_known_author_through_capture_and_review(
        self,
    ) -> None:
        marked = self.description(self.GEMINI, families=["gemini", "unknown"])
        self.submission("unk", authors=[self.GEMINI], descriptions={0: marked}, review=False)
        path = self.hub / ".pipeline/queue/unk.json"
        derived = reviews.derive(json.loads(path.read_bytes()))
        assert derived is not None
        (author,) = derived["authors"]
        # Still the known actor and session, with the explicit unresolved marker kept in its families.
        self.assertEqual(
            (author["identity"], author["session"]), ("gemini-worker", "gemini-worker-session")
        )
        self.assertEqual(author["families"], ["gemini", "unknown"])
        self.assertEqual(reviews.requirements(derived["authors"]).count, 2)
        payload = next(iter(derived["payloads"].values()))
        assert payload is not None
        self.assertEqual(payload["issues"], [])
        # Two brands and two sessions are still required, and the author's own session never counts.
        self.review_as("unk", "claude", "c1")
        self.review_as("unk", "codex", "gemini-worker-session", identity="gemini-worker")
        self.assertNotIn("unk", self.eligible_ids())
        self.review_as("unk", "codex", "x1")
        self.assertIn("unk", self.eligible_ids())

    def test_rc2_13_the_submitter_cannot_review_its_own_submission(self) -> None:
        manifest = self.submission(
            "own", authors=[self.CLAUDE], submitter=self.SUBMITTER, review=False
        )
        report = Path(self.temp.name) / "report.md"
        report.write_text("report\n")

        def reviewer(identity: str, session: str) -> tuple[dict[str, object], dict[str, object]]:
            return (
                {
                    "identity": identity,
                    "client": "codex",
                    "session": session,
                    "role": "reviewer",
                    "class": "A",
                    "family": "codex",
                    "model": "gpt-6.1-sol",
                    "effort": "high",
                },
                {"evidence": {"path": "/fixture", "offset": 0, "sha256": "0" * 64}},
            )

        args = type(
            "Args",
            (),
            {
                "kind": "submission",
                "subject": manifest["id"],
                "verdict": "approved",
                "report": report,
                "incremental_over": None,
                "role": None,
                "blame": None,
            },
        )()
        for identity, session in (
            (self.SUBMITTER["identity"], "fresh-session"),
            ("fresh-identity", self.SUBMITTER["session"]),
        ):
            with (
                mock.patch.object(reviews, "_reviewer", return_value=reviewer(identity, session)),
                self.assertRaisesRegex(RuntimeError, "submitter"),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                gate_cli._review(self.hub, self.store, args)
        with (
            mock.patch.object(reviews, "_reviewer", return_value=reviewer("indep", "indep-s")),
            contextlib.redirect_stdout(io.StringIO()),
        ):
            gate_cli._review(self.hub, self.store, args)
        self.assertIn("own", self.eligible_ids())


if __name__ == "__main__":
    unittest.main()
