"""S3: Clippy test tables, unittest group discovery and mypy step checks."""

import contextlib
import io
import json
import shutil
import subprocess
import sys
import textwrap
import tomllib
import unittest
from collections.abc import Iterable, Sequence
from pathlib import Path
from typing import ClassVar
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import check
from check_fix import (
    ALL,
    REPO,
    TOOLS,
    CheckFixture,
    clean_environment,
    names,
    table,
)


class ClippyTestTables(unittest.TestCase):
    ECONOMY = "crates/economy/Cargo.toml"
    APP = "apps/codekarl/Cargo.toml"
    ECONOMY_FAILURE = "error: could not compile `ck-economy` (lib test) due to 1 previous error\n"
    APP_FAILURE = "error: could not compile `codekarl` (lib test) due to 1 previous error\n"
    FAILED: ClassVar[dict[str, object]] = {"reason": "build-finished", "success": False}

    def table(
        self,
        manifest: str,
        *,
        kind: str = "lib",
        span_overrides: dict[str, object] | None = None,
        lint: str = "clippy::large_stack_arrays",
    ) -> dict[str, object]:
        span: dict[str, object] = {
            "file_name": str(REPO / "clippy.toml"),
            "byte_start": 0,
            "byte_end": 0,
            "is_primary": True,
            "text": [],
            "expansion": None,
        }
        span.update(span_overrides or {})
        return {
            "reason": "compiler-message",
            "manifest_path": str(REPO / manifest),
            "target": {"kind": [kind]},
            "message": {
                "level": "error",
                "code": {"code": lint},
                "spans": [span],
                "rendered": f"error from {manifest}\n",
            },
        }

    def report(
        self,
        events: Sequence[dict[str, object] | str],
        stderr: str,
        returncode: int | None = 101,
    ) -> tuple[bool, str, str]:
        stream = io.StringIO(
            "".join(
                event if isinstance(event, str) else json.dumps(event) + "\n" for event in events
            )
        )
        with (
            contextlib.redirect_stdout(io.StringIO()) as out,
            contextlib.redirect_stderr(io.StringIO()) as err,
        ):
            waived = check._report_clippy(stream, stderr, REPO, returncode)
        return waived, out.getvalue(), err.getvalue()

    def assert_refused(
        self,
        events: Sequence[dict[str, object] | str],
        stderr: str,
        returncode: int | None = 101,
    ) -> None:
        waived, output, errors = self.report(events, stderr, returncode)
        self.assertFalse(waived)
        self.assertNotIn("check: exempted", output)
        self.assertEqual(errors, stderr)

    def test_each_library_test_table_is_waived(self) -> None:
        for manifest, crate, stderr in (
            (self.ECONOMY, "ck-economy", self.ECONOMY_FAILURE),
            (self.APP, "codekarl", self.APP_FAILURE),
        ):
            with self.subTest(crate):
                self.assertEqual(
                    self.report([self.table(manifest), self.FAILED], stderr),
                    (
                        True,
                        f"check: exempted Clippy's compiler-generated {crate} libtest table\n",
                        "",
                    ),
                )

    def test_two_distinct_tables_match_both_cargo_summary_orders(self) -> None:
        warning: dict[str, object] = {
            "reason": "compiler-message",
            "message": {"level": "warning", "rendered": "ordinary warning\n"},
        }
        events = [self.table(self.APP), warning, self.table(self.ECONOMY), self.FAILED]
        for stderr in (
            self.APP_FAILURE + self.ECONOMY_FAILURE,
            self.ECONOMY_FAILURE + self.APP_FAILURE,
        ):
            with self.subTest(stderr):
                self.assertEqual(
                    self.report(events, stderr),
                    (
                        True,
                        "check: exempted Clippy's compiler-generated codekarl libtest table\n"
                        "ordinary warning\n"
                        "check: exempted Clippy's compiler-generated ck-economy libtest table\n",
                        "",
                    ),
                )

    def test_nonmatching_manifest_target_and_lint_are_refused(self) -> None:
        for event in (
            self.table("crates/other/Cargo.toml"),
            self.table("other/apps/codekarl/Cargo.toml"),
            self.table(self.APP, kind="bin"),
            self.table(self.APP, kind="test"),
            self.table(self.APP, lint="clippy::other_error"),
        ):
            with self.subTest(event):
                self.assert_refused([event, self.FAILED], self.APP_FAILURE)

    def test_app_diagnostic_must_have_the_exact_dummy_span(self) -> None:
        # The app source path is a synthetic diagnostic location.
        span_cases: tuple[dict[str, object], ...] = (
            {"file_name": str((REPO / self.APP).parent / "src/fixture.rs")},
            {"byte_start": 1},
            {"byte_end": 1},
            {"is_primary": False},
            {"text": [{"text": "[0; 4096]"}]},
            {"expansion": {}},
        )
        for overrides in span_cases:
            with self.subTest(overrides):
                event = self.table(self.APP, span_overrides=overrides)
                self.assert_refused([event, self.FAILED], self.APP_FAILURE)
        event = self.table(self.APP)
        diagnostic = event["message"]
        assert isinstance(diagnostic, dict)
        span = diagnostic["spans"][0]
        for spans in ([], [span, span]):
            with self.subTest(spans=spans):
                diagnostic["spans"] = spans
                self.assert_refused([event, self.FAILED], self.APP_FAILURE)

    def test_each_table_must_appear_once_without_unexpected_errors(self) -> None:
        app, economy = self.table(self.APP), self.table(self.ECONOMY)
        for extra in (app, self.table(self.APP, lint="clippy::other_error"), "unknown output\n"):
            with self.subTest(extra):
                self.assert_refused([app, extra, self.FAILED], self.APP_FAILURE)
        self.assert_refused(
            [app, economy, economy, self.FAILED], self.APP_FAILURE + self.ECONOMY_FAILURE
        )

    def test_cargo_summaries_must_match_exactly_the_distinct_diagnostics(self) -> None:
        both = [self.table(self.APP), self.table(self.ECONOMY), self.FAILED]
        for stderr in (
            self.APP_FAILURE,
            self.ECONOMY_FAILURE,
            self.APP_FAILURE * 2,
            self.ECONOMY_FAILURE * 2,
            self.APP_FAILURE + self.ECONOMY_FAILURE + self.APP_FAILURE,
            self.APP_FAILURE + self.ECONOMY_FAILURE + "other output\n",
            self.APP_FAILURE + self.ECONOMY_FAILURE.replace("`ck-economy`", "`other`"),
        ):
            with self.subTest(stderr):
                self.assert_refused(both, stderr)
        app = [self.table(self.APP), self.FAILED]
        for stderr in (
            self.ECONOMY_FAILURE,
            self.APP_FAILURE.replace("(lib test)", "(lib)"),
            self.APP_FAILURE.replace("1 previous error", "2 previous errors"),
            self.APP_FAILURE.removesuffix("\n"),
        ):
            with self.subTest(stderr):
                self.assert_refused(app, stderr)

    def test_cargo_must_finish_unsuccessfully_once_with_exit_101(self) -> None:
        app = self.table(self.APP)
        for finish in (
            [],
            [self.FAILED, self.FAILED],
            [{"reason": "build-finished", "success": True}],
        ):
            with self.subTest(finish):
                self.assert_refused([app, *finish], self.APP_FAILURE)
        for returncode in (None, 0, 1):
            with self.subTest(returncode):
                self.assert_refused([app, self.FAILED], self.APP_FAILURE, returncode)


class UnittestGroups(CheckFixture):
    """CK-36: the Python suite runs as bounded groups, and no test module can fall out of them."""

    def fixture_tests(self, extra: Iterable[str] = ()) -> Path:
        """A fixture tests directory holding exactly the modules the groups name, plus `extra`."""
        tests = self.copy / "tests"
        tests.mkdir()
        for _group, modules in check.UNITTEST_GROUPS:
            for module in modules:
                (tests / f"{module}.py").write_text("")
        for name in extra:
            (tests / name).write_text("")
        return tests

    def test_01_the_groups_cover_the_real_tests_directory_exactly(self) -> None:
        self.assertEqual(check.group_problems(REPO / "tests"), [])
        names = [module for _group, modules in check.UNITTEST_GROUPS for module in modules]
        self.assertEqual(len(names), len(set(names)))

    def test_02_a_module_in_no_group_fails_naming_it_whatever_its_filename_style(self) -> None:
        for name in ("test_extra.py", "testextra.py"):  # `discover` loads both (pattern test*.py)
            with self.subTest(name):
                tests = self.fixture_tests([name])
                with self.assertRaises(RuntimeError) as caught:
                    check.verify_groups(tests)
                self.assertIn(name[:-3], str(caught.exception))
                self.assertIn("in no unittest group", str(caught.exception))
                (tests / name).unlink()
                shutil.rmtree(tests)

    def test_03_a_module_listed_twice_fails_naming_it(self) -> None:
        tests = self.fixture_tests()
        groups = (*check.UNITTEST_GROUPS, ("again", ("test_gc",)))
        with self.assertRaises(RuntimeError) as caught:
            check.verify_groups(tests, groups)
        self.assertIn("test_gc", str(caught.exception))
        self.assertIn("more than one unittest group", str(caught.exception))

    def test_04_a_group_naming_a_module_that_does_not_exist_fails(self) -> None:
        tests = self.fixture_tests()
        groups = (*check.UNITTEST_GROUPS, ("stale", ("test_gone",)))
        with self.assertRaises(RuntimeError) as caught:
            check.verify_groups(tests, groups)
        self.assertIn("test_gone", str(caught.exception))

    def test_05_a_package_of_tests_cannot_slip_past_the_groups(self) -> None:
        tests = self.fixture_tests()
        (tests / "pkg").mkdir()
        (tests / "pkg/__init__.py").write_text("")
        with self.assertRaises(RuntimeError) as caught:
            check.verify_groups(tests)
        self.assertIn("pkg", str(caught.exception))

    def test_06_a_run_with_an_uncovered_module_fails_before_any_step_runs(self) -> None:
        self.fixture_tests(["test_extra.py"])
        state = check.State(self.copy, self.hub, "fast", batch=False, target=self.copy / "target")
        for level in ("fast", "full"):
            with (
                self.subTest(level),
                mock.patch.object(check, "_state", state),
                mock.patch.object(check, "run") as run,
                self.assertRaises(RuntimeError) as caught,
            ):
                check.checks(self.hub, level)
            self.assertIn("test_extra", str(caught.exception))
            run.assert_not_called()  # no step ran
        # Quick has no unittest step, and a custom step list is not the real recipe: no guard.
        with (
            mock.patch.object(check, "_state", state),
            mock.patch.object(check, "run") as run,
        ):
            check.checks(self.hub, "quick", steps=[check.Step("probe", ALL, action=lambda: None)])
            run.assert_not_called()

    def test_07_the_union_of_the_groups_equals_what_discover_loads(self) -> None:
        # Test ids by loader inspection in a separate process (it imports every test module).
        code = textwrap.dedent(
            f"""
            import json, sys, unittest
            sys.path.insert(0, {str(TOOLS)!r})
            import check

            def ids(suite):
                for item in suite:
                    if isinstance(item, unittest.TestSuite):
                        yield from ids(item)
                    else:
                        yield item.id()

            loader = unittest.TestLoader()
            everything = sorted(ids(loader.discover("tests")))
            grouped = []
            for _group, modules in check.UNITTEST_GROUPS:
                for module in modules:
                    grouped += list(ids(loader.discover("tests", pattern=module + ".py")))
            print(json.dumps({{"all": everything, "grouped": sorted(grouped)}}))
            """
        )
        done = subprocess.run(
            [sys.executable, "-c", code],
            capture_output=True,
            text=True,
            check=False,
            cwd=REPO,
            env=clean_environment(),
            timeout=300,
        )
        self.assertEqual(done.returncode, 0, done.stderr[-2000:])
        found = json.loads(done.stdout.splitlines()[-1])
        self.assertGreater(len(found["all"]), 400)
        self.assertEqual(found["grouped"], found["all"])  # every test, exactly once


class MypyStep(CheckFixture):
    """S7: the strict mypy step and its configuration; the S7 migration is complete, so no module is
    exempt from it and no temporary list remains."""

    def configuration(self) -> dict[str, object]:
        return tomllib.loads((REPO / "pyproject.toml").read_text())

    def test_01_mypy_is_strict_and_covers_tools_and_tests(self) -> None:
        mypy = table(table(self.configuration()["tool"])["mypy"])
        self.assertIs(mypy["strict"], True)
        self.assertEqual(mypy["mypy_path"], "tools:stubs")
        self.assertEqual(mypy["files"], ["tools", "tests", "tools/ck"])
        self.assertEqual(mypy["exclude"], ["tests/fixtures/legacy/"])
        text = (REPO / "pyproject.toml").read_text()
        # the entry points mypy cannot take carry their reason; the temporary list is gone
        self.assertNotIn("S7 migration pending", text)

    def test_02_no_temporary_mypy_list_remains(self) -> None:
        mypy = table(table(self.configuration()["tool"])["mypy"])
        self.assertNotIn("overrides", mypy)  # no module is exempt from the strict check
        self.assertIs(mypy["strict"], True)
        text = (REPO / "pyproject.toml").read_text()
        self.assertNotIn("ignore_errors", text)

    def test_03_ruff_ann_is_ignored_for_nothing_but_the_legacy_fixture(self) -> None:
        ruff = table(table(table(self.configuration()["tool"])["ruff"])["lint"])
        self.assertIn("ANN", names(ruff["select"]))
        ignored = table(ruff["per-file-ignores"])
        self.assertEqual(set(ignored), {"tests/fixtures/legacy/**"})  # the one documented exclusion
        # every test module is covered by the lint: no other path may switch ANN off
        for path, codes in ignored.items():
            if "ANN" in names(codes):
                self.assertEqual(path, "tests/fixtures/legacy/**")

    def test_04_a_type_error_in_any_module_of_tools_or_tests_fails_the_step(
        self,
    ) -> None:
        # A fixture project with the real configuration: the same error fails the step in a module
        # of `tools` and in a module of `tests` (the last of the formerly exempt ones).
        def mypy_in(root: Path) -> subprocess.CompletedProcess[str]:
            return subprocess.run(
                [check.hub_tool("mypy")],
                cwd=root,
                capture_output=True,
                text=True,
                check=False,
                env=clean_environment(),
                timeout=300,
            )

        error = "def broken() -> int:\n    return 'not an int'\n"
        for module in ("tools/gate/pointer", "tests/test_gc"):
            with self.subTest(module):
                root = self.base / f"fixture-{module.replace('/', '-')}"
                (root / "tools/gate").mkdir(parents=True)
                (root / "tests").mkdir()
                (root / "tests/test_placeholder.py").write_text("VALUE = 1\n")  # mypy needs a file
                shutil.copy2(REPO / "pyproject.toml", root / "pyproject.toml")
                (root / "tools/gate/__init__.py").write_text("")
                (root / "tools/ck").write_text("VALUE = 1\n")  # the script the configuration lists
                for name in ("tools/gate/pointer", "tests/test_gc"):
                    (root / f"{name}.py").write_text(
                        "VALUE = 1\n" + (error if name == module else "")
                    )
                result = mypy_in(root)
                self.assertEqual(result.returncode, 1, result.stdout)
                self.assertIn(f"{module}.py", result.stdout)
                self.assertIn("Incompatible return value type", result.stdout)

    def test_10_the_toml_helpers_of_the_lint_tests_hand_back_checked_values(self) -> None:
        # The parsed TOML is checked where it is read: a caller that misuses a value fails mypy
        # instead of failing only when the test runs (review of S7e submission 1).
        root = self.base / "toml-helpers"
        shutil.rmtree(root, ignore_errors=True)
        (root / "tools").mkdir(parents=True)
        (root / "tests").mkdir()
        (root / "tools/ck").write_text("VALUE = 1\n")  # the script the configuration lists
        (root / "tools/placeholder.py").write_text("VALUE = 1\n")  # mypy needs a file in tools
        shutil.copy2(REPO / "pyproject.toml", root / "pyproject.toml")
        for name in ("test_rust_lints", "test_lint_policy"):
            shutil.copy2(REPO / f"tests/{name}.py", root / f"tests/{name}.py")
        (root / "tests/probe_toml.py").write_text(
            "from test_lint_policy import Configuration\n"
            "from test_rust_lints import WorkspaceLints, manifest\n\n"
            'manifest("Cargo.toml")["workspace"].does_not_exist()\n'
            'WorkspaceLints().lints()["clippy"].does_not_exist()\n'
            "case = Configuration()\n"
            'case.config["lint"].does_not_exist()\n'
        )
        result = subprocess.run(
            [check.hub_tool("mypy")],
            cwd=root,
            capture_output=True,
            text=True,
            check=False,
            env=clean_environment(),
            timeout=300,
        )
        self.assertEqual(result.returncode, 1, result.stdout)
        found = [
            line
            for line in result.stdout.splitlines()
            if line.startswith("tests/probe_toml.py") and ": error:" in line
        ]
        self.assertEqual(len(found), 3, result.stdout)
        for line in found:
            self.assertIn('has no attribute "does_not_exist"', line)

    PROBE = """\
from pathlib import Path

from gate import meta, pointer, reviews, sessions

hub = Path("/hub")
store = meta.Store(hub)
{body}
"""

    def probe(
        self, name: str, body: str, edits: Iterable[tuple[str, str, str]] = ()
    ) -> subprocess.CompletedProcess[str]:
        """mypy over the real tools and one probe module that uses the migrated readers."""
        root = self.base / f"probe-{name}"
        shutil.rmtree(root, ignore_errors=True)  # a subtest may reuse the name
        shutil.copytree(
            REPO / "tools", root / "tools", ignore=shutil.ignore_patterns("__pycache__", "*.pyc")
        )
        shutil.copytree(REPO / "stubs", root / "stubs")
        (root / "tests").mkdir(parents=True)
        for path, old, new in edits:  # a deliberate change to the copied tools
            text = (root / path).read_text()
            self.assertIn(old, text)
            (root / path).write_text(text.replace(old, new, 1))
        (root / "tests/test_probe.py").write_text(self.PROBE.format(body=body))
        shutil.copy2(REPO / "pyproject.toml", root / "pyproject.toml")
        return subprocess.run(
            [check.hub_tool("mypy")],
            cwd=root,
            capture_output=True,
            text=True,
            check=False,
            env=clean_environment(),
            timeout=300,
        )

    @staticmethod
    def probe_errors(result: subprocess.CompletedProcess[str]) -> list[str]:
        """The diagnostics about the probe module only: a type error elsewhere in the tools is the
        mypy step's to report, not this test's."""
        return [
            line for line in result.stdout.splitlines() if line.startswith("tests/test_probe.py")
        ]

    def test_05_the_migrated_readers_return_typed_records_that_reject_misuse(self) -> None:
        # Each body misuses a value a migrated reader returns; mypy must reject it by name, so the
        # field types reach callers (the review's probe: `read_pointer(hub)["repo"]` as an int).
        misuses = {
            "pointer-repo-as-int": (
                'repo: int = pointer.read_pointer(hub)["repo"]',
                "Incompatible types in assignment",
            ),
            "pointer-misspelled-method": (
                "pointer.read_pointer(hub).hashse()",
                'has no attribute "hashse"',
            ),
            "pointer-unknown-field": (
                'pointer.read_pointer(hub)["repo_path"]',
                "TypedDict",
            ),
            "issue-unknown-field": (
                'store.issues()[0]["titel"]',
                "TypedDict",
            ),
            "issue-state-as-int": (
                'state: int = store.issues()[0]["state"]',
                "Incompatible types in assignment",
            ),
            "event-kind-as-int": (
                'kind: int = store.events()[0]["kind"]',
                "Incompatible types in assignment",
            ),
            "receipt-verdict-as-int": (
                'verdict: int = reviews.receipt_rows(store)[0]["verdict"]',
                "Incompatible types in assignment",
            ),
            "bootstrap-fingerprint-hashes-misuse": (
                "from gate.records import load_bootstrap_validated\n"
                "validated = load_bootstrap_validated({}, 'validated.json')\n"
                'validated["candidate_fingerprint"]["hashes"].does_not_exist()',
                'has no attribute "does_not_exist"',
            ),
            "session-client-as-int": (
                "from gate.records import is_agent\n"
                "session = sessions.resolve()\n"
                "if is_agent(session):\n"
                '    n: int = session["client"]',
                "Incompatible types in assignment",
            ),
        }
        for name, (body, message) in misuses.items():
            with self.subTest(name):
                result = self.probe(name, body)
                found = self.probe_errors(result)
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertTrue(found, result.stdout)
                self.assertIn(message, "\n".join(found))
        correct = (
            'repo: str = pointer.read_pointer(hub)["repo"]\n'
            'state: str = store.issues()[0]["state"]\n'
            'kind: str = store.events()[0]["kind"]\n'
            'verdict: str = reviews.receipt_rows(store)[0]["verdict"]\n'
            'submissions: list[str] = pointer.read_pointer(hub).get("submissions", [])'
        )
        result = self.probe("correct", correct)
        self.assertEqual(self.probe_errors(result), [], result.stdout + result.stderr)

    def test_06_the_workflow_readers_return_typed_records_that_reject_misuse(self) -> None:
        # The S7b readers: batch state, the eligible rows, the docs queue, the pipeline contract and
        # the subprocess wrapper each hand callers a typed value, so misuse is a mypy error.
        header = (
            "from gate import batch, docsqueue, lease, pipeline_api\n"
            "from gate.records import load_ci_receipt, read_json\n"
            "directory = Path('/d')\n"
        )
        misuses = {
            "validated-members-as-int": (
                "n: int = batch.read_validated(directory)['members']",
                "Incompatible types in assignment",
            ),
            "validated-unknown-field": (
                "batch.read_validated(directory)['member']",
                "TypedDict",
            ),
            "eligible-id-as-int": (
                "n: int = batch.Manager(hub).eligible()[0]['id']",
                "Incompatible types in assignment",
            ),
            "docs-state-as-int": (
                "n: int = docsqueue._queue(hub)[0]['state']",
                "Incompatible types in assignment",
            ),
            "batch-subject-as-int": (
                "n: int = batch.subject(hub, 'b')['batch']",
                "Incompatible types in assignment",
            ),
            "fingerprint-hashes-as-int": (
                "n: int = pipeline_api.load().fingerprint(directory)['hashes']",
                "Incompatible types in assignment",
            ),
            "pull-result-as-str": (
                "n: str = pipeline_api.load().pull(directory, directory, [])",
                "Incompatible types in assignment",
            ),
            "text-output-is-str": (
                "lease.run(['x'], text=True).stdout.decode()",
                'has no attribute "decode"',
            ),
            "bytes-output-is-bytes": (
                "lease.run(['x']).stdout.strip() + 'x'",
                "Unsupported operand types",
            ),
        }
        for name, (body, message) in misuses.items():
            with self.subTest(name):
                result = self.probe("s7b-" + name, header + body)
                found = self.probe_errors(result)
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertTrue(found, result.stdout)
                self.assertIn(message, "\n".join(found))
        correct = header + (
            "members: list[str] = batch.read_validated(directory)['members']\n"
            "ident: str = batch.Manager(hub).eligible()[0]['id']\n"
            "state: str = docsqueue._queue(hub)[0]['state']\n"
            "hashes: list[str] = pipeline_api.load().fingerprint(directory)['hashes']\n"
            "out: str = lease.run(['x'], text=True).stdout\n"
            "raw: bytes = lease.run(['x']).stdout\n"
            "passed: bool = load_ci_receipt(read_json(directory / 'x'), 'x')['passed']\n"
        )
        result = self.probe("s7b-correct", correct)
        self.assertEqual(self.probe_errors(result), [], result.stdout + result.stderr)

    def test_08_the_pipeline_contract_is_a_real_check_since_pipeline_is_typed(self) -> None:
        # Changing a return type in the Protocol, or in pipeline.py, is now a mypy error at the
        # assignment in `pipeline_api.load` (it was accepted whatever the signature while
        # pipeline.py was untyped).
        for path, old, new in (
            (
                "tools/gate/pipeline_api.py",
                "def hashes(self, repo: Path) -> set[str]: ...",
                "def hashes(self, repo: Path) -> list[str]: ...",
            ),
            (
                "tools/pipeline.py",
                "def hashes(repo: Path) -> set[str]:",
                "def hashes(repo: Path) -> frozenset[str]:",
            ),
        ):
            with self.subTest(path):
                result = self.probe("contract-" + Path(path).stem, "", edits=[(path, old, new)])
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertIn("pipeline_api.py", result.stdout)
                self.assertIn("hashes", result.stdout)

    def test_09_a_type_error_in_the_executed_entry_point_logic_fails_mypy(self) -> None:
        # tools/ck is checked as a script: a deliberate error in logic it executes (not in a dead
        # corner) is a mypy failure naming tools/ck, and so is one in the checkpoint-side launcher.
        for path, old, new in (
            (
                "tools/ck",
                "def verify(hub: Path, state: State) -> Path:",
                "def verify(hub: Path, state: State) -> int:",
            ),
            (
                "tools/ck",
                "launch(verify(hub, state), root, args)",
                "launch(verify(hub, state), 7, args)",
            ),
            (
                "tools/launcher.py",
                "                cli.main(copy, hub)",
                "                cli.main(copy, 3)",
            ),
        ):
            with self.subTest(path + " " + old[:30]):
                result = self.probe("entry-" + Path(path).stem, "", edits=[(path, old, new)])
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertIn(path + ":", result.stdout)

    def test_07_the_subprocess_wrapper_agrees_with_subprocess_on_text_and_bytes(self) -> None:
        # Review of S7b: every option that selects text mode (text, encoding, errors,
        # universal_newlines) gives str, none gives bytes, an option the wrapper does not support
        # is refused, and the paired runtime behaviour is in tests/test_lease.py (TextModes).
        header = "from gate import lease\n"
        misuses = {
            "encoding-is-not-bytes": (
                "raw: bytes = lease.check_output(['echo', 'ok'], encoding='utf-8')",
                "Incompatible types in assignment",
            ),
            "run-encoding-is-not-bytes": (
                "out: bytes = lease.run(['echo'], encoding='utf-8', capture_output=True).stdout",
                "Incompatible types in assignment",
            ),
            "errors-is-not-bytes": (
                "out: bytes = lease.run(['echo'], errors='strict').stdout",
                "Incompatible types in assignment",
            ),
            "universal-newlines-is-not-bytes": (
                "out: bytes = lease.check_output(['echo'], universal_newlines=True)",
                "Incompatible types in assignment",
            ),
            "default-is-not-str": (
                "out: str = lease.run(['echo'], capture_output=True).stdout",
                "Incompatible types in assignment",
            ),
            "check-output-default-is-not-str": (
                "out: str = lease.check_output(['echo'])",
                "Incompatible types in assignment",
            ),
            "empty-encoding-is-not-str": (
                "out: str = lease.check_output(['x'], encoding='')",
                "Incompatible types in assignment",
            ),
            "dynamic-errors-is-not-str": (
                "def f(handler: str) -> str:\n    return lease.check_output(['x'], errors=handler)",
                "Incompatible return value type",
            ),
            "other-codec-is-not-str": (
                "out: str = lease.check_output(['x'], encoding='latin-1')",
                "Incompatible types in assignment",
            ),
            "unsupported-option": (
                "lease.run(['echo'], shell=True)",
                'Unexpected keyword argument "shell"',
            ),
        }
        for name, (body, message) in misuses.items():
            with self.subTest(name):
                result = self.probe("lease-" + name, header + body)
                found = self.probe_errors(result)
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertTrue(found, result.stdout)
                self.assertIn(message, "\n".join(found))
        correct = header + (
            "a: str = lease.run(['x'], text=True, input='i').stdout\n"
            "b: str = lease.run(['x'], encoding='utf-8', capture_output=True).stdout\n"
            "c: str = lease.run(['x'], errors='strict').stdout\n"
            "d: str = lease.run(['x'], universal_newlines=True).stdout\n"
            "e: bytes = lease.run(['x'], capture_output=True, input=b'i').stdout\n"
            "f: str = lease.check_output(['x'], encoding='utf-8')\n"
            "g: bytes = lease.check_output(['x'])\n"
            "def either(flag: bool) -> str | bytes:\n"
            "    return lease.run(['x'], text=flag).stdout\n"
            "h: str = lease.check_output(['x'], text=True, cwd='/tmp', pass_fds=(1,))\n"
            "def named(codec: str) -> str | bytes:\n"
            "    return lease.check_output(['x'], encoding=codec)  # may be empty, so not str\n"
        )
        result = self.probe("lease-correct", correct)
        self.assertEqual(self.probe_errors(result), [], result.stdout + result.stderr)


if __name__ == "__main__":
    unittest.main()
