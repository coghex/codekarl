"""CK-51: guide helper issue fingerprint, run, concurrency, and cursor tests."""

import json
import re
import shutil
from collections.abc import Callable
from pathlib import Path

from guide_fix import (
    CLOCK,
    QUOTE,
    Fixture,
    ck_guide,
    objects,
    run_main,
    sha,
    tree_digests,
    write,
)


class Issues(Fixture):
    """Issue fingerprints: which changes make an issue reviewable again, and which keep its verdict."""

    def setUp(self) -> None:
        super().setUp()
        self.world.standard_world()
        stem, run = self.start()
        self.complete(stem, run)
        self.publish_guide()
        self.stems = [stem]

    def second(self) -> dict[str, dict[str, object]]:
        """A new run over the same pin, continuing from the cursor: its issue entries by ID."""
        stem, run = self.start(at=CLOCK + 1000 * (len(self.stems) + 1), cursor=True)
        self.stems.append(stem)
        inventory = json.loads((run / "inventory.json").read_text())
        self.assertEqual(inventory["publications"], [])
        return {str(item["id"]): item for item in inventory["issues"]}

    def test_a_an_unchanged_issue_keeps_its_verdict_and_hashes_are_stable(self) -> None:
        first = self.second()["CK-1"]
        second = self.second()["CK-1"]
        self.assertEqual(first["verdict"], "inherited")
        self.assertEqual(first["change"], "unchanged")
        self.assertEqual(first["definition_sha256"], second["definition_sha256"])
        self.assertEqual(first["state_sha256"], second["state_sha256"])
        self.assertRegex(str(first["definition_sha256"]), r"^[0-9a-f]{64}$")

    def test_b_a_new_spec_revision_is_reviewed_again(self) -> None:
        self.world.spec(1, 2, "# a different spec\n")
        entry = self.second()["CK-1"]
        self.assertEqual((entry["change"], entry["verdict"]), ("changed", "unreviewed"))

    def test_c_a_comment_alone_is_reviewed_again(self) -> None:
        self.world.comment(1, "an owner clarification\n")
        entry = self.second()["CK-1"]
        self.assertEqual((entry["change"], entry["verdict"]), ("changed", "unreviewed"))

    def test_d_a_title_alone_is_reviewed_again(self) -> None:
        self.world.edit(1, {"title": "Renamed"})
        entry = self.second()["CK-1"]
        self.assertEqual((entry["change"], entry["verdict"]), ("changed", "unreviewed"))

    def test_e_a_dependency_alone_is_reviewed_again(self) -> None:
        self.world.edit(1, {"depends": ["CK-2"]})
        entry = self.second()["CK-1"]
        self.assertEqual((entry["change"], entry["verdict"]), ("changed", "unreviewed"))

    def test_f_a_state_only_change_keeps_the_verdict(self) -> None:
        self.world.edit(1, {"priority": "P1"})
        entry = self.second()["CK-1"]
        self.assertEqual((entry["change"], entry["verdict"]), ("unchanged", "inherited"))
        self.assertIs(entry["state_changed"], True)

    def test_g_a_review_receipt_is_state_not_definition(self) -> None:
        before = self.second()["CK-1"]
        self.world.review("R1", 1, "approved")
        after = self.second()["CK-1"]
        self.assertEqual(before["definition_sha256"], after["definition_sha256"])
        self.assertNotEqual(before["state_sha256"], after["state_sha256"])
        self.assertEqual(after["verdict"], "inherited")

    def test_h_a_closed_issue_is_listed_only_when_the_range_touched_it(self) -> None:
        self.assertNotIn("CK-2", self.second())
        self.world.batch("B3", ["PATCHB3"], ("CK-2",))
        self.world.publish_head()
        stem = self.pin(at=CLOCK + 9000, cursor=True)
        status, _out, err = self.resume(stem)
        self.assertEqual(status, 0, err)
        inventory = json.loads(
            (self.world.hub / ".pipeline/coordination/guide" / stem / "inventory.json").read_text()
        )
        self.assertEqual([item["id"] for item in inventory["publications"]], ["B3"])
        self.assertIn("CK-2", [item["id"] for item in inventory["issues"]])


class ClosedIssues(Fixture):
    """CK-54: a closed issue an earlier report covered re-enters the inventory when its definition
    changes, even though no publication in the range touches it."""

    def setUp(self) -> None:
        super().setUp()
        self.world.standard_world()
        stem, run = self.start()
        self.complete(stem, run)  # covers CK-1 (open) and CK-2 (closed, touched by B1 and B2)
        self.publish_guide()
        self.calls = 0

    def status(self) -> str:
        status, out, err = run_main(["status"], self.world)
        self.assertEqual(status, 0, err)
        return out

    def next_run(self) -> tuple[str, Path]:
        self.calls += 1
        return self.start(at=CLOCK + 1000 * (self.calls + 1), cursor=True)

    def inventory(self, run: Path) -> dict[str, dict[str, object]]:
        data = json.loads((run / "inventory.json").read_text())
        return {str(item["id"]): item for item in data["issues"]}

    def test_a_each_kind_of_amendment_makes_the_closed_issue_pending_and_part_of_the_next_inventory(
        self,
    ) -> None:
        amendments: dict[str, Callable[[], None]] = {
            "comment": lambda: self.world.comment(2, "The owner changed the requirement.\n"),
            "spec": lambda: self.world.spec(2, 2, "# a new revision of the spec\n"),
            "title": lambda: self.world.edit(2, {"title": "Second, renamed"}),
            "dependency": lambda: self.world.edit(2, {"depends": ["CK-1"]}),
        }
        for kind, amend in amendments.items():
            with self.subTest(amendment=kind):
                self.restore_ck2()
                amend()
                self.assertIn("CK-2 (definition changed since it was covered)", self.status())
                _stem, run = self.next_run()
                entry = self.inventory(run)["CK-2"]
                self.assertEqual((entry["change"], entry["verdict"]), ("changed", "unreviewed"))
                self.assertEqual(entry["state"], "closed")

    def restore_ck2(self) -> None:
        """Back to the state after the first run, for the next subtest."""
        shutil.rmtree(self.world.meta / "issues" / "CK-2")
        self.world.issue(2, "Second", state="closed")

    def test_b_controls_unchanged_state_only_and_never_covered_stay_out(self) -> None:
        # Unchanged.
        self.assertNotIn("CK-2", self.status())
        self.assertNotIn("CK-2", self.inventory(self.next_run()[1]))
        # A state-only change (a close reason) is not a re-review.
        self.world.edit(2, {"reason": "done"})
        self.assertNotIn("CK-2", self.status())
        self.assertNotIn("CK-2", self.inventory(self.next_run()[1]))
        # A closed issue that was never covered.
        self.world.issue(3, "Third", state="closed")
        self.world.comment(3, "late words\n")
        self.assertNotIn("CK-3", self.status())
        self.assertNotIn("CK-3", self.inventory(self.next_run()[1]))

    def test_c_reviewing_it_clears_status_and_changes_nothing_else_or_outside_the_boundary(
        self,
    ) -> None:
        first = {
            path.name: path.read_bytes()
            for path in (self.world.docs / "docs" / "guide").glob("*.coverage.md")
        }
        self.world.comment(2, "The owner changed the requirement.\n")
        stem, run = self.next_run()
        before = tree_digests(self.world.hub, self.world.meta, self.world.copy)
        before = {k: v for k, v in before.items() if "/coordination/guide/" not in k}
        entries = self.inventory(run)
        self.assertEqual(entries["CK-1"]["verdict"], "inherited")
        self.judge(run, {})
        self.report(stem)
        self.assertEqual(self.finish(stem)[0], 0)
        after = tree_digests(self.world.hub, self.world.meta, self.world.copy)
        after = {k: v for k, v in after.items() if "/coordination/guide/" not in k}
        self.assertEqual(after, before, "nothing outside the run directory and the docs copy")
        self.publish_guide()
        self.assertNotIn("CK-2", self.status())
        # The earlier coverage records are untouched, and CK-1's entry in the new one is the old one's.
        for name, data in first.items():
            self.assertEqual((self.world.docs / "docs" / "guide" / name).read_bytes(), data)
        coverage = json.loads((run / "coverage.final.json").read_text())
        new = {item["id"]: item for item in coverage["issues"]}
        self.assertEqual(new["CK-2"]["verdict"], "reviewed")
        self.assertEqual(new["CK-1"]["verdict"], "inherited")
        old = next(iter(first.values())).decode()
        self.assertIn(str(new["CK-1"]["definition_sha256"]), old)
        self.assertIn(str(new["CK-1"]["state_sha256"]), old)
        # The next run does not list it again.
        self.assertNotIn("CK-2", self.inventory(self.next_run()[1]))

    def test_d_the_guide_1_probe_scenario(self) -> None:
        """ck-guide's closed-issue-probe.py: status flagged CK-2 but the next inventory left it out."""
        self.world.comment(2, "Owner changes the accepted requirement after closure.\n")
        out = self.status()
        entries = self.inventory(self.next_run()[1])
        self.assertIn("CK-2 (definition changed since it was covered)", out)
        self.assertIn("CK-2", entries)

    def test_f_a_covered_closed_issue_reopened_during_the_run_is_a_state_notice_only(self) -> None:
        """The reviewer's differential case: CK-2 is omitted at start (unchanged), then reopened with no
        definition change. `recheck` must still report it, as a state notice, not a definition change."""
        stem, run = self.next_run()
        self.assertNotIn("CK-2", self.inventory(run), "unchanged and closed at start, so omitted")
        self.world.edit(2, {"state": "open"})
        status, out, err = run_main(["recheck", "--run", stem], self.world)
        self.assertEqual(status, 0, err)
        pending = [(item["id"], item["change"]) for item in objects(self.coverage(run)["pending"])]
        self.assertIn(("CK-2", "state"), pending)
        self.assertNotIn(("CK-2", "definition"), pending)
        self.assertIn("1 item(s) moved since the pin", out)
        # The next inventory includes it (it is open), keeps its inherited verdict (the definition is
        # unchanged) and records that its state changed: no forced re-review.
        entry = self.inventory(self.next_run()[1])["CK-2"]
        self.assertEqual((entry["change"], entry["verdict"]), ("unchanged", "inherited"))
        self.assertIs(entry["state_changed"], True)

    def test_g_a_still_closed_state_only_change_and_a_never_covered_open_issue(self) -> None:
        stem, run = self.next_run()
        self.world.edit(2, {"reason": "done"})  # still closed: state only, not reported
        self.world.issue(4, "Fourth")  # open and never covered: new
        status, _out, err = run_main(["recheck", "--run", stem], self.world)
        self.assertEqual(status, 0, err)
        pending = [(item["id"], item["change"]) for item in objects(self.coverage(run)["pending"])]
        self.assertNotIn("CK-2", [identifier for identifier, _change in pending])
        self.assertIn(("CK-4", "new"), pending)

    def test_e_recheck_reports_a_covered_closed_issue_that_changes_during_the_run(self) -> None:
        stem, run = self.next_run()
        self.assertNotIn("CK-2", self.inventory(run), "unchanged at start, so omitted")
        self.world.comment(2, "A change during the run.\n")
        self.world.edit(1, {"priority": "P1"})  # state only: not a pending definition change
        self.world.issue(3, "Third", state="closed")  # never covered
        status, out, err = run_main(["recheck", "--run", stem], self.world)
        self.assertEqual(status, 0, err)
        pending = [(item["id"], item["change"]) for item in objects(self.coverage(run)["pending"])]
        self.assertIn(("CK-2", "definition"), pending)
        self.assertIn(("CK-1", "state"), pending)
        self.assertNotIn("CK-3", [identifier for identifier, _change in pending])
        self.assertIn("CK-2", out)


class Runs(Fixture):
    """Full, partial, bounded and review-only runs, and what each does to the cursor."""

    def setUp(self) -> None:
        super().setUp()
        self.world.standard_world()

    def resume_line(self) -> str:
        found = re.search(r"^Resume after: .*$", self.cursor_path.read_text(), re.M)
        return found.group(0) if found else ""

    def test_a_a_full_run_moves_the_boundary_to_the_pin(self) -> None:
        stem, run = self.start()
        self.complete(stem, run)
        line = self.resume_line()
        self.assertIn("`D2`", line)
        self.assertIn("patch `PATCHD2`", line)
        self.assertIn(f"pointer `{sha(self.world.head)}`", line)
        self.assertIn(f"[{stem}]({stem}.md)", line)
        coverage = (self.world.docs / "docs/guide" / f"{stem}.coverage.md").read_text()
        self.assertIn("```json", coverage)

    def test_b_a_gap_stops_the_boundary_and_is_listed_beyond_it(self) -> None:
        stem, run = self.start()
        self.complete(stem, run, {"B2": "gap"})
        text = self.cursor_path.read_text()
        self.assertIn("Resume after: `D1`", text)
        self.assertIn("Covered beyond the boundary: D2 (", text)
        self.assertIn("publication B2 is after the boundary", text)

    def test_c_until_marks_later_publications_outside_the_range(self) -> None:
        stem, run = self.start("--until", "B1")
        coverage = self.coverage(run)
        verdicts = {str(item["id"]): item["verdict"] for item in objects(coverage["publications"])}
        self.assertEqual(
            verdicts,
            {
                "B1": "unreviewed",
                "D1": "outside-range",
                "B2": "outside-range",
                "D2": "outside-range",
            },
        )
        self.complete(stem, run)
        self.assertIn("Resume after: `B1`", self.cursor_path.read_text())

    def test_d_until_must_name_a_publication_in_the_range(self) -> None:
        stem = self.pin("--until", "NOPE")
        status, _out, err = self.resume(stem)
        self.assertEqual(status, 1)
        self.assertIn("--until NOPE is not a publication", err)

    def test_e_a_review_only_run_leaves_the_cursor_byte_identical_and_unmoved(self) -> None:
        stem, run = self.start()
        self.complete(stem, run)
        self.publish_guide()
        before = self.cursor_path.read_bytes()
        self.world.batch("B3", ["PATCHB3"])
        self.world.publish_head()
        self.publish_guide()
        stem2, run2 = self.start("--mode", "review-only", at=CLOCK + 5000, cursor=True)
        self.judge(run2, {})
        self.report(stem2)
        status, out, err = self.finish(stem2, "--review-only")
        self.assertEqual(status, 0, err)
        self.assertIn("CURSOR.md is untouched", out)
        self.assertEqual(self.cursor_path.read_bytes(), before)
        self.publish_guide()
        # A later full run still lists B3: review-only coverage is not inherited.
        _stem3, run3 = self.start(at=CLOCK + 9000, cursor=True)
        inventory = json.loads((run3 / "inventory.json").read_text())
        self.assertEqual(
            [(i["id"], i["verdict"]) for i in inventory["publications"]], [("B3", "unreviewed")]
        )

    def test_f_a_scoped_run_covers_only_its_scope(self) -> None:
        stem, run = self.start("--mode", "scoped", "--scope", "CK-1")
        self.judge(run, {})
        self.report(stem)
        status, _out, err = self.finish(stem)
        self.assertEqual(status, 1)
        self.assertIn("a scoped run covers only its scope", err)
        coverage = self.coverage(run)
        for kind in ("publications", "issues"):
            for item in objects(coverage[kind]):
                if item["id"] != "CK-1":
                    item.update({"verdict": "outside-range", "depth": ""})
        self.save(run, coverage)
        status, _out, err = self.finish(stem)
        self.assertEqual(status, 0, err)
        # It placed no publication, so the boundary stays at the baseline.
        self.assertIn(self.baseline, self.cursor_path.read_text())

    def test_g_a_scoped_run_needs_a_scope(self) -> None:
        status, _out, err = run_main(
            ["start", "--baseline", self.baseline, "--mode", "scoped"], self.world
        )
        self.assertEqual(status, 1)
        self.assertIn("needs --scope", err)

    def test_h_start_without_a_cursor_or_baseline_is_refused(self) -> None:
        stem = self.pin(cursor=True)
        status, _out, err = self.resume(stem)
        self.assertEqual(status, 1)
        self.assertIn("no cursor boundary and no --baseline", err)

    def test_i_status_reports_the_cursor_and_pending_publications(self) -> None:
        status, out, err = run_main(["status"], self.world)
        self.assertEqual(status, 0, err)
        self.assertIn("cursor: none", out)
        stem, run = self.start("--until", "B1")
        self.complete(stem, run)
        self.publish_guide()
        status, out, err = run_main(["status"], self.world)
        self.assertEqual(status, 0, err)
        self.assertIn("cursor boundary: B1", out)
        self.assertIn("pending publications after the boundary: 3", out)
        self.assertIn("docs D1", out)


class Concurrency(Fixture):
    """The pin never moves; what changed after it is recorded as pending."""

    def setUp(self) -> None:
        super().setUp()
        self.world.standard_world()

    def test_recheck_records_later_publications_and_issue_changes_without_moving_the_pin(
        self,
    ) -> None:
        stem, run = self.start()
        self.judge(run, {})
        pin = json.loads((run / "run.json").read_text())["pointer_sha256"]
        judged = json.dumps(self.coverage(run)["publications"], sort_keys=True)
        self.world.batch("B3", ["PATCHB3"])
        self.world.publish_head()
        self.world.issue(3, "Third")
        self.world.edit(1, {"title": "Renamed"})
        status, out, err = run_main(["recheck", "--run", stem], self.world)
        self.assertEqual(status, 0, err)
        pending = self.coverage(run)["pending"]
        kinds = {(item["kind"], item.get("id")) for item in objects(pending)}
        self.assertIn(("publication", "B3"), kinds)
        self.assertIn(("issue", "CK-3"), kinds)
        self.assertIn(("issue", "CK-1"), kinds)
        self.assertEqual(json.loads((run / "run.json").read_text())["pointer_sha256"], pin)
        self.assertEqual(json.dumps(self.coverage(run)["publications"], sort_keys=True), judged)
        self.assertIn("recorded as pending; the pin is unchanged", out)
        self.report(stem)
        status, _out, err = self.finish(stem)
        self.assertEqual(status, 0, err)
        self.assertIn("publication B3 is after the boundary", self.cursor_path.read_text())


class Cursor(Fixture):
    def setUp(self) -> None:
        super().setUp()
        self.world.standard_world()

    def test_a_rebuild_cursor_equals_the_one_finish_wrote(self) -> None:
        stem, run = self.start()
        self.complete(stem, run, {"B2": "gap"})
        written = self.cursor_path.read_text()
        status, _out, err = run_main(
            ["rebuild-cursor", "--docs-copy", str(self.world.docs)], self.world
        )
        self.assertEqual(status, 0, err)
        self.assertEqual(self.cursor_path.read_text(), written)
        self.cursor_path.unlink()
        status, _out, err = run_main(
            ["rebuild-cursor", "--docs-copy", str(self.world.docs)], self.world
        )
        self.assertEqual(status, 0, err)
        self.assertEqual(self.cursor_path.read_text(), written)

    def test_b_an_older_run_finishing_later_does_not_move_the_boundary_back(self) -> None:
        older, older_run = self.start("--until", "B1", at=CLOCK)
        newer, newer_run = self.start(at=CLOCK + 10)
        self.judge(older_run, {})
        self.report(older)
        self.judge(newer_run, {})
        self.report(newer)
        status, _out, err = self.finish(newer)
        self.assertEqual(status, 0, err)
        self.assertIn("Resume after: `D2`", self.cursor_path.read_text())
        status, _out, err = self.finish(older)
        self.assertEqual(status, 0, err)
        self.assertIn("Resume after: `D2`", self.cursor_path.read_text())

    def test_b2_a_later_started_shorter_run_does_not_move_the_boundary_back(self) -> None:
        full, full_run = self.start(at=CLOCK)
        shorter, shorter_run = self.start("--until", "B1", at=CLOCK + 10)
        for stem, run in ((full, full_run), (shorter, shorter_run)):
            self.judge(run, {})
            self.report(stem)
            self.assertEqual(self.finish(stem)[0], 0)
        self.assertIn("Resume after: `D2`", self.cursor_path.read_text())
        # Rebuilt from the reports alone (no kept cursor to fall back on), the furthest boundary wins.
        self.cursor_path.unlink()
        rebuild = ["rebuild-cursor", "--docs-copy", str(self.world.docs)]
        self.assertEqual(run_main(rebuild, self.world)[0], 0)
        self.assertIn("Resume after: `D2`", self.cursor_path.read_text())

    def test_c_a_report_on_a_diverging_chain_is_noted_and_not_used(self) -> None:
        elsewhere = {
            "schema": ck_guide.SCHEMA,
            "stem": "20260101t000000z-deadbeef",
            "mode": "full",
            "completed_at": "2026-01-01T00:00:00Z",
            "boundary": {"id": "X9", "patch": "", "pointer_sha256": "e" * 64},
            "publications": [],
            "issues": [],
            "principles": {},
        }
        write(
            self.world.docs / "docs/guide/20260101t000000z-deadbeef.coverage.md",
            "# old\n\n```json\n" + json.dumps(elsewhere) + "\n```\n",
        )
        stem, run = self.start()
        self.complete(stem, run)
        text = self.cursor_path.read_text()
        self.assertIn("Resume after: `D2`", text)
        self.assertIn("20260101t000000z-deadbeef is on a diverging chain", text)

    def test_d_open_findings_come_from_report_headings(self) -> None:
        stem, run = self.start()
        self.judge(run, {}, findings=["GUIDE-1", "GUIDE-2"])
        self.report(
            stem, ["[#99] GUIDE-1. Tracked elsewhere", "[deferred] GUIDE-2. Waiting for the owner"]
        )
        status, _out, err = self.finish(stem)
        self.assertEqual(status, 0, err)
        text = self.cursor_path.read_text()
        self.assertIn(f"- {stem}/GUIDE-2 — Waiting for the owner — deferred", text)
        self.assertNotIn("GUIDE-1 —", text)

    def test_e_readings_carry_forward_from_the_latest_exercising_run(self) -> None:
        principle = {
            "section": "## Economy",
            "quote": QUOTE,
            "sha256": sha(QUOTE),
            "reading": "drifting",
            "note": "first",
        }
        stem, run = self.start("--until", "B1")
        self.judge(run, {}, principles={"vision.economy": principle})
        self.report(stem)
        self.assertEqual(self.finish(stem)[0], 0)
        self.publish_guide()
        stem2, run2 = self.start(at=CLOCK + 1000, cursor=True)
        later = dict(principle, reading="not exercised", note="")
        self.judge(run2, {}, principles={"vision.economy": later})
        self.report(stem2)
        self.assertEqual(self.finish(stem2)[0], 0)
        self.assertIn("| vision.economy | drifting |", self.cursor_path.read_text())
