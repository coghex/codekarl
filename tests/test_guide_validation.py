"""CK-51: guide helper validation, binding, published-cursor, and provenance tests."""

import functools
import json
import shutil
from collections.abc import Callable
from pathlib import Path

from guide_fix import (
    CLOCK,
    QUOTE,
    VISION,
    Fixture,
    objects,
    replace_key,
    run_main,
    sha,
    write,
)


class Validation(Fixture):
    def setUp(self) -> None:
        super().setUp()
        self.world.standard_world()
        self.stem, self.run_dir = self.start()
        self.principle = {
            "section": "## Economy",
            "quote": QUOTE,
            "sha256": sha(QUOTE),
            "reading": "aligned",
            "note": "",
        }

    def invalid(self, needle: str, *, headings: list[str] | None = None) -> None:
        self.report(self.stem, headings)
        status, _out, err = self.finish(self.stem)
        self.assertEqual(status, 1, err)
        self.assertIn(needle, err)
        self.assertFalse((self.world.docs / "docs/guide/CURSOR.md").exists())
        status, _out, err = run_main(
            ["validate", "--run", self.stem, "--docs-copy", str(self.world.docs)], self.world
        )
        self.assertEqual(status, 1)
        self.assertIn(needle, err)

    def test_a_a_valid_judgment_finishes_and_validates(self) -> None:
        self.judge(self.run_dir, {}, principles={"vision.economy": self.principle})
        self.report(self.stem)
        status, out, err = run_main(
            ["validate", "--run", self.stem, "--docs-copy", str(self.world.docs)], self.world
        )
        self.assertEqual(status, 0, err)
        self.assertIn("coverage is valid", out)

    def test_b_unreviewed_items_are_refused(self) -> None:
        self.invalid("is still unreviewed")

    def test_c_a_gap_needs_a_reason(self) -> None:
        self.judge(self.run_dir, {"B2": "gap"})
        coverage = self.coverage(self.run_dir)
        for item in objects(coverage["publications"]):
            item["note"] = ""
        self.save(self.run_dir, coverage)
        self.invalid("is a gap without a reason")

    def test_d_a_reviewed_item_needs_a_depth(self) -> None:
        self.judge(self.run_dir, {})
        coverage = self.coverage(self.run_dir)
        objects(coverage["publications"])[0]["depth"] = ""
        self.save(self.run_dir, coverage)
        self.invalid("is reviewed without a `depth`")

    def test_e_a_missing_verdict_is_refused(self) -> None:
        self.judge(self.run_dir, {})
        coverage = self.coverage(self.run_dir)
        del objects(coverage["publications"])[0]["verdict"]
        self.save(self.run_dir, coverage)
        self.invalid("has no verdict")

    def test_f_principle_keys_and_pinned_text(self) -> None:
        for change, needle in (
            ({"key": "economy"}, "is not of the form `vision.some-name`"),
            ({"quote": "Invented words."}, "the quote is not in docs/vision.md at the pin"),
            ({"sha256": "0" * 64}, "is not the SHA-256 of its quote"),
            ({"section": "## Nowhere"}, "is not in docs/vision.md at the pin"),
            ({"reading": "excellent"}, "reading must be one of"),
            ({"reading": ""}, "has no pinned `reading`"),
        ):
            with self.subTest(needle=needle):
                entry = dict(self.principle)
                key = str(change.pop("key", "vision.economy"))
                entry.update(change)
                self.judge(self.run_dir, {}, principles={key: entry})
                self.invalid(needle)

    def test_g_finding_ids_and_report_headings_must_agree_both_ways(self) -> None:
        self.judge(self.run_dir, {}, findings=["GUIDE-1"])
        self.invalid("finding GUIDE-1 is in the coverage but has no report heading")
        self.judge(self.run_dir, {}, findings=[])
        self.invalid(
            "has a heading for GUIDE-2 that the coverage does not list",
            headings=["[deferred] GUIDE-2. Something"],
        )

    def test_h_a_run_is_not_started_twice_over_its_judgments(self) -> None:
        status, _out, err = self.resume(self.stem)
        self.assertEqual(status, 1)
        self.assertIn("already has coverage.json", err)

    def test_i_an_unknown_or_malformed_run_stem_is_refused(self) -> None:
        for stem in ("nonsense", "20260101t000000z-abcdef01"):
            status, _out, err = run_main(["recheck", "--run", stem], self.world)
            self.assertEqual(status, 1)
            self.assertIn("ck-guide:", err)


class Binding(Fixture):
    """B1: the coverage is the inventory's, in order; only the judgment fields may differ."""

    def setUp(self) -> None:
        super().setUp()
        self.world.standard_world()

    def edited(self, run: Path, stem: str, edit: Callable[[dict[str, object]], None]) -> None:
        """Start again from the helper's skeleton, judge it, apply one edit and save the result."""
        skeleton = run / "skeleton.json"
        if skeleton.exists():
            (run / "coverage.json").write_text(skeleton.read_text())
        else:
            skeleton.write_text((run / "coverage.json").read_text())
        self.judge(run, {})
        coverage = self.coverage(run)
        edit(coverage)
        self.save(run, coverage)
        self.report(stem)

    def refuse_finish(self, stem: str, needle: str) -> None:
        status, _out, err = self.finish(stem)
        self.assertEqual(status, 1, err)
        self.assertIn(needle, err)
        self.assertFalse(self.cursor_path.exists())
        status, _out, err = run_main(["validate", "--run", stem], self.world)
        self.assertEqual(status, 1)
        self.assertIn(needle, err)

    def test_a_later_verdicts_cannot_be_edited_after_until(self) -> None:
        stem, run = self.start("--until", "B1")

        def reopen(coverage: dict[str, object]) -> None:
            for item in objects(coverage["publications"]):
                item.update({"verdict": "reviewed", "depth": "code/tests"})

        self.edited(run, stem, reopen)
        self.refuse_finish(stem, "is outside the run's range (--until) and cannot be reviewed")

    def test_b_a_gap_cannot_be_removed_from_the_coverage(self) -> None:
        stem, run = self.start()

        def drop_gap(coverage: dict[str, object]) -> None:
            coverage["publications"] = [
                item for item in objects(coverage["publications"]) if item["id"] != "B2"
            ]

        self.edited(run, stem, drop_gap)
        self.refuse_finish(stem, "coverage publications do not match the inventory (missing: B2")

    def test_c_extra_reordered_and_altered_items_are_refused(self) -> None:
        stem, run = self.start()

        def extra(coverage: dict[str, object]) -> None:
            coverage["issues"] = [
                *objects(coverage["issues"]),
                {"id": "CK-99", "verdict": "reviewed", "depth": "x"},
            ]

        self.edited(run, stem, extra)
        self.refuse_finish(stem, "extra: CK-99")

        def reorder(coverage: dict[str, object]) -> None:
            coverage["issues"] = list(reversed(objects(coverage["issues"])))
            coverage["publications"] = list(reversed(objects(coverage["publications"])))

        self.edited(run, stem, reorder)
        self.refuse_finish(stem, "order differs")

        def alter(coverage: dict[str, object]) -> None:
            objects(coverage["publications"])[0]["hashes"] = ["FORGED"]
            objects(coverage["issues"])[0]["definition_sha256"] = "0" * 64

        self.edited(run, stem, alter)
        self.refuse_finish(stem, "mechanical field `hashes` differs from the inventory")
        self.refuse_finish(stem, "mechanical field `definition_sha256` differs from the inventory")

    def test_d_inherited_and_outside_range_need_the_inventorys_evidence(self) -> None:
        stem, run = self.start()

        def claim(coverage: dict[str, object]) -> None:
            objects(coverage["publications"])[0]["verdict"] = "inherited"
            objects(coverage["publications"])[1]["verdict"] = "outside-range"

        self.edited(run, stem, claim)
        self.refuse_finish(stem, "is marked inherited, but no earlier guide report covers it")
        self.refuse_finish(stem, "is marked outside-range but is inside the run's range")

    def test_e_mode_scope_pin_and_documents_are_the_runs(self) -> None:
        stem, run = self.start()
        for key, value in (
            ("mode", "review-only"),
            ("scope", ["CK-1"]),
            ("pin", {"pointer_sha256": "0" * 64}),
            ("until", "B1"),
            ("documents", []),
        ):
            with self.subTest(key=key):
                self.edited(run, stem, functools.partial(replace_key, key, value))
                self.refuse_finish(stem, f"coverage `{key}` differs from the run's recorded value")

    def test_f_review_only_must_match_the_runs_mode_both_ways(self) -> None:
        stem, run = self.start()
        self.judge(run, {})
        self.report(stem)
        status, _out, err = self.finish(stem, "--review-only")
        self.assertEqual(status, 1)
        self.assertIn("--review-only goes with a run started as --mode review-only", err)
        review, review_run = self.start("--mode", "review-only", at=CLOCK + 50)
        self.judge(review_run, {})
        self.report(review)
        status, _out, err = self.finish(review)
        self.assertEqual(status, 1)
        self.assertIn("--review-only goes with a run started as --mode review-only", err)
        self.assertFalse((self.world.docs / "docs/guide" / f"{review}.coverage.md").exists())


class PublishedCursor(Fixture):
    """B2: a docs copy that is behind the published guide files cannot move the cursor back."""

    def setUp(self) -> None:
        super().setUp()
        self.world.standard_world()

    def stale_copy(self) -> Path:
        stale = self.world.base / "stale-docs"
        (stale / "docs" / "guide").mkdir(parents=True)
        return stale

    def publish_newer(self) -> str:
        newer, newer_run = self.start(at=CLOCK + 10)
        self.judge(
            newer_run,
            {},
            findings=["GUIDE-1"],
            principles={
                "vision.economy": {
                    "section": "## Economy",
                    "quote": QUOTE,
                    "sha256": sha(QUOTE),
                    "reading": "drifting",
                    "note": "newer",
                }
            },
        )
        self.report(newer, ["[deferred] GUIDE-1. Newer finding"])
        self.assertEqual(self.finish(newer)[0], 0)
        self.publish_guide()
        return newer

    def test_a_an_older_run_finishing_from_a_stale_copy_keeps_the_published_boundary(self) -> None:
        older, older_run = self.start("--until", "B1", at=CLOCK)
        newer = self.publish_newer()
        stale = self.stale_copy()
        self.judge(older_run, {})
        write(stale / "docs/guide" / f"{older}.md", "# Older\n\nStatus legend\n")
        status, _out, err = run_main(
            ["finish", "--run", older, "--docs-copy", str(stale)], self.world
        )
        self.assertEqual(status, 0, err)
        text = (stale / "docs/guide/CURSOR.md").read_text()
        self.assertIn("Resume after: `D2`", text)
        self.assertNotIn("Resume after: `B1`", text)
        self.assertIn(f"{newer}/GUIDE-1 — Newer finding — deferred", text)
        self.assertIn("| vision.economy | drifting |", text)

    def test_b_rebuild_from_a_stale_copy_merges_the_published_files(self) -> None:
        older, older_run = self.start("--until", "B1", at=CLOCK)
        newer = self.publish_newer()
        stale = self.stale_copy()
        self.judge(older_run, {})
        write(stale / "docs/guide" / f"{older}.md", "# Older\n\nStatus legend\n")
        self.assertEqual(
            run_main(["finish", "--run", older, "--docs-copy", str(stale)], self.world)[0], 0
        )
        (stale / "docs/guide/CURSOR.md").unlink()
        status, _out, err = run_main(["rebuild-cursor", "--docs-copy", str(stale)], self.world)
        self.assertEqual(status, 0, err)
        text = (stale / "docs/guide/CURSOR.md").read_text()
        self.assertIn("Resume after: `D2`", text)
        self.assertIn(f"{newer}/GUIDE-1", text)

    def test_c_a_cursor_with_no_report_behind_it_is_kept(self) -> None:
        stem, run = self.start("--until", "B1")
        self.complete(stem, run)
        self.publish_guide()
        shutil.rmtree(self.world.checkpoint / "docs/guide")
        # The published cursor alone (the reports are gone) still fixes the boundary.
        write(
            self.world.checkpoint / "docs/guide/CURSOR.md",
            f"# Guide cursor\n\nResume after: `D1` · pointer `{sha(self.world.pointers[2])}`\n",
        )
        status, _out, err = run_main(
            ["rebuild-cursor", "--docs-copy", str(self.world.docs)], self.world
        )
        self.assertEqual(status, 0, err)
        self.assertIn("Resume after: `D1`", self.cursor_path.read_text())


class Provenance(Fixture):
    """B3: the true origin of the vision, its pinned bytes, and the executable flags."""

    def test_a_the_vision_origin_may_precede_the_baseline(self) -> None:
        self.world.standard_world()
        _stem, run = self.start(baseline="D1")
        inventory = json.loads((run / "inventory.json").read_text())
        self.assertEqual([item["id"] for item in inventory["publications"]], ["B2", "D2"])
        vision = next(d for d in inventory["documents"] if d["path"] == "docs/vision.md")
        self.assertEqual(vision["publication"], "D1")

    def test_b_a_vision_no_recorded_publication_changed_has_no_origin(self) -> None:
        self.world.batch("B1", ["PATCHB1"])
        self.world.docs_publication("D1", ["PATCHD1"], ["PATCHD1"], ("docs/other.md",))
        self.world.publish_head()
        _stem, run = self.start()
        vision = next(
            d
            for d in json.loads((run / "inventory.json").read_text())["documents"]
            if d["path"] == "docs/vision.md"
        )
        self.assertEqual(vision["publication"], "")

    def test_c_the_pinned_bytes_are_copied_and_used_for_the_principle_checks(self) -> None:
        self.world.standard_world()
        stem, run = self.start()
        self.assertEqual((run / "pinned/docs/vision.md").read_text(), VISION)
        # The checkpoint's vision disappears after the start: the stored copy still decides.
        (self.world.checkpoint / "docs/vision.md").unlink()
        invented = {
            "section": "## Invented",
            "quote": "A made up promise.",
            "sha256": sha("A made up promise."),
            "reading": "aligned",
            "note": "",
        }
        self.judge(run, {}, principles={"vision.invented": invented})
        self.report(stem)
        status, _out, err = self.finish(stem)
        self.assertEqual(status, 1, err)
        self.assertIn("the quote is not in docs/vision.md at the pin", err)
        self.assertIn("the section `## Invented` is not in docs/vision.md at the pin", err)

    def test_d_a_missing_or_altered_stored_copy_refuses_the_principles(self) -> None:
        self.world.standard_world()
        stem, run = self.start()
        principle = {
            "section": "## Economy",
            "quote": QUOTE,
            "sha256": sha(QUOTE),
            "reading": "aligned",
            "note": "",
        }
        self.judge(run, {}, principles={"vision.economy": principle})
        self.report(stem)
        stored = run / "pinned/docs/vision.md"
        stored.write_text(VISION + "\nA later edit.\n")
        status, _out, err = self.finish(stem)
        self.assertEqual(status, 1)
        self.assertIn("stored copy of docs/vision.md is missing or does not match", err)
        stored.unlink()
        status, _out, err = self.finish(stem)
        self.assertEqual(status, 1)
        self.assertIn("stored copy of docs/vision.md is missing or does not match", err)
        stored.write_text(VISION)
        self.assertEqual(self.finish(stem)[0], 0)

    def test_e_a_checkpoint_vision_that_differs_from_the_pin_is_refused_at_start(self) -> None:
        self.world.standard_world()
        (self.world.checkpoint / "docs/vision.md").write_text(VISION + "\nUnpublished.\n")
        stem = self.pin()
        status, _out, err = self.resume(stem)
        self.assertEqual(status, 1)
        self.assertIn("does not match the pin's fingerprint", err)

    def test_f_the_executable_flag_is_part_of_the_copy_check(self) -> None:
        self.world.executable = {"src/lib.rs"}
        self.world.standard_world()
        self.assertEqual(self.start()[0][:8], self.start(at=CLOCK + 1)[0][:8])
        self.world.copy.joinpath("src/lib.rs").chmod(0o644)
        stem = self.pin(at=CLOCK + 2)
        status, _out, err = self.resume(stem)
        self.assertEqual(status, 1)
        self.assertIn("src/lib.rs has a different executable flag", err)

    def test_g_a_copy_made_executable_that_the_pin_records_as_plain_is_refused(self) -> None:
        self.world.standard_world()
        self.world.copy.joinpath("src/lib.rs").chmod(0o755)
        stem = self.pin()
        status, _out, err = self.resume(stem)
        self.assertEqual(status, 1)
        self.assertIn("src/lib.rs has a different executable flag", err)

    def finish_text(self, stem: str) -> tuple[int, str]:
        status, _out, err = self.finish(stem)
        return status, err

    def test_h_a_vision_the_pin_lists_but_the_checkpoint_cannot_provide_is_refused_at_start(
        self,
    ) -> None:
        self.world.standard_world()
        (self.world.checkpoint / "docs/vision.md").unlink()
        stem = self.pin()
        status, _out, err = self.resume(stem)
        self.assertEqual(status, 1)
        self.assertIn("the pinned docs/vision.md cannot be read from the checkpoint", err)
        self.assertFalse(
            (self.world.hub / ".pipeline/coordination/guide" / stem / "coverage.json").exists()
        )

    def test_i_a_vision_absent_from_the_fingerprint_is_recorded_as_absent(self) -> None:
        del self.world.files["docs/vision.md"]
        self.world.standard_world()
        stem, run = self.start()
        vision = next(
            d
            for d in json.loads((run / "inventory.json").read_text())["documents"]
            if d["path"] == "docs/vision.md"
        )
        self.assertEqual((vision["absent"], vision["sha256"]), (True, ""))
        self.assertFalse((run / "pinned/docs/vision.md").exists())
        self.judge(run, {})
        self.report(stem)
        self.assertEqual(
            self.finish(stem)[0], 0, "no principles: an absent vision is only recorded"
        )

    def test_i2_principles_need_a_vision_the_pin_lists(self) -> None:
        del self.world.files["docs/vision.md"]
        self.world.standard_world()
        stem, run = self.start()
        principle = {
            "section": "## Economy",
            "quote": QUOTE,
            "sha256": sha(QUOTE),
            "reading": "aligned",
            "note": "",
        }
        self.judge(run, {}, principles={"vision.economy": principle})
        self.report(stem)
        status, err = self.finish_text(stem)
        self.assertEqual(status, 1)
        self.assertIn("no usable pinned docs/vision.md", err)

    def test_j_a_missing_or_altered_stored_vision_is_refused_even_with_no_principles(self) -> None:
        self.world.standard_world()
        stem, run = self.start()
        self.judge(run, {})
        self.report(stem)
        stored = run / "pinned/docs/vision.md"
        stored.write_text(VISION + "\nA later edit.\n")
        status, err = self.finish_text(stem)
        self.assertEqual(status, 1)
        self.assertIn("stored copy of docs/vision.md is missing or does not match", err)
        stored.unlink()
        status, err = self.finish_text(stem)
        self.assertEqual(status, 1)
        self.assertIn("stored copy of docs/vision.md is missing or does not match", err)
        status, _out, err = run_main(["validate", "--run", stem], self.world)
        self.assertEqual(status, 1)
        self.assertIn("stored copy of docs/vision.md", err)
        self.assertFalse(self.cursor_path.exists())
        stored.write_text(VISION)
        self.assertEqual(self.finish(stem)[0], 0)

    def contract_world(self) -> None:
        self.world.files["docs/design.md"] = "# design\n"
        self.world.batch("B1", ["PATCHB1"])
        self.world.docs_publication(
            "D1", ["PATCHD1"], ["PATCHD1"], ("docs/design.md", "docs/gone.md")
        )
        self.world.issue(1, "First")
        self.world.publish_head()

    def test_k_a_missing_or_altered_stored_contract_is_refused(self) -> None:
        self.contract_world()
        stem, run = self.start()
        documents = {
            d["path"]: d for d in json.loads((run / "inventory.json").read_text())["documents"]
        }
        self.assertEqual(documents["docs/design.md"]["publication"], "D1")
        self.assertIs(
            documents["docs/gone.md"]["absent"], True, "a deleted contract is recorded as absent"
        )
        self.judge(run, {})
        self.report(stem)
        stored = run / "pinned/docs/design.md"
        stored.write_text("# design\naltered\n")
        status, err = self.finish_text(stem)
        self.assertEqual(status, 1)
        self.assertIn("stored copy of docs/design.md is missing or does not match", err)
        stored.unlink()
        status, err = self.finish_text(stem)
        self.assertEqual(status, 1)
        self.assertIn("stored copy of docs/design.md is missing or does not match", err)
        stored.write_text("# design\n")
        self.assertEqual(self.finish(stem)[0], 0)

    def test_l_a_contract_the_pin_lists_but_the_checkpoint_lacks_is_refused_at_start(self) -> None:
        self.contract_world()
        (self.world.checkpoint / "docs/design.md").unlink()
        stem = self.pin()
        status, _out, err = self.resume(stem)
        self.assertEqual(status, 1)
        self.assertIn("the pinned docs/design.md cannot be read from the checkpoint", err)
