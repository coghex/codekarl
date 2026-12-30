"""CK-348: Ireland water import tooling tests for water cells, refusals, and the format contract."""

import math
import sys
import tempfile
import unittest
from collections.abc import Sequence
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from map_waters_fix import (
    CROP,
    TIDAL,
    CellList,
    Dyn,
    W,
    centre,
    flat_areas,
    river,
    segment,
    terrain_rows,
)


class Cells(unittest.TestCase):
    def polygon(
        self, c0: float, r0: float, c1: float, r1: float
    ) -> list[list[tuple[float, float]]]:
        return [[CROP.latlon_at(c, r) for c, r in ((c0, r0), (c1, r0), (c1, r1), (c0, r1))]]

    def test_more_than_half_and_exactly_half_of_a_cell(self) -> None:
        self.assertEqual(W.cover_cells([self.polygon(5.0, 5.0, 6.0, 6.0)], CROP), {(5, 5)})
        self.assertEqual(W.cover_cells([self.polygon(5.0, 5.0, 5.7, 6.0)], CROP), {(5, 5)})
        self.assertEqual(
            W.cover_cells([self.polygon(5.0, 5.0, 5.5, 6.0)], CROP), set()
        )  # exactly half
        self.assertEqual(W.cover_cells([self.polygon(5.0, 5.0, 5.4, 6.0)], CROP), set())
        shell_and_hole = self.polygon(2.0, 2.0, 8.0, 8.0) + self.polygon(4.0, 4.0, 6.0, 6.0)
        covered = W.cover_cells([shell_and_hole], CROP)
        self.assertNotIn((4, 4), covered)
        self.assertIn((3, 3), covered)
        self.assertEqual(len(covered), 36 - 4)

    def plan(
        self,
        rows: list[list[int]],
        tidal: CellList = (),
        loughs: Sequence[Dyn] = (),
        kept: dict[tuple[int, int], str] | None = None,
    ) -> Dyn:
        return W.decide_water(rows, dict.fromkeys(tidal, "Estuary"), loughs, kept)

    def small(self, lakes: CellList = (), width: int = 10, height: int = 8) -> list[list[int]]:
        # the sea is the last two columns
        return terrain_rows(lambda c, r: c >= width - 2, lakes, width, height)

    def test_a_tidal_cell_joined_to_the_sea_becomes_sea(self) -> None:
        plan = self.plan(self.small(), tidal=[(7, 3), (6, 3), (5, 3)])
        self.assertEqual(plan.change, {(7, 3): W.SEA, (6, 3): W.SEA, (5, 3): W.SEA})
        self.assertEqual(set(plan.sea_new.values()), {"Estuary"})
        self.assertEqual(plan.tidal_unjoined, {})

    def test_a_tidal_cell_joined_only_by_a_corner_or_cut_off_stays(self) -> None:
        plan = self.plan(
            self.small(), tidal=[(7, 2), (6, 3)]
        )  # (6, 3) touches the sea (8, 3)? no: (7, 2) joins, (6, 3) is a corner
        self.assertEqual(set(plan.change), {(7, 2)})
        self.assertEqual(set(plan.tidal_unjoined), {(6, 3)})
        plan = self.plan(self.small(), tidal=[(3, 3), (4, 3)])  # inland pool, not joined
        self.assertEqual(plan.change, {})
        self.assertEqual(set(plan.tidal_unjoined), {(3, 3), (4, 3)})

    def test_sea_cells_cut_off_from_the_open_sea_are_reported(self) -> None:
        rows = self.small()
        rows[4][3] = W.SEA
        plan = self.plan(rows)
        self.assertEqual(plan.sea_cut_off, {(3, 4)})
        self.assertEqual(plan.change, {})

    def test_a_lough_cell_is_added_on_land_but_not_over_the_sea(self) -> None:
        lough = W.LoughCells("Gill", "added", False, frozenset({(2, 2), (3, 2), (8, 2)}))
        plan = self.plan(self.small(), loughs=[lough])
        self.assertEqual(plan.change, {(2, 2): W.LAKE, (3, 2): W.LAKE})

    LAKE_TODAY = ((1, 1), (2, 1))

    def lough(self, name: str, cells: CellList, mode: str = "redrawn", keep: bool = False) -> Dyn:
        return W.LoughCells(name, mode, keep, frozenset(cells))

    def test_a_redrawn_lough_gives_back_cells_outside_the_survey_and_takes_the_land_nearest_them(
        self,
    ) -> None:
        rows = self.small(lakes=self.LAKE_TODAY)
        rows[0][0], rows[0][1] = (
            W.BOG,
            W.FOREST,
        )  # the nearest land to (1, 1) is a ring of eight; the first in row order is (0, 0)
        plan = self.plan(rows, loughs=[self.lough("A", [(2, 1), (3, 1)])])
        self.assertEqual(
            {c for c, v in plan.change.items() if v == W.LAKE}, {(3, 1)}
        )  # (2, 1) was lake already
        self.assertEqual(plan.returned, {(1, 1): W.BOG})
        self.assertEqual(plan.change[(1, 1)], W.BOG)
        self.assertEqual(plan.change[(3, 1)], W.LAKE)
        self.assertEqual(set(plan.change), {(1, 1), (3, 1)})

    def tie_rows(self, cells: dict[tuple[int, int], int]) -> list[list[int]]:
        """Lake today at (4, 4) and (5, 4); round (4, 4) every cell is sea or lake but those named."""
        rows = self.small(lakes=[(4, 4), (5, 4)], width=12)
        for column in (3, 4, 5):
            rows[3][column] = rows[5][column] = W.SEA
        rows[4][3] = W.SEA
        for (column, row), value in cells.items():
            rows[row][column] = value
        return rows

    def test_the_tie_for_nearest_land_goes_by_row_then_column(self) -> None:
        survey = [self.lough("A", [(5, 4)])]  # (4, 4) is the lake cell the survey does not hold
        row_first = self.plan(
            self.tie_rows({(5, 3): W.BOG, (3, 5): W.MARSH, (4, 5): W.MOUNTAIN}), loughs=survey
        )
        self.assertEqual(
            row_first.returned, {(4, 4): W.BOG}
        )  # row 3 comes before row 5, whatever the column
        column_second = self.plan(
            self.tie_rows({(3, 3): W.FOREST, (5, 3): W.BOG, (3, 5): W.MARSH}), loughs=survey
        )
        self.assertEqual(
            column_second.returned, {(4, 4): W.FOREST}
        )  # in one row, the smaller column
        self.assertEqual(column_second.change, {(4, 4): W.FOREST})

    def test_a_second_patch_of_lake_that_shares_no_cell_with_the_outline_is_untouched(self) -> None:
        rows = self.small(lakes=[(1, 1), (2, 1), (5, 5), (6, 5)])
        plan = self.plan(rows, loughs=[self.lough("A", [(2, 1), (3, 1)])])
        self.assertNotIn((5, 5), plan.change)
        self.assertNotIn((6, 5), plan.change)
        self.assertEqual(set(plan.change), {(1, 1), (3, 1)})

    def test_keep_existing_keeps_the_patch_and_still_gains_cells(self) -> None:
        plan = self.plan(
            self.small(lakes=self.LAKE_TODAY), loughs=[self.lough("A", [(2, 1), (3, 1)], keep=True)]
        )
        self.assertEqual(plan.change, {(3, 1): W.LAKE})
        self.assertEqual(plan.returned, {})

    def test_a_keep_point_and_a_location_cell_stay_as_they_are_inside_an_outline(self) -> None:
        kept = {(3, 1): "keep island", (6, 3): "location devenish"}
        plan = self.plan(
            self.small(),
            tidal=[(6, 3), (7, 3)],
            loughs=[self.lough("A", [(3, 1), (4, 1)], "added")],
            kept=kept,
        )
        self.assertEqual(plan.change, {(7, 3): W.SEA, (4, 1): W.LAKE})
        self.assertEqual(plan.would_sea, {(6, 3)})
        self.assertEqual(plan.would_lough, {(3, 1)})
        lake = self.small(lakes=self.LAKE_TODAY)
        plan = self.plan(lake, loughs=[self.lough("A", [(2, 1), (3, 1)])], kept={(1, 1): "keep"})
        self.assertEqual(plan.change, {(3, 1): W.LAKE})  # (1, 1) would have been returned to land

    PATCH = ((1, 1), (2, 1), (3, 1), (4, 1))

    def two_loughs(self, lakes: CellList, keep_a: bool = False, swap: bool = False) -> Dyn:
        a = self.lough("A", [(1, 1), (2, 1)], keep=keep_a)
        b = self.lough("B", [(3, 1), (4, 1)])
        return self.plan(self.small(lakes=lakes, width=12), loughs=[b, a] if swap else [a, b])

    def test_two_redrawn_loughs_on_one_patch_erase_nothing_the_other_keeps(self) -> None:
        for swap in (False, True):
            self.assertEqual(self.two_loughs(self.PATCH, swap=swap).change, {})
        longer = (*self.PATCH, (5, 1))
        for swap in (False, True):
            self.assertEqual(self.two_loughs(longer, swap=swap).change, {(5, 1): W.PASTURE})
            self.assertEqual(self.two_loughs(longer, keep_a=True, swap=swap).change, {})

    def test_every_case_appears_in_the_report_and_the_text_is_the_same_twice_and_in_either_order(
        self,
    ) -> None:
        rows = terrain_rows(lakes=(*self.PATCH, (5, 1)), width=64, height=32)
        grid = W.MapGrid(CROP, rows, [[10.0] * 64 for _ in range(32)])

        def survey(code: str, cells: Sequence[tuple[int, int]]) -> Dyn:
            ring = [
                CROP.latlon_at(c, r)
                for c, r in (
                    (cells[0][0], 1.0),
                    (cells[-1][0] + 1.0, 1.0),
                    (cells[-1][0] + 1.0, 2.0),
                    (cells[0][0], 2.0),
                )
            ]
            return W.Outline(code, code, 0.5, ([ring],), "epa")

        surveys = W.Surveys(lakes=[survey("A", [(1, 1), (2, 1)]), survey("B", [(3, 1), (4, 1)])])
        text = (
            '[[lough]]\nname = "{0}"\nsource = "{0}"\nmode = "redrawn"\n{2}\n'
            '[[lough]]\nname = "{1}"\nsource = "{1}"\nmode = "redrawn"\n'
            '[[keep]]\nid = "k"\nreason = "owner"\npoint = [{3}, {4}]\n'
        )
        point = centre(0, 0)
        forward = W.parse_waters(text.format("A", "B", "", *point))
        backward = W.parse_waters(text.format("B", "A", "", *point))
        first = W.build_waters(forward, surveys, grid, waters_sha="s")
        again = W.build_waters(forward, surveys, grid, waters_sha="s")
        swapped = W.build_waters(backward, surveys, grid, waters_sha="s")
        self.assertEqual(
            (first.rivers_toml, first.water, first.report),
            (again.rivers_toml, again.water, again.report),
        )
        self.assertEqual(first.water, swapped.water)
        self.assertEqual(first.plan.returned, {(5, 1): W.PASTURE})
        for words in (
            "A (redrawn)",
            "B (redrawn)",
            "returned to land: 1 cells (1 pasture)",
            "kept cell (0, 0): keep k",
            "## What Northern Ireland lacks",
        ):
            self.assertIn(words, first.report)
        kept = W.build_waters(
            W.parse_waters(
                text.format("A", "B", 'keep_existing = true\nreason = "Neagh by hand"', *point)
            ),
            surveys,
            grid,
        )
        self.assertEqual(kept.plan.returned, {})
        self.assertIn("kept by keep_existing: 1 cells: Neagh by hand", kept.report)

    def test_a_kept_location_is_listed_only_where_something_would_have_changed(self) -> None:
        rows = terrain_rows(lakes=(*self.PATCH, (5, 1)), width=64, height=32)
        grid = W.MapGrid(CROP, rows, [[10.0] * 64 for _ in range(32)])
        ring = [CROP.latlon_at(c, r) for c, r in ((1.0, 1.0), (5.0, 1.0), (5.0, 2.0), (1.0, 2.0))]
        surveys = W.Surveys(lakes=[W.Outline("A", "A", 0.5, ([ring],), "epa")])
        waters = W.parse_waters('[[lough]]\nname = "A"\nsource = "A"\nmode = "redrawn"\n')
        locations = {"on_the_edge": centre(5, 1), "nowhere": centre(30, 20)}
        report = W.build_waters(waters, surveys, grid, locations).report
        self.assertIn(
            "kept cell (5, 1): location on_the_edge (would have been returned to land)", report
        )
        self.assertNotIn("nowhere", report)

    def test_locations_are_reported_and_keep_their_cells(self) -> None:
        rows = terrain_rows(width=64, height=32)
        grid = W.MapGrid(CROP, rows, [[10.0] * 64 for _ in range(32)])
        ring = [
            CROP.latlon_at(c, r)
            for c, r in ((10.0, 10.0), (14.0, 10.0), (14.0, 12.0), (10.0, 12.0))
        ]
        surveys = W.Surveys(lakes=[W.Outline("L", "Lough", 1.0, ([ring],), "epa")])
        waters = W.parse_waters('[[lough]]\nname = "Lough"\nsource = "L"\nmode = "added"\n')
        locations = {"on": centre(11, 10), "beside": centre(9, 10), "far": centre(30, 20)}
        result = W.build_waters(waters, surveys, grid, locations)
        self.assertNotIn((11, 10), result.plan.change)
        self.assertEqual(result.water[10][11], W.UNCHANGED)
        self.assertIn("on stands on a cell that would have become water", result.report)
        self.assertIn("beside stands beside a cell that becomes water", result.report)
        self.assertNotIn("far stands", result.report)


class Refusals(unittest.TestCase):
    def test_an_existing_output_is_refused_naming_it_unless_forced(self) -> None:
        with tempfile.TemporaryDirectory(prefix="ck348-out-") as directory:
            target = Path(directory) / "rivers.toml"
            W._refuse_existing([target, Path(directory) / "water.png"], force=False)
            target.write_text("x", encoding="utf-8")
            with self.assertRaises(SystemExit) as raised:
                W._refuse_existing([target, Path(directory) / "water.png"], force=False)
            self.assertIn("rivers.toml", str(raised.exception))
            self.assertIn("--force", str(raised.exception))
            W._refuse_existing([target], force=True)


class FormatContract(unittest.TestCase):
    """The written network obeys CK-347 format rules 2 and 3 on the final terrain, or the build is refused before it writes."""

    RIVER_LOUGH_RIVER = (
        segment("r1", [(2, 10), (10, 10)], "Main"),
        segment("r2", [(10, 10), (14, 10), (18, 10)], None, continua="L", lake="IE_X_1"),
        segment("r3", [(18, 10), (30, 10), (46, 10)], "Main"),
        TIDAL,
    )

    def build(self, lakes: CellList = (), text: str = "", areas: float = 50.0) -> Dyn:
        waters = W.parse_waters(
            text
            or '[[river]]\nid = "main"\nname = "Main"\ntier = 1\nsource = { epa_names = ["Main"] }\n'
        )
        grid = W.MapGrid(CROP, terrain_rows(lakes=lakes), [[10.0] * 64 for _ in range(32)])
        return W.build_waters(
            waters,
            W.Surveys(rivers=list(self.RIVER_LOUGH_RIVER)),
            grid,
            area_source=flat_areas(areas),
        )

    def with_lakes(
        self,
        outline_code: str | None,
        listed: bool,
        lake_code: str | None = "IE_X_1",
        size: float = 5.0,
    ) -> Dyn:
        """The river-lough-river chain with a lake outline in the survey, listed in waters.toml or not; the lake itself lies elsewhere."""
        pieces = [
            segment("r1", [(2, 10), (10, 10)], "Main"),
            segment("r2", [(10, 10), (14, 10), (18, 10)], None, continua="L", lake=lake_code),
            segment("r3", [(18, 10), (30, 10), (46, 10)], "Main"),
            TIDAL,
        ]
        ring = [
            CROP.latlon_at(c, r)
            for c, r in ((20.0, 20.0), (20.0 + size, 20.0), (20.0 + size, 22.0), (20.0, 22.0))
        ]
        outlines = (
            [W.Outline(outline_code, "Lough Far", 0.4, ([ring],), "epa")] if outline_code else []
        )
        text = (
            '[[river]]\nid = "main"\nname = "Main"\ntier = 1\nsource = { epa_names = ["Main"] }\n'
        )
        if listed:
            text += f'\n[[lough]]\nname = "Lough Far"\nsource = "{outline_code}"\nmode = "added"\n'
        grid = W.MapGrid(CROP, terrain_rows(), [[10.0] * 64 for _ in range(32)])
        surveys = W.Surveys(rivers=pieces, lakes=outlines)
        return W.build_waters(W.parse_waters(text), surveys, grid, area_source=flat_areas(50.0))

    def test_a_lough_line_with_no_lough_under_it_is_written_as_a_river_with_its_reason(
        self,
    ) -> None:
        cases = (
            # (outline code in the survey, listed in waters.toml, the line's lake code, words in the reason)
            (None, False, "IE_X_1", "the survey gives the line no lake outline (lake code IE_X_1)"),
            (None, False, None, "the survey gives the line no lake outline (it has no lake code)"),
            (
                "IE_X_1",
                False,
                "IE_X_1",
                "an outline that is not in the list: Lough Far (IE_X_1), 0.40 km2",
            ),
            (
                "IE_X_1",
                True,
                "IE_X_1",
                "in the list and on the map, but no written segment midpoint of this stretch is in a lake cell: Lough Far",
            ),
        )
        for outline, listed, code, words in cases:
            with self.subTest(words=words):
                result = self.with_lakes(outline, listed, code)
                self.assertEqual(
                    [s.kind for s in result.network.stretches], ["river", "river", "river", "tidal"]
                )
                self.assertEqual(
                    [s.id for s in result.network.stretches],
                    ["main-01", "main-02", "main-03", "main-04"],
                )
                self.assertEqual(
                    [s.ends for s in result.network.stretches],
                    ["main-02", "main-03", "main-04", "sea"],
                )  # not merged
                self.assertEqual(list(result.network.lough_as_river), ["main-02"])
                self.assertIn(words, result.network.lough_as_river["main-02"])
                self.assertIn(
                    "## Lough lines written as rivers (the map has no lough under them)\n\n- main-02: river main: ",
                    result.report,
                )
                self.assertIn(words, result.report)
                self.assertIn("written as a river", result.rivers_toml)
                self.assertNotIn('kind = "lough"', result.rivers_toml)

    def test_reason_3_says_no_midpoint_not_that_the_line_crosses_only_land(self) -> None:
        """Spec r6: the line may touch a lake cell (here its first point) while no written segment midpoint is in one."""
        pieces = [
            segment("r1", [(2, 10), (10, 10)], "Main"),
            segment("r2", [(10, 10), (14, 10), (18, 10)], None, continua="L", lake="IE_X_1"),
            segment("r3", [(18, 10), (46, 10)], "Main"),
            TIDAL,
        ]
        ring = [
            CROP.latlon_at(c, r)
            for c, r in ((10.0, 10.0), (11.0, 10.0), (11.0, 11.0), (10.0, 11.0))
        ]
        outline = W.Outline("IE_X_1", "Lough Edge", 0.2, ([ring],), "epa")
        text = (
            '[[river]]\nid = "main"\nname = "Main"\ntier = 1\nsource = { epa_names = ["Main"] }\n'
            '\n[[lough]]\nname = "Lough Edge"\nsource = "IE_X_1"\nmode = "added"\n'
        )
        grid = W.MapGrid(CROP, terrain_rows(), [[10.0] * 64 for _ in range(32)])
        result = W.build_waters(
            W.parse_waters(text),
            W.Surveys(rivers=pieces, lakes=[outline]),
            grid,
            area_source=flat_areas(50.0),
        )
        self.assertEqual(
            result.plan.lough_new["Lough Edge"], {(10, 10)}
        )  # the lough is on the map, and the line starts in it
        reason = result.network.lough_as_river["main-02"]
        self.assertIn(
            "its lough is in the list and on the map, but no written segment midpoint of this stretch is in a lake cell: Lough Edge (IE_X_1)",
            reason,
        )
        self.assertNotIn("crosses only land", result.report)

    def test_a_listed_lough_with_no_cell_on_the_map_is_not_called_mapped(self) -> None:
        """Review 3, F1-R3: an outline of one eighth of a cell is a valid list entry that makes no lake cell."""
        mapped = self.with_lakes("IE_X_1", True)
        self.assertIn(
            "its lough is in the list and on the map, but no written segment midpoint of this stretch is in a lake cell: Lough Far (IE_X_1)",
            mapped.report,
        )
        empty = self.with_lakes("IE_X_1", True, size=0.125)
        self.assertEqual(empty.plan.lough_new["Lough Far"], set())
        self.assertIn(
            "- main-02: river main: its lough is in the list, but no cell of it is lake on the map: Lough Far (IE_X_1), its outline covers 0 cells",
            empty.report,
        )
        self.assertNotIn("in the list and on the map", empty.report)
        self.assertEqual(
            [s.kind for s in empty.network.stretches], ["river", "river", "river", "tidal"]
        )

    def test_a_merged_stretch_reports_every_survey_lake_code_name_and_area(self) -> None:
        """Review 4, F2-R4: adjacent lough segments of two survey lakes merge into one stretch; the report keeps both."""
        pieces = [
            segment("r1", [(2, 10), (10, 10)], "Main"),
            segment("r2", [(10, 10), (14, 10)], None, continua="L", lake="IE_A"),
            segment("r3", [(14, 10), (18, 10)], None, continua="L", lake="IE_B"),
            segment("r4", [(18, 10), (46, 10)], "Main"),
            TIDAL,
        ]

        def ring(c0: float, r0: float, c1: float, r1: float) -> list[tuple[float, float]]:
            return [CROP.latlon_at(c, r) for c, r in ((c0, r0), (c1, r0), (c1, r1), (c0, r1))]

        alpha = W.Outline("IE_A", "Lough Alpha", 2.0, ([ring(20.0, 20.0, 25.0, 22.0)],), "epa")
        beta = W.Outline("IE_B", "Lough Beta", 0.4, ([ring(30.0, 25.0, 35.0, 27.0)],), "epa")
        text = (
            '[[river]]\nid = "main"\nname = "Main"\ntier = 1\nsource = { epa_names = ["Main"] }\n'
            '\n[[lough]]\nname = "Lough Alpha"\nsource = "IE_A"\nmode = "added"\n'
        )
        grid = W.MapGrid(CROP, terrain_rows(), [[10.0] * 64 for _ in range(32)])
        surveys = W.Surveys(rivers=pieces, lakes=[alpha, beta])
        result = W.build_waters(W.parse_waters(text), surveys, grid, area_source=flat_areas(50.0))
        self.assertEqual(
            [s.id for s in result.network.stretches], ["main-01", "main-02", "main-03", "main-04"]
        )
        reason = result.network.lough_as_river["main-02"]
        self.assertIn("Lough Alpha (IE_A)", reason)
        self.assertIn(
            "its lake has an outline that is not in the list: Lough Beta (IE_B), 0.40 km2", reason
        )
        self.assertIn(reason, result.report)

    def test_the_built_file_holds_no_lough_stretch_that_rule_3_would_refuse(self) -> None:
        result = self.with_lakes("IE_X_1", True)
        terrain = W.Terrain(CROP, W.apply_plan(terrain_rows(), result.plan))
        widths = {s.id: (3.0, 4.0) for s in result.network.stretches}
        self.assertEqual(W.format_problems(W.parse_waters(""), result.network, widths, terrain), [])
        self.assertFalse(any(s.kind == "lough" for s in result.network.stretches))

    def test_the_same_lough_with_its_lake_in_the_terrain_builds_and_passes(self) -> None:
        result = self.build(lakes=[(c, 10) for c in range(11, 18)])
        self.assertEqual(
            [s.kind for s in result.network.stretches], ["river", "lough", "river", "tidal"]
        )
        grid_terrain = W.Terrain(
            CROP, W.apply_plan(terrain_rows(lakes=[(c, 10) for c in range(11, 18)]), result.plan)
        )
        self.assertEqual(
            W.format_problems(
                W.parse_waters(""),
                result.network,
                {s.id: (3.0, 4.0) for s in result.network.stretches},
                grid_terrain,
            ),
            [],
        )

    def test_the_midpoint_is_the_mean_of_two_ends_rounded_down(self) -> None:
        terrain = W.Terrain(CROP, terrain_rows(lakes=[(12, 10)]))
        self.assertTrue(
            W.lough_has_lake([centre(11, 10), centre(14, 10)], terrain)
        )  # (11.5 + 14.5) / 2 = 13.0: cell 13, not 12
        # a segment from cell 10 to cell 14: centres 10.5 and 14.5 have mean 12.5, which is cell 12
        self.assertTrue(W.lough_has_lake([centre(10, 10), centre(14, 10)], terrain))
        self.assertFalse(W.lough_has_lake([centre(2, 10), centre(8, 10)], terrain))

    def test_the_midpoint_follows_the_loaders_fixed_point_arithmetic_at_a_cell_boundary(
        self,
    ) -> None:
        """Review 2, F2-R2: the loader projects each written end to fixed point (flooring), takes the integer mean rounded down,
        and looks up that cell; the continuous midpoint of the same two points lies in the next cell east."""
        first, second = (55.55182, -10.75592), (55.55182, -10.55243)
        self.assertEqual(
            W.fixed_point(first), (735821835, 490848243)
        )  # ck_map::project, as the review computed it
        self.assertEqual(W.fixed_point(second), (736706548, 490848243))
        mid_x = (735821835 + 736706548) // 2
        self.assertEqual(mid_x // 32768 - CROP.origin[0], 32)  # the loader's cell
        continuous = CROP.cell_of(*first)[0] + CROP.cell_of(*second)[0]
        self.assertEqual(math.floor(continuous / 2), 33)  # the arithmetic the tool used before
        only_33 = W.Terrain(CROP, terrain_rows(lakes=[(33, 0)]))
        only_32 = W.Terrain(CROP, terrain_rows(lakes=[(32, 0)]))
        self.assertFalse(W.lough_has_lake([first, second], only_33))
        self.assertTrue(W.lough_has_lake([first, second], only_32))
        lough = W.Stretch(
            id="main-01", river="main", kind="lough", points=[first, second], ends="sea"
        )
        waters = W.parse_waters(
            '[[river]]\nid = "main"\nname = "Main"\ntier = 1\nsource = { epa_names = ["Main"] }\n'
        )
        network = W.Network([lough], ["main"])
        found = W.format_problems(waters, network, {"main-01": (3.0, 4.0)}, only_33)
        self.assertTrue(any("lough stretch but no segment midpoint" in m for m in found))

    def test_the_longest_supported_river_id_gives_valid_stretch_ids(self) -> None:
        identifier = "a" * 40
        text = f'[[river]]\nid = "{identifier}"\nname = "Long"\ntier = 1\nsource = {{ epa_names = ["Main"] }}\n'
        result = self.build(text=text)
        ids = [s.id for s in result.network.stretches]
        self.assertTrue(
            all(i.startswith(identifier + "-0") and len(i) == len(identifier) + 3 for i in ids)
        )
        with self.assertRaises(W.WatersError):
            W.parse_waters(text.replace("a" * 40, "a" * 41))
        waters = W.parse_waters(text)
        stretch = W.Stretch(
            id="b" * 48, river=identifier, kind="river", points=[centre(2, 10), centre(50, 10)]
        )
        terrain = W.Terrain(CROP, terrain_rows())
        ok = W.format_problems(
            waters, W.Network([stretch], [identifier]), {stretch.id: (3.0, 4.0)}, terrain
        )
        self.assertEqual(ok, [])  # 48 characters is the format's bound for a stretch id
        too_long = W.Stretch(id="b" * 49, river=identifier, kind="river", points=stretch.points)
        bad = W.format_problems(
            waters, W.Network([too_long], [identifier]), {too_long.id: (3.0, 4.0)}, terrain
        )
        self.assertTrue(any("id is not 1 to 48" in m for m in bad))

    def test_thinning_never_moves_every_midpoint_out_of_the_lake(self) -> None:
        pieces = [
            segment("r1", [(2, 10), (10, 10)], "Main"),
            segment("r2", [(10, 10), (14, 10), (18, 10)], None, continua="L", lake="IE_X_1"),
            segment("r3", [(18, 10), (46, 10)], "Main"),
        ]
        terrain = W.Terrain(CROP, terrain_rows(lakes=[(11, 10), (12, 10)]))
        network = W.build_network(
            pieces, [river("main", "Main")], terrain, W.Settings(simplify_m=8.0)
        )
        lough = next(s for s in network.stretches if s.kind == "lough")
        self.assertEqual(
            len(lough.points), 3
        )  # the collinear middle point stays: without it the midpoint leaves the lake
        self.assertTrue(W.lough_has_lake(lough.points, terrain))

    def test_a_width_above_ten_thousand_metres_is_refused_naming_the_stretch(self) -> None:
        text = (
            "[settings]\na = 10000\n\n"
            '[[river]]\nid = "main"\nname = "Main"\ntier = 1\nsource = { epa_names = ["Main"] }\n'
        )
        with self.assertRaises(W.WatersError) as raised:
            self.build(lakes=[(c, 10) for c in range(11, 18)], text=text, areas=50.0)
        self.assertIn("stretch main-01", str(raised.exception))
        self.assertIn("at most 10000 m", str(raised.exception))
        correction = (
            text
            + '\n[[correction]]\nid = "wide"\nreason = "r"\nconfidence = "low"\nriver = "main"\nwidth_m = 20000\n'
        )
        with self.assertRaises(W.WatersError):
            W.parse_waters(
                correction
            )  # a correction cannot ask for more than the format allows either

    def test_the_other_rules_each_refuse_with_the_river_and_stretch(self) -> None:
        terrain = W.Terrain(CROP, terrain_rows())
        good = [centre(2, 10), centre(20, 10)]

        def one(**changes: Dyn) -> Dyn:
            fields = {
                "id": "main-01",
                "river": "main",
                "kind": "river",
                "points": good,
                "ends": "sea",
            }
            fields.update(changes)
            return W.Stretch(**fields)

        waters = W.parse_waters(
            '[[river]]\nid = "main"\nname = "Main"\ntier = 1\nsource = { epa_names = ["Main"] }\n'
        )

        def problems(*stretches: Dyn, widths: tuple[float, float] = (3.0, 4.0)) -> list[str]:
            network = W.Network(list(stretches), ["main"])
            found: list[str] = W.format_problems(
                waters, network, {s.id: widths for s in stretches}, terrain
            )
            return found

        self.assertTrue(any("sea end is not in open sea" in m for m in problems(one())))
        lough = problems(one(kind="lough", points=[centre(2, 10), centre(50, 10)]))
        self.assertTrue(any("lough stretch but no segment midpoint" in m for m in lough))
        sea_end = [centre(2, 10), centre(50, 10)]
        self.assertEqual(problems(one(points=sea_end)), [])
        self.assertTrue(
            any(
                "main-01: width 0.0 m" in m
                for m in problems(one(points=sea_end), widths=(0.0, 4.0))
            )
        )
        self.assertTrue(
            any(
                "width 10001.0 m" in m for m in problems(one(points=sea_end), widths=(3.0, 10001.0))
            )
        )
        self.assertTrue(
            any(
                "two consecutive points" in m
                for m in problems(one(points=[sea_end[0], sea_end[0], sea_end[1]]))
            )
        )
        self.assertTrue(
            any("outside the crop" in m for m in problems(one(points=[(0.0, 0.0), sea_end[1]])))
        )
        self.assertTrue(
            any("fewer than two points" in m for m in problems(one(points=[sea_end[0]])))
        )
        self.assertTrue(
            any("not another stretch" in m for m in problems(one(points=sea_end, ends="nowhere")))
        )
        self.assertTrue(
            any(
                "not the first point of main-02" in m
                for m in problems(
                    one(points=sea_end, ends="main-02"),
                    one(id="main-02", points=[centre(3, 10), sea_end[1]]),
                )
            )
        )
        loop = problems(
            one(points=[centre(2, 10), centre(20, 10)], ends="main-02"),
            one(id="main-02", points=[centre(20, 10), centre(2, 10)], ends="main-01"),
        )
        self.assertTrue(any("in a circle" in m for m in loop))
        self.assertTrue(any("river main: it has no stretch" in m for m in problems()))
        self.assertTrue(any("id is not" in m for m in problems(one(id="Main_01", points=sea_end))))


if __name__ == "__main__":
    unittest.main()
