"""Specification tests using real Pijul repositories, not a mocked merge model."""

import contextlib
import errno
import fcntl
import io
import json
import os
import select
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
import unittest
from collections.abc import Callable, Iterator
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import pipeline
from environment import lock
from gate import lease, owned
from gate.records import AcceptedPointer, is_accepted_pointer
from pipeline import Pipeline, clean, clone, fingerprint, hashes, pijul, read


class BatchSpecification(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory(prefix="ck-spec-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name) / "project"
        self.root.mkdir()
        pijul(self.root, "init")
        (self.root / ".ignore").write_text("/.pipeline\n/.ck-hub\n")
        (self.root / "engine.txt").write_text("baseline\n")
        (self.root / "README.md").write_text("Initial docs\n")
        self.record(self.root, "Initial")
        self.calls: list[set[str]] = []
        self.checker: Callable[[Path], bool] = lambda repo: True
        self.pipeline = Pipeline(self.root, self.validate)
        self.pipeline.initialize(self.root)
        self.calls.clear()

    def validate(self, repo: Path, log: Path) -> bool:
        self.calls.append(set(fingerprint(repo)["files"]))
        log.write_text("Test validator\n")
        return self.checker(repo)

    def accepted(self) -> AcceptedPointer:
        """The accepted pointer (every state these tests reach is an accepted one)."""
        state = self.pipeline.state()
        assert is_accepted_pointer(state)
        return state

    def record(self, repo: Path, message: str) -> None:
        pijul(repo, "add", "--recursive", ".")
        pijul(repo, "record", "-am", message, "--author", "Pipeline specification")

    def worker(self, name: str, filename: str | None = None, content: str = "new\n") -> Path:
        worker = self.pipeline.worker(name)
        if filename:
            (worker / filename).write_text(content)
            self.record(worker, name)
        return worker

    def submit(self, worker: Path) -> str:
        return self.pipeline.submit(worker, "Exercise the batch acceptance specification")

    def test_independent_patches_pass_in_one_combined_run(self) -> None:
        left = self.submit(self.worker("left", "left.txt"))
        right = self.submit(self.worker("right", "right.txt"))
        accepted = self.pipeline.accept()
        self.assertCountEqual(accepted, [left, right])
        self.assertEqual(len(self.calls), 1)
        self.assertTrue({"left.txt", "right.txt"} <= self.calls[0])
        self.assertFalse((self.root / "left.txt").exists())
        self.pipeline.sync(self.root)
        self.assertTrue((self.root / "left.txt").exists())
        self.assertEqual(hashes(self.root), set(self.pipeline.state()["fingerprint"]["hashes"]))

    def test_failed_batch_splits_and_does_not_poison_accepted_state(self) -> None:
        good = self.submit(self.worker("good", "good.txt"))
        bad = self.submit(self.worker("bad", "bad.txt"))
        self.checker = lambda repo: not (repo / "bad.txt").exists()
        self.assertEqual(self.pipeline.accept(), [good])
        self.assertEqual(len(self.calls), 3)
        self.assertEqual(self.pipeline.blocked(), {bad})
        accepted = Path(self.accepted()["repo"])
        self.assertTrue((accepted / "good.txt").exists())
        self.assertFalse((accepted / "bad.txt").exists())

    def test_separately_valid_patches_with_bad_interaction_are_not_combined(self) -> None:
        first = self.submit(self.worker("first", "one.txt"))
        second = self.submit(self.worker("second", "two.txt"))
        self.checker = lambda repo: not (
            (repo / "one.txt").exists() and (repo / "two.txt").exists()
        )
        self.assertEqual(self.pipeline.accept(), [first])
        self.assertIn(second, self.pipeline.blocked())
        self.assertEqual(len(self.calls), 3)
        self.assertTrue({"one.txt", "two.txt"} <= self.calls[-1])

    def test_new_submission_waits_for_next_frozen_batch(self) -> None:
        first = self.submit(self.worker("first", "first.txt"))
        second_worker = self.worker("second", "second.txt")
        later: list[str] = []

        def check(repo: Path) -> bool:
            later.append(self.submit(second_worker))
            return True

        self.checker = check
        self.assertEqual(self.pipeline.accept(), [first])
        self.assertNotIn(later[0], self.pipeline.state()["submissions"])
        self.assertEqual(len(self.calls), 1)
        self.checker = lambda repo: True
        self.assertEqual(self.pipeline.accept(), later)

    def test_dependent_submissions_are_an_indivisible_split_group(self) -> None:
        worker = self.worker("stack", "prerequisite.txt")
        prerequisite = self.submit(worker)
        (worker / "dependent.txt").write_text("Uses prerequisite\n")
        self.record(worker, "Dependent")
        dependent = self.submit(worker)
        good = self.submit(self.worker("unrelated", "good.txt"))
        self.checker = lambda repo: not (repo / "prerequisite.txt").exists()
        self.assertEqual(self.pipeline.accept(), [good])
        self.assertEqual(self.pipeline.blocked(), {prerequisite, dependent})
        for attempted in self.calls:
            self.assertEqual("prerequisite.txt" in attempted, "dependent.txt" in attempted)
        with self.assertRaisesRegex(RuntimeError, "quarantined"):
            self.submit(worker)

    def test_check_cannot_change_source_then_publish(self) -> None:
        submission = self.submit(self.worker("worker", "new.txt"))
        original = self.pipeline.state()

        def check(repo: Path) -> bool:
            (repo / "engine.txt").write_text("changed during test\n")
            return True

        self.checker = check
        self.assertEqual(self.pipeline.accept(), [])
        self.assertEqual(self.pipeline.state(), original)
        self.assertIn(submission, self.pipeline.blocked())

    def test_late_dependent_submission_cannot_bypass_quarantine(self) -> None:
        worker = self.worker("stack", "bad.txt")
        first = self.submit(worker)
        (worker / "dependent.txt").write_text("dependent\n")
        self.record(worker, "dependent")
        later: list[str] = []

        def check(repo: Path) -> bool:
            later.append(self.submit(worker))
            return False

        self.checker = check
        self.pipeline.accept()
        self.assertIn(first, self.pipeline.blocked())
        self.checker = lambda repo: True
        self.assertEqual(self.pipeline.accept(), [])
        self.assertIn(later[0], self.pipeline.blocked())
        self.assertEqual(len(self.calls), 1)

    def test_checkpoint_tampering_fails_closed(self) -> None:
        accepted = Path(self.accepted()["repo"])
        (accepted / "engine.txt").write_text("tampered\n")
        with self.assertRaisesRegex(RuntimeError, "pending changes"):
            self.pipeline.worker("fresh")

    def test_queued_changes_are_captured_before_worker_changes(self) -> None:
        worker = self.worker("worker", "first.txt")
        self.submit(worker)
        (worker / "later.txt").write_text("not submitted\n")
        self.record(worker, "Later")
        self.pipeline.accept()
        self.assertNotIn("later.txt", self.calls[0])

    def test_only_one_acceptance_or_full_check_owns_ci_slot(self) -> None:
        self.submit(self.worker("worker", "new.txt"))
        with (
            lock(self.pipeline.directory / "ci.lock"),
            self.assertRaisesRegex(RuntimeError, "Already running"),
        ):
            self.pipeline.accept()
        self.assertEqual(self.calls, [])
        self.assertEqual(len(self.pipeline.accept()), 1)

    def test_running_check_child_keeps_ci_slot_after_parent_releases_it(self) -> None:
        path = self.pipeline.directory / "ci.lock"
        child: subprocess.Popen[str] | None = None
        try:
            with lock(path) as descriptor:
                child = subprocess.Popen(
                    [
                        sys.executable,
                        "-c",
                        "import sys; print('ready', flush=True); sys.stdin.read()",
                    ],
                    stdin=subprocess.PIPE,
                    stdout=subprocess.PIPE,
                    text=True,
                    pass_fds=(descriptor,),
                )
                assert child.stdout is not None
                self.assertEqual(child.stdout.readline().strip(), "ready")
            with self.assertRaisesRegex(RuntimeError, "Already running"), lock(path):
                self.fail("A running check must retain the slot")
        finally:
            if child is not None:
                child.communicate(timeout=5)
        with lock(path):
            pass

    def test_crash_before_pointer_publication_leaves_batch_pending(self) -> None:
        submission = self.submit(self.worker("worker", "new.txt"))
        original = self.pipeline.state()

        def crash(*args: object, **kwargs: object) -> None:
            raise RuntimeError("simulated interruption before publication")

        with mock.patch.object(self.pipeline, "publish", crash):
            with self.assertRaisesRegex(RuntimeError, "interruption"):
                self.pipeline.accept()
            self.assertEqual(self.pipeline.state(), original)
            self.assertNotIn(submission, self.pipeline.blocked())
        self.assertEqual(self.pipeline.accept(), [submission])

    def test_structural_conflict_never_reaches_ci_or_accepted_checkpoint(self) -> None:
        first = self.submit(self.worker("first", "engine.txt", "first\n"))
        second = self.submit(self.worker("second", "engine.txt", "second\n"))
        self.assertEqual(self.pipeline.accept(), [first])
        self.assertEqual(len(self.calls), 1)
        self.assertIn(second, self.pipeline.blocked())
        self.assertEqual((Path(self.accepted()["repo"]) / "engine.txt").read_text(), "first\n")

    def test_docs_publish_without_checks_and_preserve_code(self) -> None:
        before = self.accepted()
        (self.root / "README.md").write_text("Updated explanation\n")
        (self.root / "engine.txt").write_text("Unfinished code\n")
        self.pipeline.docs(self.root, ["README.md"], "Docs")
        state = self.accepted()
        self.assertEqual(self.calls, [])
        self.assertEqual(
            state["fingerprint"]["files"]["engine.txt"],
            before["fingerprint"]["files"]["engine.txt"],
        )
        receipt_path = state.get("receipt")
        assert receipt_path is not None
        docs_receipt = read(Path(receipt_path))
        assert isinstance(docs_receipt, dict)
        self.assertEqual(docs_receipt["kind"], "docs")
        self.assertEqual((Path(state["repo"]) / "README.md").read_text(), "Updated explanation\n")
        status = json.loads(pijul(self.root, "status", "--output-format", "json"))
        self.assertEqual([change["path"] for change in status["changes"]], ["engine.txt"])
        self.assertEqual((self.root / "engine.txt").read_text(), "Unfinished code\n")

    def test_new_docs_are_published_and_working_copy_is_clean(self) -> None:
        (self.root / "docs").mkdir()
        (self.root / "docs/design.md").write_text("A design\n")
        self.pipeline.docs(self.root, ["docs/design.md"], "Design")
        status = json.loads(pijul(self.root, "status", "--output-format", "json"))
        self.assertEqual(status["changes"], [])
        self.assertEqual(status["untracked"], [])

    def test_approved_pijul_record_hook_blocks_a_failed_check(self) -> None:
        worker = self.worker("hook")
        (worker / "pijul.toml").write_text('[hooks]\nrecord = ["exit 17"]\n')
        pijul(worker, "hooks", "approve")
        (worker / "engine.txt").write_text("blocked\n")
        before = hashes(worker)
        with self.assertRaises(RuntimeError):
            self.record(worker, "Must fail")
        self.assertEqual(hashes(worker), before)

    def test_docs_lane_rejects_executable_markdown_and_parent_traversal(self) -> None:
        (self.root / "AGENTS.md").write_text("Instructions\n")
        with self.assertRaisesRegex(RuntimeError, "ordinary documentation"):
            self.pipeline.docs(self.root, ["AGENTS.md"], "Cannot bypass")
        (self.root / "docs").mkdir()
        with self.assertRaisesRegex(RuntimeError, "ordinary documentation"):
            self.pipeline.docs(self.root, ["docs/../AGENTS.md"], "Cannot bypass")

    def test_full_acceptance_receipt_records_exact_patch_set(self) -> None:
        self.submit(self.worker("worker", "new.txt"))
        self.pipeline.accept()
        state = self.accepted()
        receipt_path = state.get("receipt")
        assert receipt_path is not None
        receipt = json.loads(Path(receipt_path).read_text())
        self.assertEqual(receipt["fingerprint"], fingerprint(Path(state["repo"])))
        self.assertTrue(receipt["passed"])

    def test_initial_check_failure_does_not_create_an_accepted_checkpoint(self) -> None:
        source = self.root.parent / "fresh"
        pijul(self.root, "clone", self.root, source)
        before = fingerprint(source)
        pipeline = Pipeline(source, lambda repo, log: False)
        with self.assertRaisesRegex(RuntimeError, "nothing was accepted"):
            pipeline.initialize(source)
        self.assertFalse(pipeline.pointer.exists())
        self.assertEqual(fingerprint(source), before)


class LocalCopies(unittest.TestCase):
    """CK-841: `clone` copies the store file by file, and what it gives is a local Pijul clone."""

    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory(prefix="ck-copies-")
        self.addCleanup(temporary.cleanup)
        self.base = Path(os.path.realpath(temporary.name))
        self.made = self.base / "made"
        self.made.mkdir()
        self.source = self.base / 'a "quoted" source'
        self.source.mkdir()
        pijul(self.source, "init")
        for name, text in {
            ".ignore": "/.ck-hub\n/ignored\n",
            "engine.txt": "baseline\n",
            "gone.txt": "removed later\n",
            "folder/run.sh": "#!/bin/sh\n",
            "pijul.toml": "[hooks]\nrecord = []\n",
        }.items():
            (self.source / name).parent.mkdir(exist_ok=True)
            (self.source / name).write_text(text)
        (self.source / "folder/run.sh").chmod(0o755)
        self.record(self.source, "first")
        (self.source / "engine.txt").write_text("second\n")
        self.record(self.source, "second")
        (self.source / ".pijul/identities").mkdir(exist_ok=True)
        (self.source / ".pijul/identities/KEY").write_text('{"public": "key"}\n')

    def record(self, repo: Path, message: str) -> None:
        pijul(repo, "add", "--recursive", ".")
        pijul(repo, "record", "-am", message, "--author", "Copies")

    def copy(self, name: str) -> tuple[Path, list[str]]:
        """A copy of the source and what was said about it: nothing if the fast way was taken."""
        said = io.StringIO()
        with contextlib.redirect_stderr(said):
            clone(self.source, self.made / name, self.base / "hub")
        return self.made / name, said.getvalue().splitlines()

    def make_dirty(self) -> None:
        (self.source / "engine.txt").write_text("not recorded\n")
        (self.source / "pijul.toml").chmod(0o755)
        (self.source / "added.txt").write_text("staged\n")
        pijul(self.source, "add", "added.txt")
        pijul(self.source, "remove", "gone.txt")
        (self.source / "untracked.txt").write_text("untracked\n")
        (self.source / "ignored").write_text("ignored\n")
        with (self.source / ".pijul/config.toml").open("a") as config:
            config.write('hooks_approved = "0123"\n')

    def seen(self, repo: Path) -> dict[str, tuple[str, int]]:
        return {
            str(path.relative_to(repo)): (path.read_text(), path.stat().st_mode)
            for path in sorted(repo.rglob("*"))
            if path.is_file() and ".pijul" not in path.parts
        }

    def settings(self, repo: Path) -> dict[str, object]:
        found = tomllib.loads((repo / ".pijul/config.toml").read_text())
        return {key: value for key, value in found.items() if value}

    def test_a_fast_copy_of_a_dirty_source_is_a_local_clone(self) -> None:
        direct = self.base / "direct"
        pijul(self.source, "clone", self.source, direct)
        self.make_dirty()
        files, history = self.seen(self.source), pijul(self.source, "log")
        copy, said = self.copy("copy")
        self.assertEqual(said, [])
        self.assertEqual(fingerprint(copy), fingerprint(direct))
        self.assertEqual((copy / ".ck-hub").read_text(), f"{self.base / 'hub'}\n")
        (copy / ".ck-hub").unlink()
        self.assertEqual(self.seen(copy), self.seen(direct))
        clean(copy)
        for command in (["log"], ["channel"]):
            self.assertEqual(pijul(copy, *command), pijul(direct, *command))
        self.assertEqual(self.settings(copy), {"default_remote": str(self.source)})
        self.assertEqual(self.settings(copy), self.settings(direct))
        for repo in (copy, direct):
            keys = {path.name: path.read_text() for path in (repo / ".pijul/identities").iterdir()}
            self.assertEqual(keys, {"KEY": '{"public": "key"}\n'})
        self.assertEqual((self.seen(self.source), pijul(self.source, "log")), (files, history))
        self.assertEqual(sorted(self.made.iterdir()), [copy])

    @mock.patch.dict(os.environ, {"EDITOR": "false", "VISUAL": "false"})
    def test_two_copies_pull_as_two_repositories(self) -> None:
        # Pijul takes copies with one channel identity for one repository, and asks in an editor.
        (left, _), (right, _), (both, _) = map(self.copy, ("left", "right", "both"))
        for repo in (left, right):
            (repo / f"{repo.name}.txt").write_text(repo.name)
            self.record(repo, repo.name)
            pijul(both, "pull", "-a", repo)
        self.assertEqual(hashes(both), hashes(left) | hashes(right))
        self.assertTrue((both / "left.txt").exists() and (both / "right.txt").exists())
        known = [line.split(":")[0].strip(" *") for line in pijul(both, "remote").splitlines()]
        known = [name for name in known if name != "(no ID)"]
        self.assertEqual((len(known), len(set(known))), (2, 2))
        (self.source / "later.txt").write_text("later")
        self.record(self.source, "later")
        pijul(both, "pull", "-a")
        self.assertTrue((both / "later.txt").exists())

    @contextlib.contextmanager
    def locks(self, mode: int) -> Iterator[None]:
        """Hold both locks of the source's database as another Pijul process does."""
        pristine = self.source / ".pijul/pristine"
        with (pristine / "db.lock0").open() as first, (pristine / "db.lock1").open() as second:
            fcntl.flock(first, mode | fcntl.LOCK_NB)
            fcntl.flock(second, mode | fcntl.LOCK_NB)
            yield

    def test_readers_go_on_and_a_writer_waits_only_for_the_database(self) -> None:
        with self.locks(fcntl.LOCK_SH):
            self.assertEqual(self.copy("beside-a-reader")[1], [])
        real, kept_out = pipeline._clonefile, dict[str, bool]()

        def probe(source: Path, destination: Path) -> None:
            try:
                with self.locks(fcntl.LOCK_EX):
                    kept_out[source.suffix or source.name] = False
            except BlockingIOError:
                kept_out[source.suffix or source.name] = True
            real(source, destination)

        with mock.patch.object(pipeline, "_clonefile", probe):
            self.assertEqual(self.copy("beside-a-writer")[1], [])
        self.assertEqual(kept_out, {"db": True, ".change": False, "KEY": False})

    def ordinary(self, name: str, reason: str) -> None:
        """The copy is made by one `pijul clone`, which is said once, and nothing partial stays."""
        with mock.patch.object(pipeline, "pijul", side_effect=pijul) as commands:
            copy, said = self.copy(name)
        clones = [call for call in commands.call_args_list if call.args[1] == "clone"]
        self.assertEqual((len(clones), len(said)), (1, 1))
        self.assertRegex(said[0], f"ordinary Pijul clone of .*{reason}")
        self.assertEqual(hashes(copy), hashes(self.source))
        self.assertTrue((copy / "engine.txt").exists())
        self.assertEqual(sorted(self.made.iterdir()), [copy])
        shutil.rmtree(copy)

    def test_what_cannot_be_copied_is_cloned_once(self) -> None:
        real = pipeline._clonefile

        def refuse(source: Path, destination: Path) -> None:
            if source.suffix == ".change":
                raise OSError(errno.ENOTSUP, "clonefile refused")
            real(source, destination)

        with mock.patch.object(pipeline, "_clonefile", refuse):
            self.ordinary("refused-after-the-database", "clonefile refused")
        timeout_said = io.StringIO()
        with (  # Pijul itself would wait for this writer, so only the reason is looked at
            self.locks(fcntl.LOCK_EX),
            contextlib.redirect_stderr(timeout_said),
            mock.patch.object(time, "monotonic", side_effect=[0.0, pipeline.DATABASE_WAIT + 1.0]),
            self.assertRaisesRegex(pipeline._NoFastCopy, "stayed locked"),
        ):
            pipeline._copy_database(self.source / ".pijul/pristine", self.made)
        self.assertEqual(len(timeout_said.getvalue().splitlines()), 1)
        self.assertIn("waiting up to 300 s for a Pijul database lock", timeout_said.getvalue())
        pijul(self.source, "move", "engine.txt", "moved.txt")
        self.ordinary("unrecorded-move", "reset")
        pijul(self.source, "reset")
        (self.source / ".pijul/pristine/db.lock1").rename(self.base / "lock")
        with self.assertRaisesRegex(FileNotFoundError, "db.lock1"):
            pipeline._copy_database(self.source / ".pijul/pristine", self.made)
        os.mkfifo(self.source / ".pijul/pristine/db.lock1")  # opened to read it waits for a writer
        with self.assertRaisesRegex(pipeline._NoFastCopy, "db.lock1 is not a regular file"):
            pipeline._copy_database(self.source / ".pijul/pristine", self.made)
        (self.base / "lock").replace(self.source / ".pijul/pristine/db.lock1")
        (self.source / ".pijul/identities").rename(self.base / "identities")
        (self.source / ".pijul/identities").symlink_to(self.base / "identities")
        self.ordinary("linked-identities", "identities is not a directory")
        pijul(self.source, "fork", "other")
        self.ordinary("two-channels", "another channel")

    def test_a_failed_copy_leaves_no_name_and_a_taken_name_is_left_alone(self) -> None:
        real = pipeline._fast_copy

        def moved(source: Path, copy: Path, recorded: set[str]) -> None:
            real(source, copy, recorded)
            (source / "meanwhile.txt").write_text("recorded while the copy is made")
            self.record(source, "meanwhile")

        def spoiled(source: Path, copy: Path, recorded: set[str]) -> None:
            real(source, copy, recorded)
            (copy / "stray.txt").write_text("stray")

        for wrong, message in ((moved, "changed while"), (spoiled, "pending changes")):
            with (
                mock.patch.object(pipeline, "_fast_copy", wrong),
                self.assertRaisesRegex(RuntimeError, message),
            ):
                self.copy("failed")
            self.assertEqual(list(self.made.iterdir()), [])
        looked = pipeline._recorded

        def late(repo: Path) -> set[str]:
            found = looked(repo)
            if repo != self.source:  # the copy has been looked at, and only now the source moves
                (self.source / "late.txt").write_text("recorded at the last moment")
                self.record(self.source, "late")
            return found

        with (
            mock.patch.object(pipeline, "_recorded", late),
            self.assertRaisesRegex(RuntimeError, "changed while"),
        ):
            self.copy("failed")
        with (
            mock.patch.object(owned.Container, "discard", side_effect=OSError("no clearing")),
            mock.patch.object(owned.Container, "close", autospec=True) as closed,
            self.assertRaisesRegex(OSError, "no clearing"),
        ):
            self.copy("uncleared")
        closed.assert_called_once()
        owned.Container.close(closed.call_args.args[0])
        for path in self.made.iterdir():
            shutil.rmtree(path)
        folder, link = self.made / "folder", self.made / "link"
        folder.mkdir()
        link.symlink_to("nowhere")
        for taken in (folder, link):
            with self.assertRaisesRegex(RuntimeError, "exists already"):
                self.copy(taken.name)
        self.assertEqual(sorted(self.made.iterdir()), [folder, link])
        self.assertEqual((list(folder.iterdir()), link.readlink()), ([], Path("nowhere")))

    def test_concurrent_clones_keep_independent_source_leases(self) -> None:
        real = pipeline._fast_copy
        first_entered, release_first = threading.Event(), threading.Event()
        second_entered, release_second = threading.Event(), threading.Event()
        first_id = threading.Event()
        errors: list[tuple[str, BaseException]] = []
        created: dict[str, Path] = {}

        def paused_fast_copy(source: Path, copy: Path, recorded: set[str]) -> None:
            if not first_id.is_set():
                first_id.set()
                first_entered.set()
                self.assertTrue(release_first.wait(timeout=5))
            else:
                second_entered.set()
                self.assertTrue(release_second.wait(timeout=5))
            real(source, copy, recorded)

        def clone_worker(name: str) -> None:
            try:
                created[name], _ = self.copy(name)
            except BaseException as error:  # pragma: no cover - recorded for assertion below
                errors.append((name, error))

        with mock.patch.object(pipeline, "_fast_copy", paused_fast_copy):
            first = threading.Thread(target=clone_worker, args=("first",))
            second = threading.Thread(target=clone_worker, args=("second",))
            first.start()
            self.assertTrue(first_entered.wait(timeout=5))
            second.start()
            self.assertTrue(second_entered.wait(timeout=5))
            # Let the first thread finish and release its own descriptor while the second waits.
            release_first.set()
            first.join(timeout=10)
            self.assertFalse(first.is_alive())
            release_second.set()
            second.join(timeout=10)
            self.assertFalse(second.is_alive())
        self.assertEqual(errors, [])
        self.assertEqual(hashes(created["first"]), hashes(self.source))
        self.assertEqual(hashes(created["second"]), hashes(self.source))

    def test_held_and_release_do_not_race_during_enumeration(self) -> None:
        held_dir = self.base / "lease-held-race"
        held_dir.mkdir()
        target = lease.acquire(held_dir)
        entered = threading.Event()
        release_started, release_done = threading.Event(), threading.Event()
        real_fstat = os.fstat
        enumerated: list[list[tuple[int, Path]]] = []

        def slow_fstat(descriptor: int) -> os.stat_result:
            if descriptor == target:
                entered.set()
                self.assertTrue(release_started.wait(timeout=5))
                self.assertFalse(release_done.wait(timeout=0.05))
            return real_fstat(descriptor)

        def release_worker() -> None:
            self.assertTrue(entered.wait(timeout=5))
            release_started.set()
            lease.release(target)
            release_done.set()

        releaser = threading.Thread(target=release_worker)
        releaser.start()
        with mock.patch.object(os, "fstat", side_effect=slow_fstat):
            enumerated.append(lease.held())
        self.assertTrue(release_done.wait(timeout=5))
        releaser.join(timeout=5)
        self.assertFalse(releaser.is_alive())
        self.assertIn(target, [descriptor for descriptor, _ in enumerated[0]])
        self.assertNotIn(target, lease.descriptors())

    def test_release_does_not_wait_for_flock_polling(self) -> None:
        directory = self.base / "lease-flock-wait"
        directory.mkdir()
        locked_dir = self.base / "lease-exclusively-locked"
        locked_dir.mkdir()
        blocker = os.open(locked_dir, os.O_RDONLY | os.O_DIRECTORY)
        self.addCleanup(os.close, blocker)
        fcntl.flock(blocker, fcntl.LOCK_EX | fcntl.LOCK_NB)

        waiting_started = threading.Event()
        acquire_errors: list[BaseException] = []

        def blocked_acquire() -> None:
            waiting_started.set()
            try:
                lease.acquire(locked_dir, wait=0.3)
            except BaseException as error:
                acquire_errors.append(error)

        waiter = threading.Thread(target=blocked_acquire)
        waiter.start()
        self.assertTrue(waiting_started.wait(timeout=5))
        probe_fd = lease.acquire(directory)
        self.assertIn(probe_fd, lease.descriptors())
        lease.release(probe_fd)
        self.assertTrue(waiter.is_alive())
        waiter.join(timeout=5)
        self.assertEqual(len(acquire_errors), 1)
        self.assertIsInstance(acquire_errors[0], lease.LeaseUnavailable)

    def test_release_cannot_close_descriptor_mid_spawn_or_wait_for_child(self) -> None:
        directory = self.base / "lease-spawn-race"
        directory.mkdir()
        other = lease.acquire(directory)
        real_announcement = lease.announcement
        spawn_ready = threading.Event()
        release_started, release_done = threading.Event(), threading.Event()
        read_end, write_end = os.pipe()
        gate_read, gate_write = os.pipe()

        def close_fd(descriptor: int) -> None:
            with contextlib.suppress(OSError):
                os.close(descriptor)

        for descriptor in (read_end, write_end, gate_read, gate_write):
            self.addCleanup(close_fd, descriptor)

        def slow_announcement() -> str:
            value = real_announcement()
            spawn_ready.set()
            self.assertTrue(release_started.wait(timeout=5))
            self.assertFalse(release_done.wait(timeout=0.05))
            return value

        def child_runner() -> subprocess.CompletedProcess[str]:
            with mock.patch.object(lease, "announcement", slow_announcement):
                return lease.run(
                    [
                        sys.executable,
                        "-c",
                        "import os, sys; os.write(int(sys.argv[1]), b'ready\\n'); "
                        "os.read(int(sys.argv[2]), 1); print('done')",
                        str(write_end),
                        str(gate_read),
                    ],
                    capture_output=True,
                    text=True,
                    check=True,
                    pass_fds=(write_end, gate_read),
                )

        run_result: list[subprocess.CompletedProcess[str]] = []
        run_errors: list[BaseException] = []

        def run_worker() -> None:
            try:
                run_result.append(child_runner())
            except BaseException as error:  # pragma: no cover - recorded for assertion below
                run_errors.append(error)

        runner = threading.Thread(target=run_worker)
        runner.start()
        self.assertTrue(spawn_ready.wait(timeout=5))
        release_started.set()
        lease.release(other)
        release_done.set()
        expected, ready = b"ready\n", b""
        deadline = time.monotonic() + 5.0
        while len(ready) < len(expected) and time.monotonic() < deadline:
            if select.select([read_end], [], [], 0.05)[0]:
                ready += os.read(read_end, len(expected) - len(ready))
            elif not runner.is_alive():
                break
        self.assertEqual(run_errors, [])
        self.assertEqual(ready, expected)
        self.assertTrue(runner.is_alive())  # child is still running after release() finished
        close_fd(write_end)
        close_fd(gate_read)
        close_fd(gate_write)
        runner.join(timeout=5)
        self.assertFalse(runner.is_alive())
        self.assertEqual(run_result[0].stdout.strip(), "done")

    def test_fast_copy_waits_past_five_seconds_for_database_lock(self) -> None:
        held = threading.Event()
        contended = threading.Event()
        contended_at: list[float] = []
        errors: list[BaseException] = []
        pristine = self.source / ".pijul/pristine"
        real_flock = fcntl.flock

        def watch_flock(fd: int, op: int) -> None:
            try:
                real_flock(fd, op)
            except BlockingIOError:
                if not contended.is_set():
                    contended_at.append(time.monotonic())
                    contended.set()
                raise

        def writer() -> None:
            try:
                # Match `pijul status`: shared db.lock0 (so `_recorded` proceeds) and exclusive db.lock1.
                with (
                    (pristine / "db.lock0").open() as lock0,
                    (pristine / "db.lock1").open() as lock1,
                ):
                    real_flock(lock0, fcntl.LOCK_SH | fcntl.LOCK_NB)
                    real_flock(lock1, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    held.set()
                    if not contended.wait(timeout=10):
                        raise TimeoutError("_no_writer never observed database-lock contention")
                    time.sleep(lease.WAIT + 0.3)
            except BaseException as error:  # pragma: no cover - recorded for assertion below
                errors.append(error)
            finally:
                held.set()

        thread = threading.Thread(target=writer)
        thread.start()
        self.addCleanup(thread.join, timeout=10)
        self.addCleanup(contended.set)
        self.assertTrue(held.wait(timeout=5))
        with (
            mock.patch.object(pipeline, "pijul", side_effect=pijul) as commands,
            mock.patch.object(fcntl, "flock", watch_flock),
        ):
            copy, said = self.copy("waited-for-writer")
        finished_at = time.monotonic()
        thread.join(timeout=5)
        self.assertFalse(thread.is_alive())
        self.assertEqual(errors, [])
        self.assertEqual(len(contended_at), 1)
        self.assertGreater(finished_at - contended_at[0], lease.WAIT)
        self.assertEqual([c for c in commands.call_args_list if c.args[1] == "clone"], [])
        self.assertEqual(len(said), 1)
        self.assertIn("waiting up to 300 s for a Pijul database lock", said[0])
        self.assertEqual(hashes(copy), hashes(self.source))


if __name__ == "__main__":
    unittest.main()
