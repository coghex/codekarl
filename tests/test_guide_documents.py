"""CK-51: guide helper heading-document, destination, and boundary tests."""

import ast
import json
import os
import re
import shutil
import subprocess
import sys
import unittest
from pathlib import Path
from unittest import mock

from guide_fix import (
    CLOCK,
    ECONOMY,
    MILITARY,
    PRICES_QUOTE,
    QUOTE,
    REPO,
    VISION,
    Fixture,
    ck_guide,
    objects,
    run_main,
    sha,
    tree_digests,
)


class HeadingDocuments(Fixture):
    """CK-87: the heading is `docs/vision.md` plus the `docs/game/*.md` files the pin lists."""

    def setUp(self) -> None:
        super().setUp()
        self.world.files["docs/game/economy.md"] = ECONOMY
        self.world.files["docs/game/military.md"] = MILITARY
        self.world.standard_world()

    def principle(self, quote: str, section: str, **extra: str) -> dict[str, str]:
        return {
            "section": section,
            "quote": quote,
            "sha256": sha(quote),
            "reading": "aligned",
            "note": "",
            **extra,
        }

    def documents(self, run: Path) -> dict[str, dict[str, object]]:
        found = json.loads((run / "inventory.json").read_text())["documents"]
        return {str(item["path"]): item for item in objects(found)}

    def test_a_every_game_document_is_pinned_with_no_in_range_change(self) -> None:
        _stem, run = self.start()
        documents = self.documents(run)
        # Nothing in the range changed the game documents (D2 changed only `docs/note.md`, a contract).
        self.assertEqual(
            sorted(documents),
            ["docs/game/economy.md", "docs/game/military.md", "docs/note.md", "docs/vision.md"],
        )
        for name, text in (("docs/game/economy.md", ECONOMY), ("docs/game/military.md", MILITARY)):
            self.assertEqual(documents[name]["sha256"], sha(text))
            self.assertEqual(documents[name]["publication"], "")
            self.assertEqual((run / "pinned" / name).read_text(), text)

    def test_b_only_direct_game_markdown_files_join_the_heading(self) -> None:
        self.world.files["docs/game/notes.txt"] = "not markdown\n"
        self.world.files["docs/game/deeper/more.md"] = "# deeper\n"
        self.world.files["docs/gamer.md"] = "# not game\n"
        self.world.files["docs/design.md"] = "# a contract\n"
        self.world.batch("B3", ["PATCHB3"])
        self.world.publish_head()
        _stem, run = self.start()
        self.assertEqual(
            sorted(self.documents(run)),
            ["docs/game/economy.md", "docs/game/military.md", "docs/note.md", "docs/vision.md"],
        )

    def test_c_a_principle_may_name_a_game_document_and_validates_against_it(self) -> None:
        stem, run = self.start()
        economy = self.principle(PRICES_QUOTE, "## Prices", document="docs/game/economy.md")
        self.judge(run, {}, principles={"vision.prices": economy})
        self.report(stem)
        status, _out, err = self.finish(stem)
        self.assertEqual(status, 0, err)

    def test_d_a_quote_only_another_heading_document_has_is_refused_naming_the_document(
        self,
    ) -> None:
        stem, run = self.start()
        cases = (
            # The economy's quote claimed against the military document, and the vision's against a game file.
            (
                self.principle(PRICES_QUOTE, "## Prices", document="docs/game/military.md"),
                "military",
            ),
            (self.principle(QUOTE, "## Economy", document="docs/game/economy.md"), "economy"),
            # A game quote with no `document` is checked against the vision.
            (self.principle(PRICES_QUOTE, "## Prices"), "docs/vision.md"),
        )
        for entry, name in cases:
            with self.subTest(name=name, quote=entry["quote"]):
                self.judge(run, {}, principles={"vision.mixed": entry})
                self.report(stem)
                status, _out, err = self.finish(stem)
                self.assertEqual(status, 1, err)
                self.assertIn("the quote is not in docs/", err)
                self.assertIn(name, err)
                self.assertFalse(self.cursor_path.exists())

    def test_e_a_document_outside_the_heading_set_is_refused(self) -> None:
        stem, run = self.start()
        self.world.files["docs/design.md"] = "# design\n"
        for document in (
            "docs/design.md",
            "docs/guide/CURSOR.md",
            "docs/game/deeper/more.md",
            "docs/game/../vision.md",
            "../docs/vision.md",
            "/docs/vision.md",
            "docs/game/economy.txt",
            "docs/game/",
            "src/lib.rs",
        ):
            with self.subTest(document=document):
                entry = self.principle(QUOTE, "## Economy", document=document)
                self.judge(run, {}, principles={"vision.outside": entry})
                self.report(stem)
                status, _out, err = self.finish(stem)
                self.assertEqual(status, 1, err)
                self.assertIn("is not a heading document", err)

    GAME_NAMES = (
        "economy.md",
        "with space.md",
        "_leading_underscore.md",
        "Caf\u00e9 \u7d4c\u6e08.md",
        ".hidden.md",
        "UPPER.MD.md",
        "a'quote.md",
        "dots.in.name.md",
        "-dash.md",
    )

    def test_n_every_direct_game_markdown_name_shape_joins_the_heading_and_is_usable(self) -> None:
        for name in self.GAME_NAMES:
            self.world.files[f"docs/game/{name}"] = (
                f"# {name}\n\n## Part\n\n- **Firm.** Kept in {name}.\n"
            )
        self.world.batch("B3", ["PATCHB3"])
        self.world.publish_head()
        stem, run = self.start()
        documents = self.documents(run)
        for name in self.GAME_NAMES:
            path = f"docs/game/{name}"
            with self.subTest(path=path):
                self.assertIn(path, documents)
                self.assertEqual((run / "pinned" / path).read_text(), self.world.files[path])
        # Each one carries a principle that validates.
        principles: dict[str, object] = {
            f"vision.shape-{index}": self.principle(
                f"Kept in {name}.", "## Part", document=f"docs/game/{name}"
            )
            for index, name in enumerate(self.GAME_NAMES)
        }
        self.judge(run, {}, principles=principles)
        self.report(stem)
        status, _out, err = self.finish(stem)
        self.assertEqual(status, 0, err)

    def test_o_names_that_are_not_direct_markdown_children_stay_out_of_the_heading(self) -> None:
        for path in (
            "docs/game/sub/deeper.md",
            "docs/game/notes.txt",
            "docs/game/noextension",
            "docs/game/.md",
            "docs/game/md",
            "docs/gamer/x.md",
            "docs/game.md",
            "docs/Game/x.md",
            "docs/game/line\nbreak.md",
        ):
            with self.subTest(path=path):
                self.assertFalse(ck_guide.is_heading_document(path), path)
        self.assertTrue(ck_guide.is_heading_document("docs/vision.md"))
        self.assertTrue(ck_guide.is_heading_document("docs/game/a b.md"))
        self.assertEqual(
            ck_guide.heading_documents(
                {"docs/game/x y.md": "1", "docs/game/z/q.md": "2", "docs/game/w.txt": "3"}
            ),
            ["docs/game/x y.md", "docs/vision.md"],
        )

    def test_p_an_explicit_invalid_document_is_refused_and_never_read_as_the_vision(self) -> None:
        stem, run = self.start()
        for value in (
            17,
            None,
            "",
            True,
            0,
            [],
            ["docs/vision.md"],
            {"path": "docs/vision.md"},
            " ",
            "vision",
        ):
            with self.subTest(document=value):
                entry = self.principle(QUOTE, "## Economy")
                entry["document"] = value  # type: ignore[assignment]
                self.judge(run, {}, principles={"vision.economy": entry})
                self.report(stem)
                for command in (
                    ["validate", "--run", stem, "--docs-copy", str(self.world.docs)],
                    ["finish", "--run", stem, "--docs-copy", str(self.world.docs)],
                ):
                    status, _out, err = run_main(command, self.world, at=CLOCK + 100)
                    self.assertEqual(status, 1, (command[0], err))
                    self.assertIn("`document`", err)
                    self.assertIn("is not a heading document", err)
                    self.assertIn(repr(value), err)
                # Nothing was persisted.
                self.assertFalse(self.cursor_path.exists())
                self.assertEqual(
                    list((self.world.docs / "docs" / "guide").glob("*.coverage.md")), []
                )

    def test_q_the_vision_is_the_default_only_when_document_is_absent(self) -> None:
        stem, run = self.start()
        absent = self.principle(QUOTE, "## Economy")
        explicit = self.principle(QUOTE, "## Economy", document="docs/vision.md")
        self.assertNotIn("document", absent)
        for entry in (absent, explicit):
            self.judge(run, {}, principles={"vision.economy": entry})
            self.report(stem)
            status, _out, err = run_main(
                ["validate", "--run", stem, "--docs-copy", str(self.world.docs)], self.world
            )
            self.assertEqual(status, 0, err)

    def test_f_a_game_path_the_pin_does_not_list_is_refused_even_if_it_looks_allowed(self) -> None:
        stem, run = self.start()
        entry = self.principle(PRICES_QUOTE, "## Prices", document="docs/game/unpinned.md")
        self.judge(run, {}, principles={"vision.unpinned": entry})
        self.report(stem)
        status, _out, err = self.finish(stem)
        self.assertEqual(status, 1, err)
        self.assertIn("no usable pinned docs/game/unpinned.md", err)

    def test_g_a_coverage_without_document_validates_exactly_as_before(self) -> None:
        stem, run = self.start()
        self.judge(run, {}, principles={"vision.economy": self.principle(QUOTE, "## Economy")})
        self.report(stem)
        self.assertEqual(self.finish(stem)[0], 0)

    def test_h_missing_or_altered_stored_game_bytes_are_refused_even_with_no_principle(
        self,
    ) -> None:
        stem, run = self.start()
        self.judge(run, {})
        self.report(stem)
        stored = run / "pinned/docs/game/economy.md"
        stored.write_text(ECONOMY + "altered\n")
        status, _out, err = self.finish(stem)
        self.assertEqual(status, 1)
        self.assertIn("stored copy of docs/game/economy.md is missing or does not match", err)
        stored.unlink()
        status, _out, err = self.finish(stem)
        self.assertEqual(status, 1)
        self.assertIn("stored copy of docs/game/economy.md is missing or does not match", err)
        stored.write_text(ECONOMY)
        self.assertEqual(self.finish(stem)[0], 0)

    def test_i_a_principle_on_a_game_document_needs_its_stored_copy(self) -> None:
        stem, run = self.start()
        entry = self.principle(PRICES_QUOTE, "## Prices", document="docs/game/economy.md")
        self.judge(run, {}, principles={"vision.prices": entry})
        self.report(stem)
        (run / "pinned/docs/game/economy.md").write_text("# tampered\n")
        status, _out, err = self.finish(stem)
        self.assertEqual(status, 1)
        self.assertIn("no usable pinned docs/game/economy.md", err)

    def test_j_a_checkpoint_game_file_that_differs_from_the_fingerprint_is_refused_at_start(
        self,
    ) -> None:
        (self.world.checkpoint / "docs/game/economy.md").write_text(ECONOMY + "unpublished\n")
        stem = self.pin()
        status, _out, err = self.resume(stem)
        self.assertEqual(status, 1)
        self.assertIn("the pinned docs/game/economy.md does not match the pin's fingerprint", err)

    def test_k_a_game_file_the_pin_lists_but_the_checkpoint_cannot_provide_is_refused(self) -> None:
        (self.world.checkpoint / "docs/game/military.md").unlink()
        stem = self.pin()
        status, _out, err = self.resume(stem)
        self.assertEqual(status, 1)
        self.assertIn("the pinned docs/game/military.md cannot be read from the checkpoint", err)

    def test_l_recheck_reports_an_edit_an_addition_and_a_deletion_of_a_heading_document(
        self,
    ) -> None:
        stem, run = self.start()
        self.judge(run, {})
        before = json.dumps(self.coverage(run)["documents"], sort_keys=True)
        self.world.files["docs/game/economy.md"] = ECONOMY + "\n- **Open.** Tax.\n"  # edited
        self.world.files["docs/game/maritime.md"] = "# Maritime\n"  # added
        del self.world.files["docs/game/military.md"]  # deleted
        self.world.docs_publication(
            "D3",
            ["PATCHD3"],
            ["PATCHD3"],
            ("docs/game/economy.md", "docs/game/maritime.md", "docs/game/military.md"),
        )
        self.world.publish_head()
        # `publish_head` writes the files that exist; the deleted one must go from the checkpoint too.
        (self.world.checkpoint / "docs/game/military.md").unlink(missing_ok=True)
        status, _out, err = run_main(["recheck", "--run", stem], self.world)
        self.assertEqual(status, 0, err)
        found = {
            (item["path"], item["change"])
            for item in objects(self.coverage(run)["pending"])
            if item["kind"] == "document"
        }
        self.assertEqual(
            found,
            {
                ("docs/game/economy.md", "published since the pin"),
                ("docs/game/maritime.md", "added since the pin"),
                ("docs/game/military.md", "deleted since the pin"),
            },
        )
        # The pin and the pinned inventory do not move.
        self.assertEqual(json.dumps(self.coverage(run)["documents"], sort_keys=True), before)
        self.assertEqual((run / "pinned/docs/game/military.md").read_text(), MILITARY)

    def test_m_recheck_reports_a_vision_edit_and_nothing_for_unchanged_heading_documents(
        self,
    ) -> None:
        stem, run = self.start()
        status, _out, err = run_main(["recheck", "--run", stem], self.world)
        self.assertEqual(status, 0, err)
        self.assertEqual(
            [item for item in objects(self.coverage(run)["pending"]) if item["kind"] == "document"],
            [],
        )
        self.world.files["docs/vision.md"] = VISION + "\nA later edit.\n"
        self.world.docs_publication("D3", ["PATCHD3"], ["PATCHD3"], ("docs/vision.md",))
        self.world.publish_head()
        status, _out, err = run_main(["recheck", "--run", stem], self.world)
        self.assertEqual(status, 0, err)
        found = [
            (item["path"], item["change"])
            for item in objects(self.coverage(run)["pending"])
            if item["kind"] == "document"
        ]
        self.assertEqual(found, [("docs/vision.md", "published since the pin")])


class Destination(Fixture):
    """B5: `--docs-copy` can never be one of the hub's record trees."""

    def setUp(self) -> None:
        super().setUp()
        self.world.standard_world()
        self.stem, self.run_dir = self.start()
        self.judge(self.run_dir, {})
        self.report(self.stem)

    def protected(self) -> dict[str, Path]:
        pipeline = self.world.hub / ".pipeline"
        alias = self.world.base / "alias"
        alias.symlink_to(self.world.checkpoint)
        return {
            "checkpoint": self.world.checkpoint,
            "checkpoints": pipeline / "checkpoints",
            "queue": pipeline / "queue",
            "batches": pipeline / "batches",
            "docs records": pipeline / "docs",
            "metadata": self.world.meta,
            "inside the metadata": self.world.meta / "issues",
            "hub root": self.world.hub,
            "symlink into the checkpoint": alias,
            "inside the checkpoint": self.world.checkpoint / "src",
        }

    def test_finish_and_rebuild_refuse_protected_destinations_and_write_nothing(self) -> None:
        for name, destination in self.protected().items():
            with self.subTest(destination=name):
                before = tree_digests(self.world.hub, self.world.meta)
                for args in (
                    ["finish", "--run", self.stem, "--docs-copy", str(destination)],
                    ["rebuild-cursor", "--docs-copy", str(destination)],
                ):
                    status, _out, err = run_main(args, self.world)
                    self.assertEqual(status, 1, err)
                    self.assertIn("refusing --docs-copy", err)
                self.assertEqual(tree_digests(self.world.hub, self.world.meta), before)

    def test_a_worker_copy_and_an_outside_copy_are_allowed(self) -> None:
        inside = self.world.hub / ".pipeline" / "workers" / "guide-docs"
        shutil.copytree(self.world.docs, inside)
        status, _out, err = run_main(
            ["finish", "--run", self.stem, "--docs-copy", str(inside)], self.world
        )
        self.assertEqual(status, 0, err)
        self.assertTrue((inside / "docs/guide/CURSOR.md").is_file())
        self.assertEqual(self.finish(self.stem)[0], 0)

    def linked_copy(self) -> Path:
        """A copy of the docs copy that the test then turns into a symlinked layout."""
        linked = self.world.base / "linked"
        shutil.copytree(self.world.docs, linked, symlinks=True)
        return linked

    def refused_without_writing(self, linked: Path, needle: str) -> None:
        trees = (self.world.hub, self.world.meta, linked)
        before = tree_digests(*trees)
        for args in (
            ["finish", "--run", self.stem, "--docs-copy", str(linked)],
            ["rebuild-cursor", "--docs-copy", str(linked)],
        ):
            status, _out, err = run_main(args, self.world)
            self.assertEqual(status, 1, err)
            self.assertIn(needle, err)
        self.assertEqual(tree_digests(*trees), before)

    def test_a_docs_symlink_into_the_checkpoint_is_refused(self) -> None:
        linked = self.linked_copy()
        shutil.rmtree(linked / "docs")
        (linked / "docs").symlink_to(self.world.checkpoint / "docs")
        self.refused_without_writing(linked, "refusing to write")

    def test_a_docs_guide_symlink_into_the_checkpoint_is_refused(self) -> None:
        linked = self.linked_copy()
        (self.world.checkpoint / "docs/guide").mkdir()
        shutil.rmtree(linked / "docs/guide")
        (linked / "docs/guide").symlink_to(self.world.checkpoint / "docs/guide")
        self.refused_without_writing(linked, "refusing to write")

    def test_a_leaf_cursor_symlink_into_the_checkpoint_is_refused(self) -> None:
        linked = self.linked_copy()
        (linked / "docs/guide/CURSOR.md").symlink_to(self.world.checkpoint / "src/lib.rs")
        self.refused_without_writing(linked, "refusing to write")
        self.assertEqual((self.world.checkpoint / "src/lib.rs").read_text(), "pub fn a() {}\n")

    def test_a_leaf_coverage_symlink_into_the_checkpoint_is_refused_by_finish(self) -> None:
        linked = self.linked_copy()
        (linked / f"docs/guide/{self.stem}.coverage.md").symlink_to(
            self.world.checkpoint / "src/lib.rs"
        )
        trees = (self.world.hub, self.world.meta, linked)
        before = tree_digests(*trees)
        status, _out, err = run_main(
            ["finish", "--run", self.stem, "--docs-copy", str(linked)], self.world
        )
        self.assertEqual(status, 1, err)
        self.assertIn("refusing to write", err)
        self.assertEqual(tree_digests(*trees), before)

    def test_symlinks_to_other_outside_trees_and_into_the_metadata_are_refused(self) -> None:
        for target in (self.world.base / "elsewhere", self.world.meta / "issues"):
            with self.subTest(target=target.name):
                target.mkdir(exist_ok=True)
                linked = self.linked_copy()
                shutil.rmtree(linked / "docs/guide")
                (linked / "docs/guide").symlink_to(target)
                self.refused_without_writing(linked, "refusing to write")
                shutil.rmtree(self.world.base / "linked", ignore_errors=True)

    def test_a_symlink_that_stays_inside_the_docs_copy_is_allowed(self) -> None:
        linked = self.linked_copy()
        (linked / "docs/real-guide").mkdir()
        shutil.copy2(linked / f"docs/guide/{self.stem}.md", linked / "docs/real-guide")
        shutil.rmtree(linked / "docs/guide")
        (linked / "docs/guide").symlink_to(linked / "docs/real-guide")
        status, _out, err = run_main(
            ["finish", "--run", self.stem, "--docs-copy", str(linked)], self.world
        )
        self.assertEqual(status, 0, err)
        self.assertTrue((linked / "docs/real-guide/CURSOR.md").is_file())


class Boundary(Fixture):
    """The helper reads and writes only what it should, and never starts a process."""

    def setUp(self) -> None:
        super().setUp()
        self.world.standard_world()

    def watched(self) -> dict[str, str]:
        """Every file the helper must leave alone, except its own run directories."""
        everything = tree_digests(self.world.hub, self.world.meta, self.world.copy)
        everything[str(self.world.log_file)] = sha(self.world.log_file.read_bytes())
        return {k: v for k, v in everything.items() if "/coordination/guide/" not in k}

    def test_no_command_changes_a_watched_file_or_starts_a_process(self) -> None:
        def forbidden(*_args: object, **_kwargs: object) -> None:
            raise AssertionError("the helper started a process")

        stem = ""
        with (
            mock.patch.object(subprocess, "run", forbidden),
            mock.patch.object(subprocess, "Popen", forbidden),
            mock.patch.object(subprocess, "check_output", forbidden),
            mock.patch.object(subprocess, "check_call", forbidden),
            mock.patch.object(subprocess, "call", forbidden),
            mock.patch.object(os, "system", forbidden),
            mock.patch.object(os, "popen", forbidden),
        ):
            before = self.watched()
            run_main(["status"], self.world)
            self.assertEqual(self.watched(), before)
            stem = self.pin()
            self.assertEqual(self.watched(), before)
            self.assertEqual(self.resume(stem)[0], 0)
            self.assertEqual(self.watched(), before)
            run = self.world.hub / ".pipeline/coordination/guide" / stem
            self.judge(run, {})
            self.report(stem)
            for args in (["recheck", "--run", stem], ["validate", "--run", stem]):
                self.assertEqual(run_main(args, self.world)[0], 0)
                self.assertEqual(self.watched(), before)
            self.assertEqual(self.finish(stem)[0], 0)
            self.assertEqual(self.watched(), before)
            self.assertEqual(
                run_main(["rebuild-cursor", "--docs-copy", str(self.world.docs)], self.world)[0], 0
            )
            self.assertEqual(self.watched(), before)
        changed = {path.name for path in (self.world.docs / "docs/guide").iterdir()}
        self.assertEqual(changed, {"CURSOR.md", f"{stem}.md", f"{stem}.coverage.md"})

    def test_the_source_imports_no_process_module(self) -> None:
        tree = ast.parse((REPO / "tools/guide/ck_guide.py").read_text())
        imported = {
            alias.name.split(".")[0]
            for node in ast.walk(tree)
            if isinstance(node, ast.Import)
            for alias in node.names
        } | {
            (node.module or "").split(".")[0]
            for node in ast.walk(tree)
            if isinstance(node, ast.ImportFrom)
        }
        for module in ("subprocess", "os", "shutil", "socket", "multiprocessing", "pty"):
            self.assertNotIn(module, imported)

    def test_run_stems_fit_the_worker_name_rule_read_from_the_gate(self) -> None:
        source = (REPO / "tools/gate/cli.py").read_text()
        found = re.search(r're\.fullmatch\(r"([^"]+)", args\.name\)', source)
        self.assertIsNotNone(found)
        rule = found.group(1) if found else ""
        stem = self.pin()
        self.assertRegex(f"guide-{stem}", f"^(?:{rule})$")

    def test_a_cold_cli_run_writes_no_bytecode_into_its_code_tree(self) -> None:
        code = self.world.base / "code" / "tools"
        code.mkdir(parents=True)
        shutil.copy2(REPO / "tools" / "ck-guide", code / "ck-guide")
        for name in ("guide", "gate"):
            shutil.copytree(
                REPO / "tools" / name, code / name, ignore=shutil.ignore_patterns("__pycache__")
            )
        env = {
            key: value
            for key, value in os.environ.items()
            if key not in ("PYTHONDONTWRITEBYTECODE", "PYTHONPYCACHEPREFIX")
        }
        before = tree_digests(code)
        result = subprocess.run(
            [
                sys.executable,
                str(code / "ck-guide"),
                "--hub",
                str(self.world.hub),
                "--meta",
                str(self.world.meta),
                "status",
            ],
            capture_output=True,
            text=True,
            check=False,
            env=env,
            timeout=60,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(sorted(path.name for path in code.rglob("__pycache__")), [])
        self.assertEqual(tree_digests(code), before)

    def test_the_extensionless_shim_runs_the_helper(self) -> None:
        shim = REPO / "tools" / "ck-guide"
        result = subprocess.run(
            [
                sys.executable,
                str(shim),
                "--hub",
                str(self.world.hub),
                "--meta",
                str(self.world.meta),
                "status",
            ],
            capture_output=True,
            text=True,
            check=False,
            timeout=60,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("cursor: none", result.stdout)
        self.assertTrue(os.access(shim, os.X_OK))

    def test_errors_are_one_line_and_exit_one(self) -> None:
        status, out, err = run_main(["recheck", "--run", "20260101t000000z-abcdef01"], self.world)
        self.assertEqual((status, out), (1, ""))
        self.assertEqual(len(err.strip().splitlines()), 1)
        self.assertTrue(err.startswith("ck-guide: "))


if __name__ == "__main__":
    unittest.main()
