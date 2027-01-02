"""Batch gate crash recovery, drift handling and CLI edge cases."""

import contextlib
import io
import json
import os
import shutil
import subprocess
import sys
import textwrap
import unittest
from collections.abc import Mapping
from pathlib import Path
from typing import IO, cast
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from batch_fix import BatchGateBase
from gate import (
    batch,
    docsqueue,
    locks,
    pointer,
    postpublish,
)
from gate import cli as gate_cli


class BatchGateRecovery(BatchGateBase):
    def test_single_12c_ambiguous_or_non_finite_evidence_needs_a_review(self) -> None:
        head = "check: recipe full; watchdog 2700 s; steps fmt,test"
        took = ["check: step fmt took 1.0 s", "check: step test took 2.0 s"]
        full = "check full: fmt ok, test ok => PASS"
        huge = "9" * 400  # overflows a float to infinity
        cases = {
            "quick-pass-then-full-fail": (
                [head, *took, "check quick: fmt ok => PASS", "check full: fmt ok, test ok => FAIL"],
                "does not end with the passing summary of the header's steps",
            ),
            "full-pass-then-another-summary": (
                [head, *took, full, "check quick: fmt ok => FAIL"],
                "does not end with the passing summary of the header's steps",
            ),
            "summary-names-other-steps": (
                [head, *took, "check full: fmt ok => PASS"],
                "does not end with the passing summary of the header's steps",
            ),
            "duplicate-timing": (
                [head, took[0], "check: step test took 2000.0 s", took[1], full],
                "more than one timing line for step test",
            ),
            "timing-for-an-unlisted-step": (
                [head, *took, "check: step ghost took 1.0 s", full],
                "timing line for step ghost",
            ),
            "two-headers": (
                [head, "check: recipe full; watchdog 9999 s; steps fmt,test", *took, full],
                "more than one recipe header",
            ),
            "real-checker-duplicate": (
                [
                    "check: candidate lease held on /candidate",
                    "check: recipe full; watchdog 10 s; steps slow,noise",
                    "check: batch run; project lock held: ci.lock, inherited as CK_CI_LOCK_FD",
                    "check: step slow took 1.2 s",
                    "check: step slow took 0.1 s",
                    "check: step noise took 0.0 s",
                    "check full: slow ok, noise ok => PASS",
                ],
                "more than one timing line for step slow",
            ),
            "duplicate-step-names": (
                ["check: recipe full; watchdog 2700 s; steps fmt,fmt", took[0], full],
                "not a full or planned run of distinct, non-empty steps",
            ),
            "empty-step-name": (
                ["check: recipe full; watchdog 2700 s; steps fmt,,test", *took, full],
                "not a full or planned run of distinct, non-empty steps",
            ),
            "trailing-empty-step-name": (
                ["check: recipe full; watchdog 2700 s; steps fmt,test,", *took, full],
                "not a full or planned run of distinct, non-empty steps",
            ),
            "infinite-watchdog": (
                [
                    f"check: recipe full; watchdog 1{'0' * 309} s; steps fmt,test",
                    "check: step fmt took 0.0 s",
                    "check: step test took 0.1 s",
                    full,
                ],
                "watchdog is not a finite positive number",
            ),
            "summary-with-a-trailing-space": (
                [head, *took, full, "check full: test FAILED => FAIL "],
                "malformed summary line",
            ),
            "second-header-with-a-nan": (
                [head, *took, "check: recipe full; watchdog NaN s; steps test", full],
                "malformed recipe line",
            ),
            "step-line-with-a-nan": (
                [head, *took, "check: step ghost took NaN s", full],
                "malformed step line",
            ),
            "step-line-of-another-shape": (
                [head, took[0], "check: step test exceeded the 2700 s watchdog after 2701 s", full],
                "malformed step line",
            ),
            "step-line-with-a-trailing-space": (
                [head, took[0], "check: step test took 2.0 s ", full],
                "malformed step line",
            ),
            "summary-of-another-shape": (
                [head, *took, "check full: test FAILED", full],
                "malformed summary line",
            ),
            "no-steps": (
                ["check: recipe full; watchdog 2700 s; steps ", full],
                "not a full or planned run of distinct, non-empty steps",
            ),
            "overflowing-timing": (
                [head, took[0], f"check: step test took {huge}.0 s", full],
                "not a finite number",
            ),
            "overflowing-watchdog": (
                [f"check: recipe full; watchdog {huge} s; steps fmt,test", *took, full],
                "not a finite positive number",
            ),
        }
        for name, (lines, reason) in cases.items():
            with self.subTest(name):
                manager, bid = self.single_batch(name, self.timed(raw=lines))
                self.refused_single(manager, bid, reason)
                self.retire(manager, bid, name)
        manager, bid = self.single_batch("clean", self.timed(raw=[head, *took, full]))
        self.assertEqual(manager.status(bid)["publication_basis"], "single-submission")

    def test_single_12d_the_slowest_step_check_rejects_a_step_that_is_not_the_logged_slowest(
        self,
    ) -> None:
        # The negative control of the next test, run every time: a log whose highest time belongs to another step.
        log = (
            "check: recipe full; watchdog 2700 s; steps fmt,slow\n"
            "check: step fmt took 0.3 s\n"
            "check: step slow took 0.1 s\n"
        )
        self.assert_slowest_step_matches_the_log(log, "fmt")
        with self.assertRaises(AssertionError):
            self.assert_slowest_step_matches_the_log(log, "slow")
        with self.assertRaises(AssertionError):
            self.assert_slowest_step_matches_the_log(log, "elsewhere")  # not a step of the header
        tie = log.replace("0.3 s", "0.1 s")
        self.assert_slowest_step_matches_the_log(tie, "fmt")  # a tie names either step
        self.assert_slowest_step_matches_the_log(tie, "slow")
        with self.assertRaises(AssertionError):
            self.assert_slowest_step_matches_the_log(
                "check: step fmt took 0.1 s\n", "fmt"
            )  # no header

    def test_single_12d_a_real_checker_log_publishes_on_the_single_path(self) -> None:
        # The validator runs the real `check.execute` in batch mode on fixture steps, so the log has
        # every kind of line the checker prints (lease/lock lines, `+ command` echoes, timings). Both steps are
        # quick: which is slowest is a matter of timing and is not asserted, only that the gate's answer fits the log.
        tools = Path(__file__).resolve().parents[1] / "tools"

        def real_checker(repo: Path, log: Path, fd: int) -> bool:
            code = textwrap.dedent(
                f"""
                import signal, sys
                from pathlib import Path
                sys.path.insert(0, {str(tools)!r})
                import check
                from check import Step
                ok = [[sys.executable, "-c", "print('hello')"]]
                slow = [[sys.executable, "-c", "print('hello again')"]]
                steps = [Step("fmt", ("full",), lambda: ok), Step("slow", ("full",), lambda: slow)]
                signal.signal(signal.SIGTERM, check.terminate)
                sys.exit(check.execute(Path({str(repo)!r}), Path({str(self.hub)!r}), "full", steps=steps))
                """
            )
            environment = {**os.environ, "CK_CI_LOCK_FD": str(fd)}
            with log.open("w") as stream:
                done = subprocess.run(
                    [sys.executable, "-c", code],
                    env=environment,
                    stdout=stream,
                    stderr=subprocess.STDOUT,
                    pass_fds=(fd,),
                    check=False,
                    timeout=120,
                )
            self.chat_inputs(log)
            return done.returncode == 0

        manager, bid = self.single_batch("real-checker", real_checker)
        text = Path(self.ci_receipt(bid)["logs"][0]).read_text()
        self.assertIn(
            "check: recipe full; watchdog 10800 s; steps fmt,slow", text
        )  # the 3-hour watchdog
        self.assertIn("check: batch run; project lock held: ci.lock", text)
        self.assertEqual(manager.status(bid)["publication_basis"], "single-submission")
        manager.publish(bid)
        written = json.loads((self.hub / ".pipeline/accepted-v2.json").read_bytes())
        self.assertEqual(written["integration"]["basis"], "single-submission")
        self.assert_slowest_step_matches_the_log(
            text, written["integration"]["timing"]["slowest_step"]
        )

    def test_single_12b_a_missing_log_needs_a_review(self) -> None:
        def silent(repo: Path, log: Path, fd: int) -> bool:
            self.chat_inputs(log)  # the chat-inputs record, but no log text at all
            return True

        manager, bid = self.single_batch("no-log", silent)
        self.refused_single(manager, bid, "without a bound CI log digest")

    def test_single_13_a_changed_or_unbound_log_is_rejected(self) -> None:
        manager, bid = self.single_batch("changed-log")
        log = Path(self.ci_receipt(bid)["logs"][0])
        log.write_text(log.read_text() + "check: edited later\n")
        with self.assertRaisesRegex(RuntimeError, "selected check log is missing or changed"):
            manager.publish(bid)
        self.retire(manager, bid, "changed-log")
        manager, bid = self.single_batch("unbound")
        record = batch.batch_path(self.hub, bid) / "validated.json"
        validated = json.loads(record.read_bytes())
        del validated["ci_log_sha256"]
        pointer.atomic_bytes(record, pointer.canonical(validated))
        with self.assertRaisesRegex(RuntimeError, "Validated evidence does not bind"):
            manager.publish(bid)
        self.retire(manager, bid, "unbound")

    def test_single_14_the_single_submission_path_has_no_step_bound_under_any_watchdog(
        self,
    ) -> None:
        """CK-537: step duration and printed watchdog impose no bound on single-submission publication."""
        manager, bid = self.single_batch("short", self.timed(watchdog=600))
        manager.publish(bid)
        written = json.loads((self.hub / ".pipeline/accepted-v2.json").read_bytes())
        self.assertNotIn("bound", written["integration"]["timing"])
        self.assertNotIn("margin", written["integration"]["timing"])
        long = self.timed({"fmt": 1.0, "slow": 500.0}, watchdog=99999)
        manager, bid = self.single_batch("long", long)
        self.assertEqual(manager.status(bid)["publication_basis"], "single-submission")
        manager.publish(bid)
        written = json.loads((self.hub / ".pipeline/accepted-v2.json").read_bytes())
        self.assertEqual(written["integration"]["timing"]["slowest_seconds"], 500.0)
        self.assertNotIn("bound", written["integration"]["timing"])
        self.assertNotIn("margin", written["integration"]["timing"])

    def test_single_15_steps_near_and_beyond_old_bound_publish_under_any_watchdog(self) -> None:
        """CK-537: 270.0 s, 270.1 s, and steps just below the printed watchdog all publish on single-submission."""
        for label, watchdog, slowest in (
            ("edge-900", 900, 270.0),
            ("over-900", 900, 270.1),
            ("near-900", 900, 899.9),
            ("over-2700", 2700, 270.1),
            ("near-2700", 2700, 2699.9),
        ):
            manager, bid = self.single_batch(
                label, self.timed({"fmt": 1.0, "slow": slowest}, watchdog=watchdog)
            )
            self.assertEqual(manager.status(bid)["publication_basis"], "single-submission")
            manager.publish(bid)
            written = json.loads((self.hub / ".pipeline/accepted-v2.json").read_bytes())
            timing = written["integration"]["timing"]
            self.assertEqual(timing["slowest_seconds"], slowest)
            self.assertNotIn("bound", timing)
            self.assertNotIn("margin", timing)

    def test_ck151_01_a_bundle_with_the_home_path_or_account_name_is_refused_whole(self) -> None:
        home = Path(self.temp.name) / "someaccountname"
        before = self.docs_state()
        for text in (f"see {home}/work/codekarl\n", "owned by someaccountname\n"):
            copy = self.home_docs("leaky", text, home)
            (copy / "docs").mkdir(exist_ok=True)
            (copy / "docs/clean.md").write_text("nothing private\n")
            with (
                mock.patch.object(Path, "home", return_value=home),
                self.assertRaisesRegex(RuntimeError, r"refused.*README\.md contain"),
            ):
                docsqueue.Queue(self.hub).capture(copy, "leak", ["README.md", "docs/clean.md"])
            self.assertEqual(self.docs_state(), before)  # nothing queued, captured or published
            shutil.rmtree(copy)

    def test_ck151_02_the_same_bundle_without_it_publishes(self) -> None:
        home = Path(self.temp.name) / "someaccountname"
        copy = self.home_docs("clean", "see ~/work/codekarl\n", home)
        with mock.patch.object(Path, "home", return_value=home):
            did = docsqueue.Queue(self.hub).capture(copy, "clean", ["README.md"])
        row = json.loads((self.hub / ".pipeline/docs" / f"{did}.json").read_bytes())
        self.assertEqual(row["state"], "published")

    def test_ck151_03_the_bytes_checked_are_the_bytes_published(self) -> None:
        home = Path(self.temp.name) / "someaccountname"
        copy = self.home_docs("swap", "clean text\n", home)
        real = docsqueue.home_offenders

        def check_then_swap(contents: Mapping[str, bytes], where: Path) -> list[str]:
            found = real(contents, where)
            (copy / "README.md").write_text(f"swapped in {home}\n")  # after the check
            return found

        with (
            mock.patch.object(Path, "home", return_value=home),
            mock.patch.object(docsqueue, "home_offenders", check_then_swap),
        ):
            docsqueue.Queue(self.hub).capture(copy, "swap", ["README.md"])
        checkpoint = Path(pointer.read_pointer(self.hub)["repo"])
        self.assertEqual((checkpoint / "README.md").read_text(), "clean text\n")

    def test_ck151_04_the_predicate_uses_the_home_it_is_given(self) -> None:
        found = docsqueue.home_offenders(
            {"a.md": b"/Users/someaccountname/x", "b.md": b"someaccountname", "c.md": b"fine"},
            Path("/Users/someaccountname"),
        )
        self.assertEqual(found, ["a.md", "b.md"])
        short = docsqueue.home_offenders({"a.md": b"/home/me and me"}, Path("/home/me"))
        self.assertEqual(short, ["a.md"])  # the path matches; the short name alone does not
        self.assertEqual(docsqueue.home_offenders({"a.md": b"/ and root"}, Path("/")), [])

    def test_ck152_01_a_batch_publish_runs_the_hook_once_with_the_locks_released(self) -> None:
        calls = self.install_hook()
        bid = self.approved()
        with self.spawns() as launched:
            self.assertEqual(self.ck("batch", "publish", bid), 0)
        self.assertEqual(len(launched), 1)
        (row,) = self.hook_calls(calls, 1)
        self.assertEqual(
            row, {"cwd": str(self.hub.resolve()), "hub": str(self.hub), "stdin": "", "leases": []}
        )
        self.assertIn("hook ran", (self.hub / postpublish.LOG).read_text())
        self.assertEqual(pointer.read_pointer(self.hub)["submissions"], ["hooked"])

    def test_ck176_01_full_gc_starts_after_a_command_advances_the_pointer(self) -> None:
        self.gc_starts.clear()
        expected_tools = Path(postpublish.__file__).resolve().parent.parent
        bid = self.approved("automatic-gc")

        def assert_locks_released(hub: Path, tools: Path, scope: str) -> None:
            self.assertEqual((hub, tools, scope), (self.hub, expected_tools, "all"))
            with (
                locks.ci(hub, blocking=False),
                locks.state(hub, quiet=True),
                locks.meta(self.store.repo, quiet=True),
            ):
                pass

        with mock.patch.object(
            postpublish, "_start_gc", side_effect=assert_locks_released
        ) as started:
            self.assertEqual(self.ck("batch", "publish", bid), 0)
        started.assert_called_once_with(self.hub, expected_tools, "all")
        self.assertEqual(self.gc_starts, [])

    def test_ck176_02_automatic_gc_is_detached_with_a_maintenance_log(self) -> None:
        tools = Path(postpublish.__file__).resolve().parent.parent
        log_inodes: list[int] = []

        def verify_log_descriptor(command: list[str], **options: object) -> None:
            stdout = cast(IO[bytes], options["stdout"])
            log_inodes.append(os.fstat(stdout.fileno()).st_ino)

        with mock.patch.object(postpublish, "_spawn", side_effect=verify_log_descriptor) as spawn:
            self.real_gc_start(self.hub, tools, "all")
        (command,) = spawn.call_args.args
        options = spawn.call_args.kwargs
        self.assertIn("gate.gc import automatic", command[3])
        self.assertEqual(command[-3:], [str(tools), str(self.hub), "all"])
        self.assertEqual(options["cwd"], self.hub)
        self.assertEqual(log_inodes, [(self.hub / postpublish.GC_LOG).stat().st_ino])
        self.assertIs(options["stderr"], subprocess.STDOUT)
        self.assertTrue(options["close_fds"])
        self.assertTrue(options["start_new_session"])
        self.assertNotIn("CK_LEASE_FDS", options["env"])
        self.assertNotIn("CK_CI_LOCK_FD", options["env"])

    def test_ck932_worker_and_withdraw_start_only_worker_gc_when_successful(self) -> None:
        calls = self.install_hook()
        tools = Path(postpublish.__file__).resolve().parent.parent

        def unlocked(hub: Path, invoked_tools: Path, scope: str) -> None:
            self.assertEqual((hub, invoked_tools, scope), (self.hub, tools, "workers"))
            with (
                locks.acquire(locks.state_path(hub), "state", blocking=False),
                locks.acquire(locks.meta_path(self.store.repo), "meta", blocking=False),
            ):
                pass

        with mock.patch.object(postpublish, "_start_gc", side_effect=unlocked) as started:
            self.assertEqual(self.ck("worker", "cleanup"), 0)
            self.assertEqual(self.ck("withdraw", "fixture", "--reason", "fixture"), 0)
            with self.assertRaisesRegex(RuntimeError, "Worker already exists"):
                self.ck("worker", "cleanup")
        self.assertEqual(started.call_count, 2)
        self.assertFalse(calls.exists())
        with mock.patch.object(postpublish, "_spawn", side_effect=OSError("spawn denied")):
            errors = io.StringIO()
            with (
                contextlib.redirect_stderr(errors),
                mock.patch.object(postpublish, "_start_gc", self.real_gc_start),
            ):
                self.assertEqual(self.ck("worker", "spawn-failure"), 0)
            self.assertIn("automatic gc not started", errors.getvalue())
        self.assertFalse(calls.exists())

    def test_ck932_pointer_advance_dominates_a_worker_sweep(self) -> None:
        calls = self.install_hook()
        postpublish.begin()
        postpublish.note_worker_gc()
        postpublish.note_advance()
        with self.spawns() as launched:
            postpublish.after_command(self.hub)
            postpublish.after_command(self.hub)
        self.assertEqual(len(launched), 1)
        self.hook_calls(calls, 1)
        self.assertEqual([scope for _, _, scope in self.gc_starts], ["all"])

    def test_ck152_02_a_docs_capture_and_a_docs_flush_each_run_it_once(self) -> None:
        calls = self.install_hook()
        with self.spawns() as launched:
            self.ck(
                "docs",
                "--from",
                str(self.docs_copy("flushed at once\n")),
                "-m",
                "docs",
                "README.md",
            )
        self.assertEqual(len(launched), 1)
        self.hook_calls(calls, 1)
        hold = self.hub / ".pipeline/batches/B-HOLD"
        hold.mkdir(parents=True)
        pointer.atomic_bytes(hold / "frozen.json", b"{}")
        self.ck("docs", "--from", str(self.docs_copy("queued\n")), "-m", "queued", "README.md")
        self.assertEqual(len(self.hook_calls(calls, 1)), 1)  # queued behind the batch: no change
        (hold / "frozen.json").unlink()
        hold.rmdir()
        with self.spawns() as launched:
            self.assertEqual(self.ck("docs", "flush"), 0)
        self.assertEqual(len(launched), 1)
        self.hook_calls(calls, 2)

    def test_ck152_03_a_refused_or_unchanged_command_does_not_run_it(self) -> None:
        calls = self.install_hook()
        bid = self.approved()
        self.drift()
        with self.spawns() as launched:
            with self.assertRaisesRegex(RuntimeError, "Shared chat inputs changed"):
                self.ck("batch", "publish", bid)
            self.assertEqual(self.ck("docs", "flush"), 0)  # nothing queued
            self.assertEqual(self.ck("status"), 0)
        self.assertEqual(launched, [])
        self.assertFalse(calls.exists())

    def test_ck152_04_an_earlier_library_publication_is_not_this_commands(self) -> None:
        calls = self.install_hook()
        docsqueue.Queue(self.hub).capture(
            self.docs_copy("library\n"), "library", ["README.md"]
        )  # advances the pointer in this process, outside any command
        with self.spawns() as launched:
            self.assertEqual(self.ck("status"), 0)
        self.assertEqual(launched, [])
        self.assertFalse(calls.exists())

    def test_ck152_05_an_error_after_the_pointer_changed_still_runs_it(self) -> None:
        calls = self.install_hook()
        accepted = self.hub / ".pipeline/accepted-v2.json"

        def changed_then_failed(*_: object) -> int:
            record = json.loads(accepted.read_bytes())
            record["previous"] = "changed by the command"
            pointer.write_accepted(accepted, pointer.canonical(record))
            raise RuntimeError("later ordinary error")

        with (
            mock.patch.object(gate_cli, "_dispatch", changed_then_failed),
            self.assertRaisesRegex(RuntimeError, "later ordinary error"),
        ):
            gate_cli.run(self.hub, self.hub, ["status"])
        self.hook_calls(calls, 1)
        self.assertEqual(json.loads(accepted.read_bytes())["previous"], "changed by the command")

    def test_ck152_05b_a_failing_directory_sync_after_the_replace_still_runs_it(self) -> None:
        calls = self.install_hook()
        accepted = self.hub / ".pipeline/accepted-v2.json"

        def replaced_then_sync_fails(*_: object) -> int:
            record = json.loads(accepted.read_bytes())
            record["previous"] = "replaced before the sync failed"
            payload = pointer.canonical(record)
            with mock.patch.object(os, "fsync", side_effect=[None, OSError("dir sync")]):
                pointer.write_accepted(accepted, payload)  # file sync passes, directory sync fails
            return 0

        with (
            mock.patch.object(gate_cli, "_dispatch", replaced_then_sync_fails),
            self.assertRaisesRegex(OSError, "dir sync"),
        ):
            gate_cli.run(self.hub, self.hub, ["status"])
        self.hook_calls(calls, 1)

    def test_ck152_05c_rewriting_identical_pointer_bytes_is_not_an_advance(self) -> None:
        calls = self.install_hook()
        accepted = self.hub / ".pipeline/accepted-v2.json"

        def same_bytes(*_: object) -> int:
            pointer.write_accepted(accepted, accepted.read_bytes())
            return 0

        with self.spawns() as launched, mock.patch.object(gate_cli, "_dispatch", same_bytes):
            self.assertEqual(gate_cli.run(self.hub, self.hub, ["status"]), 0)
        self.assertEqual(launched, [])
        self.assertFalse(calls.exists())

    def test_ck152_06_an_absent_or_non_executable_hook_is_a_no_op(self) -> None:
        bid = self.approved("quiet")
        with self.spawns() as launched:
            self.assertEqual(self.ck("batch", "publish", bid), 0)  # no hooks directory at all
        self.assertEqual(launched, [])
        self.assertEqual(pointer.read_pointer(self.hub)["submissions"], ["quiet"])
        calls = self.install_hook(executable=False)
        with self.spawns() as launched:
            self.ck("docs", "--from", str(self.docs_copy("plain\n")), "-m", "docs", "README.md")
        self.assertEqual(launched, [])
        self.assertFalse(calls.exists())

    def test_ck152_07_a_failing_hook_or_a_failed_spawn_never_changes_the_publication(self) -> None:
        calls = self.install_hook(code=3)
        bid = self.approved("failing")
        self.assertEqual(self.ck("batch", "publish", bid), 0)
        self.hook_calls(calls, 1)
        self.assertEqual(pointer.read_pointer(self.hub)["submissions"], ["failing"])
        error = io.StringIO()
        with self.spawns(OSError("no exec")), contextlib.redirect_stderr(error):
            self.ck(
                "docs", "--from", str(self.docs_copy("spawn fails\n")), "-m", "docs", "README.md"
            )
        self.assertEqual(error.getvalue().count("warning"), 1)
        self.assertIn("no exec", error.getvalue())
        self.assertIn("README.md", pointer.read_pointer(self.hub)["fingerprint"]["files"])
        self.assertEqual(len(self.hook_calls(calls, 1)), 1)


if __name__ == "__main__":
    unittest.main()
