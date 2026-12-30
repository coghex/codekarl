"""CK-51: guide helper chain, split-batch, public-path, and replay tests."""

import json
import os
import re
import shutil
import tempfile
from collections.abc import Callable
from pathlib import Path
from unittest import mock

from guide_fix import (
    CLOCK,
    Fixture,
    ck_guide,
    run_main,
    sha,
    write,
)


class Chain(Fixture):
    def setUp(self) -> None:
        super().setUp()
        self.world.standard_world()

    def test_01_a_correct_chain_is_walked_from_the_pin_to_the_baseline(self) -> None:
        stem, run = self.start()
        inventory = json.loads((run / "inventory.json").read_text())
        steps = [(item["kind"], item["id"]) for item in inventory["publications"]]
        self.assertEqual(steps, [("batch", "B1"), ("docs", "D1"), ("batch", "B2"), ("docs", "D2")])
        self.assertTrue(all(item["verdict"] == "unreviewed" for item in inventory["publications"]))
        self.assertEqual(inventory["pin"]["publication"], "D2")
        self.assertEqual(inventory["pin"]["pointer_sha256"], sha(self.world.head))
        self.assertEqual(inventory["baseline"]["pointer_sha256"], self.baseline)
        self.assertEqual(stem.split("-")[1], sha(self.world.head)[:8])
        # Patches from before the baseline have no publication record and are never refused.
        self.assertIn("PREBASELINE1", self.world.log_file.read_text())

    def test_02_a_missing_link_is_refused(self) -> None:
        (self.world.hub / ".pipeline/docs/journal/00000001.json").unlink()
        self.assert_start_refused("missing link")

    def test_03_two_records_producing_the_same_pointer_are_refused(self) -> None:
        journal = self.world.hub / ".pipeline/docs/journal"
        write(journal / "00000099.json", (journal / "00000001.json").read_text())
        self.assert_start_refused("two records produce")

    def test_04_a_stored_hash_that_does_not_match_its_bytes_is_refused(self) -> None:
        publishing = self.world.hub / ".pipeline/batches/B2/publishing.json"
        record = json.loads(publishing.read_text())
        record["pointer"] = record["pointer"].replace("B2", "B9")
        publishing.write_text(json.dumps(record))
        self.assert_start_refused("stored hash mismatch")

    def test_04b_a_manifest_whose_bytes_changed_is_refused(self) -> None:
        manifest = self.world.hub / ".pipeline/queue/B11.json"
        manifest.write_text(manifest.read_text() + " ")
        self.assert_start_refused("stored hash mismatch")

    def test_04c_a_docs_journal_row_with_a_wrong_previous_hash_is_refused(self) -> None:
        row = self.world.hub / ".pipeline/docs/journal/00000001.json"
        record = json.loads(row.read_text())
        record["prev_sha256"] = "0" * 64
        row.write_text(json.dumps(record))
        self.assert_start_refused("stored hash mismatch")

    def test_05_a_publication_patch_absent_from_the_log_is_refused(self) -> None:
        self.world.log_file.write_text(self.world.log_file.read_text().replace("PATCHB2\n", ""))
        self.assert_start_refused("PATCHB2 is absent from the given log")

    def test_06_an_unreachable_baseline_is_refused(self) -> None:
        self.assert_start_refused("is neither a recorded publication", baseline="f" * 64)
        stray_record = json.loads(self.world.pointer_text("stray"))
        stray_record["submissions"].append("X11")
        stray_record["integration"] = {"batch": "X1"}
        stray = json.dumps(stray_record, sort_keys=True, separators=(",", ":"))
        manifest = sha(self.world.manifest("X11", ["PATCHX1"], ("CK-1",)).read_bytes())
        directory = self.world.hub / ".pipeline/batches/X1"
        write(
            directory / "frozen.json",
            json.dumps(
                {
                    "batch": "X1",
                    "base_pointer_sha256": sha("nowhere"),
                    "members": [{"id": "X11", "manifest_sha256": manifest}],
                }
            ),
        )
        write(
            directory / "validated.json",
            json.dumps(
                {
                    "base_pointer_sha256": sha("nowhere"),
                    "members": ["X11"],
                    "membership_manifest_sha256": [manifest],
                }
            ),
        )
        write(directory / "publishing.json", json.dumps({"pointer": stray, "sha256": sha(stray)}))
        self.assert_start_refused("never reached", baseline=sha(stray))

    def assert_start_refused(self, needle: str, baseline: str | None = None) -> None:
        """Pin, then try to build the inventory with the fixture's baseline (or `baseline`)."""
        self.salted = getattr(self, "salted", 0) + 1
        chosen = baseline or self.baseline
        status, out, err = run_main(
            ["start", "--baseline", chosen], self.world, at=CLOCK + self.salted
        )
        self.assertEqual(status, 0, err)
        found = re.search(r"pinned (\S+) at", out)
        self.assertIsNotNone(found)
        stem = found.group(1) if found else ""
        self.refused(
            [
                "start",
                "--resume",
                stem,
                "--copy",
                str(self.world.copy),
                "--log",
                str(self.world.log_file),
            ],
            needle,
        )


class SplitBatch(Fixture):
    """A batch that froze two submissions and published one, as the real batch 1792958797582485000."""

    def setUp(self) -> None:
        super().setUp()
        self.world.issue(1, "Published")
        self.world.issue(3, "Rejected", state="closed")
        self.world.batch("S1", ["PATCHS1"], ("CK-1",), rejected=(["PATCHREJ"], ("CK-3",)))
        self.directory = self.world.hub / ".pipeline/batches/S1"

    def edit(self, name: str, change: Callable[[dict[str, object]], None]) -> None:
        path = self.directory / f"{name}.json"
        record = json.loads(path.read_text())
        change(record)
        path.write_text(json.dumps(record))

    def repoint(self, change: Callable[[dict[str, object]], None]) -> None:
        """Rewrite the published pointer (and every record of its hash) as a different pointer."""
        record = json.loads(self.world.head)
        change(record)
        text = json.dumps(record, sort_keys=True, separators=(",", ":"))
        self.world.pointers[-1] = text
        write(
            self.directory / "publishing.json", json.dumps({"pointer": text, "sha256": sha(text)})
        )
        self.edit("published", lambda marker: marker.update(pointer_sha256=sha(text)))

    def refuse(self, needle: str, *, drop: str = "") -> None:
        self.world.publish_head()
        if drop:
            self.world.log_file.write_text(self.world.log_file.read_text().replace(drop, ""))
        stem = self.pin()
        copy, log = str(self.world.copy), str(self.world.log_file)
        self.refused(["start", "--resume", stem, "--copy", copy, "--log", log], needle)

    def test_a_only_the_published_member_is_inventoried(self) -> None:
        self.world.publish_head()
        self.assertEqual(
            sorted(path.name for path in self.directory.glob("*.json")),
            ["frozen.json", "published.json", "publishing.json", "validated.json"],
        )
        frozen = json.loads((self.directory / "frozen.json").read_text())
        self.assertEqual([m["id"] for m in frozen["members"]], ["S11", "S12"])
        stem, run = self.start()
        inventory = json.loads((run / "inventory.json").read_text())
        (batch,) = inventory["publications"]
        self.assertEqual(batch["id"], "S1")
        self.assertEqual([m["id"] for m in batch["members"]], ["S11"])
        self.assertEqual(batch["hashes"], ["PATCHS1"])
        self.assertEqual([m["issues"] for m in batch["members"]], [["CK-1"]])
        self.assertNotIn("PATCHREJ", (run / "inventory.json").read_text())
        self.assertNotIn("CK-3", [issue["id"] for issue in inventory["issues"]])
        self.assertTrue(stem)

    def test_b_the_log_has_only_the_published_members_hashes(self) -> None:
        self.world.publish_head()
        self.assertNotIn("PATCHREJ", self.world.log_file.read_text())
        self.start()

    def test_c_removing_a_genuinely_published_patch_still_fails(self) -> None:
        self.refuse("PATCHS1 is absent from the given log", drop="PATCHS1\n")

    def test_d_a_rejected_patch_present_in_the_log_is_not_inventoried(self) -> None:
        self.world.publish_head()
        self.world.log_file.write_text(self.world.log_file.read_text() + "PATCHREJ\n")
        _stem, run = self.start()
        self.assertNotIn("PATCHREJ", (run / "inventory.json").read_text())

    def test_e_a_batch_without_validated_json_is_refused(self) -> None:
        (self.directory / "validated.json").unlink()
        self.refuse("validated.json is missing")

    def test_f_validated_names_a_submission_the_batch_never_froze(self) -> None:
        def change(record: dict[str, object]) -> None:
            record["members"] = ["S19"]

        self.edit("validated", change)
        self.refuse("S19, which frozen.json did not freeze")

    def test_g_validated_binds_another_manifest_than_the_frozen_one(self) -> None:
        self.edit("validated", lambda record: record.update(membership_manifest_sha256=["0" * 64]))
        self.refuse("differs from the frozen one")

    def test_h_validated_manifest_hashes_must_match_the_members(self) -> None:
        self.edit("validated", lambda record: record.update(membership_manifest_sha256=[]))
        self.refuse("1 members but 0 manifest hashes")

    def test_i_validated_for_another_base_is_refused(self) -> None:
        self.edit("validated", lambda record: record.update(base_pointer_sha256="1" * 64))
        self.refuse("validated.json is for base")

    def test_j_validated_must_list_a_member_once_and_at_least_one(self) -> None:
        self.edit(
            "validated", lambda record: record.update(members=[], membership_manifest_sha256=[])
        )
        self.refuse("lists no published member")

    def test_k_malformed_validated_membership_is_refused(self) -> None:
        self.edit("validated", lambda record: record.update(members="S11"))
        self.refuse("expected a JSON array")

    def test_l_the_pointer_must_end_with_the_validated_members(self) -> None:
        self.repoint(lambda record: record.update(submissions=["S12"]))
        self.refuse("do not end with the validated members S11")

    def test_m_a_rejected_member_in_the_published_pointer_is_refused(self) -> None:
        self.repoint(lambda record: record.update(submissions=["S12", "S11"]))
        self.refuse("submission S12 is in the published pointer but was not validated")

    def test_n_a_pointer_that_is_not_schema_2_is_refused(self) -> None:
        self.repoint(lambda record: record.update(schema=1))
        self.refuse("not a schema 2 pointer")

    def test_o_a_frozen_member_listed_twice_is_refused(self) -> None:
        def change(record: dict[str, object]) -> None:
            members = record["members"]
            assert isinstance(members, list)
            members.append(members[0])

        self.edit("frozen", change)
        self.refuse("lists submission S11 twice")

    def test_p_a_rejected_members_patches_published_later_belong_to_the_later_batch(self) -> None:
        self.world.batch("S2", ["PATCHREJ"], ("CK-3",))
        self.world.publish_head()
        self.assertIn("PATCHREJ", self.world.log_file.read_text())
        _stem, run = self.start()
        inventory = json.loads((run / "inventory.json").read_text())
        found = {item["id"]: item for item in inventory["publications"]}
        self.assertEqual(list(found), ["S1", "S2"])
        self.assertEqual(found["S1"]["hashes"], ["PATCHS1"])
        self.assertEqual([m["issues"] for m in found["S1"]["members"]], [["CK-1"]])
        self.assertEqual(found["S2"]["hashes"], ["PATCHREJ"])
        self.assertEqual([m["issues"] for m in found["S2"]["members"]], [["CK-3"]])
        self.assertIn("CK-3", [issue["id"] for issue in inventory["issues"]])

    def test_q_the_rejected_issue_is_not_in_range_before_the_later_batch(self) -> None:
        self.world.batch("S2", ["PATCHREJ"], ("CK-3",))
        self.world.publish_head()
        _stem, run = self.start("--until", "S1")
        inventory = json.loads((run / "inventory.json").read_text())
        self.assertNotIn("CK-3", [issue["id"] for issue in inventory["issues"]])

    def test_r_a_pointer_integration_that_names_another_batch_is_refused(self) -> None:
        self.repoint(lambda record: record.update(integration={"batch": "S9"}))
        self.refuse("integration names batch 'S9', not S1")


class PublicPaths(Fixture):
    """The reports are tracked and mirrored: they record no absolute path into the user's home."""

    def setUp(self) -> None:
        super().setUp()
        self.world.standard_world()
        # The fixture's copies, log and hub sit under this temporary "home"
        self.real_home = Path.home()
        patch = mock.patch.dict(os.environ, {"HOME": str(self.world.base)})
        patch.start()
        self.addCleanup(patch.stop)

    def test_a_the_inventory_and_coverage_record_hub_relative_and_home_relative_paths(self) -> None:
        _stem, run = self.start()
        inventory = json.loads((run / "inventory.json").read_text())
        self.assertEqual(inventory["pin"]["repo"], ".pipeline/checkpoints/head")
        self.assertEqual(inventory["review_copy"]["path"], "~/copy")
        self.assertEqual(inventory["review_copy"]["log"], "~/log.txt")
        self.assertEqual(self.coverage(run)["pin"], inventory["pin"])
        self.assertEqual(self.coverage(run)["review_copy"], inventory["review_copy"])

    def test_b_a_finished_report_holds_the_home_path_nowhere(self) -> None:
        stem, run = self.start()
        self.complete(stem, run)
        report = self.world.docs / "docs" / "guide" / f"{stem}.coverage.md"
        text = report.read_text()
        self.assertIn(".pipeline/checkpoints/head", text)
        self.assertNotIn(str(self.world.base), text)
        self.assertNotIn(str(self.real_home), text)

    def test_c_a_path_outside_the_hub_and_the_home_is_kept_as_given(self) -> None:
        hub = ck_guide.Hub(self.world.hub, self.world.meta)
        with tempfile.TemporaryDirectory(prefix="ck-guide-outside-") as outside:
            elsewhere = Path(outside).resolve() / "log.txt"
            with mock.patch.dict(os.environ, {"HOME": str(Path(outside).resolve() / "other")}):
                self.assertEqual(ck_guide.display_path(hub, elsewhere), str(elsewhere))
                self.assertEqual(ck_guide.display_path(hub, self.world.hub), ".")

    def test_d_a_path_that_leaves_the_home_is_recorded_resolved_never_as_given(self) -> None:
        hub = ck_guide.Hub(self.world.hub, self.world.meta)
        home = self.world.base
        outside = home.parent / f"{home.name}-outside"
        (outside / "copy").mkdir(parents=True)
        (home / "link").symlink_to(outside)
        for given in (home / ".." / outside.name / "copy", home / "link" / "copy"):
            shown = ck_guide.display_path(hub, given)
            self.assertEqual(shown, str(outside / "copy"))
            self.assertNotIn("..", shown)
            self.assertNotIn(f"{home}/", shown)
        shutil.rmtree(outside)


class Replay(Fixture):
    """Docs publications record queued hashes, and the receipt the hashes actually published."""

    def build(self, queued: list[str], published: list[str]) -> None:
        self.world.issue(1, "First")
        self.world.batch("B1", ["PATCHB1"])
        self.world.docs_publication("D1", queued, published)
        self.world.publish_head()

    def test_a_replayed_publication_uses_the_receipts_hashes(self) -> None:
        self.build(["QUEUEDHASH"], ["REPLAYEDHASH"])
        _stem, run = self.start()
        inventory = json.loads((run / "inventory.json").read_text())
        docs = inventory["publications"][1]
        self.assertEqual(docs["hashes"], ["REPLAYEDHASH"])
        self.assertEqual(docs["queued_hashes"], ["QUEUEDHASH"])
        self.assertNotIn("QUEUEDHASH", self.world.log_file.read_text())

    def test_b_a_published_hash_absent_from_the_log_is_refused(self) -> None:
        self.build(["QUEUEDHASH"], ["REPLAYEDHASH"])
        self.world.log_file.write_text(
            self.world.log_file.read_text().replace("REPLAYEDHASH\n", "")
        )
        stem = self.pin()
        status, _out, err = self.resume(stem)
        self.assertEqual(status, 1)
        self.assertIn("REPLAYEDHASH is absent from the given log", err)

    def test_c_a_missing_receipt_is_refused(self) -> None:
        self.build(["Q"], ["Q"])
        (self.world.hub / ".pipeline/docs/receipts/D1.json").unlink()
        stem = self.pin()
        status, _out, err = self.resume(stem)
        self.assertEqual(status, 1)
        self.assertIn("receipt of D1 is missing", err)

    def test_d_a_receipt_without_hashes_is_refused(self) -> None:
        self.build(["Q"], ["Q"])
        path = self.world.hub / ".pipeline/docs/receipts/D1.json"
        record = json.loads(path.read_text())
        del record["hashes"]
        path.write_text(json.dumps(record))
        stem = self.pin()
        status, _out, err = self.resume(stem)
        self.assertEqual(status, 1)
        self.assertIn("missing `hashes`", err)

    def test_e_a_receipt_fingerprint_that_differs_from_the_journal_is_refused(self) -> None:
        self.build(["Q"], ["Q"])
        path = self.world.hub / ".pipeline/docs/receipts/D1.json"
        record = json.loads(path.read_text())
        record["fingerprint"] = {"files": {}, "hashes": ["OTHER"]}
        path.write_text(json.dumps(record))
        stem = self.pin()
        status, _out, err = self.resume(stem)
        self.assertEqual(status, 1)
        self.assertIn("fingerprint that differs", err)


if __name__ == "__main__":
    import unittest

    import test_guide_documents
    import test_guide_runs
    import test_guide_validation

    for _mod in (test_guide_runs, test_guide_validation, test_guide_documents):
        for _name in dir(_mod):
            _obj = getattr(_mod, _name)
            if (
                isinstance(_obj, type)
                and issubclass(_obj, unittest.TestCase)
                and _obj is not Fixture
            ):
                globals()[_name] = _obj
    unittest.main()
