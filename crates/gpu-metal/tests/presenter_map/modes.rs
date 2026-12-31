use super::{
    Arc, BOUND, BTreeSet, CLEAR, CROP, CleanupResult, MetalMap, MetalMapError, MetalMapInput,
    MetalQuadSlot, ModeInputs, ORIGIN, Probes, Rig, await_presented, bgra_at, end, fixture,
    hooks_with, input_with, map_at, publish, readback_map, rules_of, stockpile_value, the_fixture,
    yield_values,
};

// ---------------------------------------------------------------------------------------------
// The map modes (milestone 9, slice 8)
// ---------------------------------------------------------------------------------------------

/// The fixture's owner grid as the GPU takes it: RGBA8, R and G the high and low bytes of each cell's place, B zero, A 255.
fn owner_image(owners: &[u16]) -> Arc<[u8]> {
    owners
        .iter()
        .flat_map(|index| {
            let [high, low] = index.to_be_bytes();
            [high, low, 0, 255]
        })
        .collect::<Vec<u8>>()
        .into()
}

/// An input with the fixture's owner grid over its four places.
fn moded_input(generation: u64) -> Arc<MetalMapInput> {
    let fixture = the_fixture();
    Arc::new(
        MetalMapInput::new(
            generation,
            ORIGIN,
            CROP,
            fixture.grid_a.clone().into(),
            fixture.grid_b.clone().into(),
            &rules_of(fixture),
        )
        .expect("a valid input")
        .with_owners(
            owner_image(&fixture::mode_owners()),
            fixture::MODE_PLACE_COUNT,
        )
        .expect("a valid owner grid"),
    )
}

/// The map of `input` for `scenario`, showing `mode` (a revision and one value per place) when given.
fn moded_map(
    input: &Arc<MetalMapInput>,
    scenario: &fixture::Scenario,
    mode: Option<(u64, &[u16])>,
) -> MetalMap {
    let map = map_at(input, scenario.step, scenario.top_left, scenario.view, 1);
    match mode {
        Some((revision, values)) => map
            .with_mode(revision, values.to_vec().into())
            .expect("a table that fits the places"),
        None => map,
    }
}

/// The map target the reference gives under `values`.
fn moded_reference(scenario: &fixture::Scenario, values: &[u16]) -> Vec<u8> {
    let owners = fixture::mode_owners();
    the_fixture().reference_image_with_mode(
        scenario.step,
        scenario.top_left,
        scenario.view,
        &ModeInputs {
            owners: &owners,
            values,
        },
    )
}

fn drawn_target(scenario: &fixture::Scenario, map: &MetalMap) -> Vec<u8> {
    readback_map(
        scenario.view[0] * 4,
        scenario.view[1] * 4,
        CLEAR,
        Some(map),
        None,
    )
    .expect("the readback works")
    .target
    .expect("a map target")
}

/// The two views the mode cases draw: one and a half cells per map pixel (the coarse zoom) and a tenth of a cell (the fine zoom, all
/// three octaves of sub-cell detail over the blend).
fn mode_scenarios() -> Vec<fixture::Scenario> {
    fixture::Fixture::scenarios()
        .into_iter()
        .filter(|scenario| {
            matches!(
                scenario.name,
                "one and a half cells per pixel" | "a tenth of a cell, inside"
            )
        })
        .collect()
}

/// In each mode, at two zoom steps, the map target equals the reference byte for byte; after a revision of the values (a new table) it
/// equals the reference for the new values, and differs from the old; and with the mode off it equals the plain map the earlier
/// slices drew. The stockpile table comes from stored volumes against capacities (the fourth place has none, so it is uncoloured), the
/// yield table from projected yields relative to each other.
pub(crate) fn readback_map_modes() {
    let input = moded_input(1);
    let stockpile = vec![
        stockpile_value(0, 1000),
        stockpile_value(500, 1000),
        stockpile_value(900, 900),
        stockpile_value(5, 0),
    ];
    assert_eq!(stockpile, [0, 500, 1000, 0xFFFF]);
    let yields = yield_values(&[Some(40), Some(100), Some(70), None]);
    assert_eq!(yields, [0, 1000, 500, 0xFFFF]);
    let revised = fixture::mode_values(1);
    let scenarios = mode_scenarios();
    assert_eq!(scenarios.len(), 2, "two zoom steps");
    for scenario in &scenarios {
        let plain = the_fixture().reference_image(scenario.step, scenario.top_left, scenario.view);
        let mut seen = Vec::new();
        for (name, revision, values) in [
            ("stockpile", 1, &stockpile),
            ("yield", 2, &yields),
            ("a revision", 3, &revised),
        ] {
            let map = moded_map(&input, scenario, Some((revision, values)));
            let got = drawn_target(scenario, &map);
            let want = moded_reference(scenario, values);
            let wrong = got
                .chunks_exact(4)
                .zip(want.chunks_exact(4))
                .enumerate()
                .filter(|(_, (got, want))| got != want)
                .map(|(index, (got, want))| {
                    (
                        index % scenario.view[0] as usize,
                        index / scenario.view[0] as usize,
                        got,
                        want,
                    )
                })
                .take(5)
                .collect::<Vec<_>>();
            assert!(
                wrong.is_empty(),
                "{} / {name}: differs from the reference at (x, y, got, want) {wrong:?}",
                scenario.name
            );
            assert_ne!(
                got, plain,
                "{} / {name}: the mode changed the map",
                scenario.name
            );
            seen.push(got);
        }
        assert!(
            seen[0] != seen[1] && seen[1] != seen[2] && seen[0] != seen[2],
            "{}: each table draws its own image",
            scenario.name
        );
        // Off: the same input and view, no mode, is the plain map.
        let map = moded_map(&input, scenario, None);
        assert_eq!(
            drawn_target(scenario, &map),
            plain,
            "{}: off",
            scenario.name
        );
    }
}

/// An input with an owner grid and no mode, and an input with no owner grid, draw the plain map; a table that is not one value per
/// place never reaches the presenter.
pub(crate) fn readback_map_mode_refusals() {
    let scenario = mode_scenarios().remove(0);
    let plain = the_fixture().reference_image(scenario.step, scenario.top_left, scenario.view);
    for input in [moded_input(1), input_with(2)] {
        let map = moded_map(&input, &scenario, None);
        assert_eq!(drawn_target(&scenario, &map), plain);
    }
    let input = moded_input(3);
    for length in [0, 1, 3, 5] {
        let map = map_at(&input, scenario.step, scenario.top_left, scenario.view, 1);
        assert_eq!(
            map.with_mode(1, vec![0; length].into())
                .expect_err("refused"),
            MetalMapError::ModeTable {
                expected: fixture::MODE_PLACE_COUNT,
                actual: length
            }
        );
    }
    let no_owners = input_with(4);
    let map = map_at(
        &no_owners,
        scenario.step,
        scenario.top_left,
        scenario.view,
        1,
    );
    assert_eq!(
        map.with_mode(1, vec![0; 4].into()).expect_err("refused"),
        MetalMapError::ModeTable {
            expected: 0,
            actual: 4
        }
    );
    let fixture = the_fixture();
    let short: Arc<[u8]> = vec![255; 8].into();
    assert_eq!(
        MetalMapInput::new(
            1,
            ORIGIN,
            CROP,
            fixture.grid_a.clone().into(),
            fixture.grid_b.clone().into(),
            &rules_of(fixture),
        )
        .expect("valid")
        .with_owners(short, 4)
        .expect_err("refused"),
        MetalMapError::OwnerGridLength {
            expected: 24 * 16 * 4,
            actual: 8
        }
    );
}

/// A map with no places has an empty mode table, and a frame that shows it is the plain map: nothing is owned, so nothing is read.
pub(crate) fn readback_map_mode_with_no_places() {
    let fixture = the_fixture();
    let input = Arc::new(
        MetalMapInput::new(
            1,
            ORIGIN,
            CROP,
            fixture.grid_a.clone().into(),
            fixture.grid_b.clone().into(),
            &rules_of(fixture),
        )
        .expect("a valid input")
        .with_owners(owner_image(&vec![0xFFFF; 24 * 16]), 0)
        .expect("an owner grid of no places"),
    );
    for scenario in &mode_scenarios() {
        let plain = the_fixture().reference_image(scenario.step, scenario.top_left, scenario.view);
        let map = moded_map(&input, scenario, Some((1, &[])));
        assert_eq!(drawn_target(scenario, &map), plain, "{}", scenario.name);
    }
}

/// What one frame of the live presenter shows.
#[derive(Clone, Copy)]
enum Shown<'a> {
    /// A value table (one value per place), of the frame's revision.
    Values(&'a [u16]),
    /// The elevation mode, of the frame's revision: it has no table.
    Elevation,
    /// No mode: the plain map.
    Off,
}

/// Through a live presenter, which keeps its resident input across frames: a mode's table is replaced by each new revision (the old one
/// retired under the proof of its last command buffer), turning the mode off draws the plain map, and turning it on again draws the
/// table of its own revision. The elevation mode, which has no table, goes between them: values, then elevation, then off, then
/// elevation, then values again (the resident table still usable), and each captured frame is compared, pixel for pixel, with the
/// reference for what is then showing; the input is uploaded once and the target made once.
pub(crate) fn map_modes_replace_the_resident_table_and_off_draws_the_plain_map() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let slot = MetalQuadSlot::new();
    let corner20 = fixture::Fixture::crop_top_left(20);
    let scenario = fixture::Scenario {
        name: "retained",
        step: 20,
        top_left: [corner20.x - 2, corner20.y - 2],
        view: [16, 12],
    };
    let input = moded_input(1);
    let first = fixture::mode_values(0);
    let second = fixture::mode_values(1);
    // What each frame shows. Its revision is its position in the sequence, so that every frame is newer than the one before.
    let frames = [
        Shown::Values(&first),
        Shown::Values(&second),
        Shown::Elevation,
        Shown::Off,
        Shown::Elevation,
        Shown::Values(&first),
        Shown::Off,
        Shown::Values(&second),
    ];
    let plain = the_fixture().reference_image(scenario.step, scenario.top_left, scenario.view);
    let elevation = the_fixture().reference_image_with_elevation(
        scenario.step,
        scenario.top_left,
        scenario.view,
    );
    let expected_for = |shown: Shown| match shown {
        Shown::Values(values) => moded_reference(&scenario, values),
        Shown::Elevation => elevation.clone(),
        Shown::Off => plain.clone(),
    };
    let map_for = |index: usize, shown: Shown| {
        let revision = u64::try_from(index + 1).expect("small");
        match shown {
            Shown::Values(values) => moded_map(&input, &scenario, Some((revision, values))),
            Shown::Elevation => moded_map(&input, &scenario, None).with_elevation(revision),
            Shown::Off => moded_map(&input, &scenario, None),
        }
    };
    // The first map is published before the presenter starts, so that the first frame the presenter draws and captures is the one with
    // the map (as `map_in_the_first_frame`), never a frame before any publication.
    publish(&slot, 1, map_for(0, frames[0]));
    let mut presenter = probes.start_ok(&rig, hooks_with(&probes, &slot));
    let observer = &probes.observer;
    for (index, shown) in frames.iter().enumerate() {
        let expected = expected_for(*shown);
        let generation = u64::try_from(index + 1).expect("small");
        // A capture arrives once its command buffer completed: the frame of this generation is the next one after those so far.
        let captured_before = if index == 0 { 0 } else { observer.captures() };
        if index > 0 {
            publish(&slot, generation, map_for(index, *shown));
        }
        assert!(
            rig.pump_until(BOUND, || presenter.drawn_generation() == Some(generation)
                && observer.captures() > captured_before),
            "frame {index} is drawn and captured"
        );
        let captured = observer.captured_frame().expect("a captured frame");
        for py in 0..48 {
            for px in 0..64 {
                let offset = usize::try_from(((py / 4) * 16 + px / 4) * 4).expect("small");
                assert_eq!(
                    bgra_at(&captured.pixels, captured.width, px, py),
                    [
                        expected[offset],
                        expected[offset + 1],
                        expected[offset + 2],
                        expected[offset + 3]
                    ],
                    "frame {index}: drawable pixel ({px}, {py})"
                );
            }
        }
    }
    // The frames differ where they should: the two tables, the elevation and the plain map are four different images, so a frame that
    // kept showing its predecessor would fail above.
    let images = [
        expected_for(frames[0]),
        expected_for(frames[1]),
        elevation.clone(),
        plain.clone(),
    ];
    for (a, left) in images.iter().enumerate() {
        for (b, right) in images.iter().enumerate().skip(a + 1) {
            assert_ne!(left, right, "images {a} and {b} differ");
        }
    }
    assert_eq!(
        observer.map_grids_created(),
        1,
        "the input is uploaded once"
    );
    assert_eq!(
        observer.map_targets_created(),
        1,
        "and the target made once"
    );
    await_presented(&mut rig, observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// The look's patterns (the blue-noise tile and the hillside dither) are pinned to the world pixel: after a camera pan, every world pixel
/// that both views show has the same colour, at two zoom steps (the fertility ramp, the slopes of both signs and the glacier patch all
/// show), and each view equals the reference.
pub(crate) fn readback_map_patterns_stay_pinned_to_the_world_after_a_pan() {
    let fixture = the_fixture();
    let input = input_with(1);
    for (step, shift) in [(36_u8, [13_usize, 7_usize]), (60, [37, 21])] {
        let corner = fixture::Fixture::crop_top_left(step);
        let view = [96_u32, 72_u32];
        let first_top_left = [corner.x - 2, corner.y - 2];
        let second_top_left = [
            first_top_left[0] + i32::try_from(shift[0]).expect("small"),
            first_top_left[1] + i32::try_from(shift[1]).expect("small"),
        ];
        let draw = |top_left: [i32; 2]| {
            let map = map_at(&input, step, top_left, view, 1);
            readback_map(view[0] * 4, view[1] * 4, CLEAR, Some(&map), None)
                .expect("the readback works")
                .target
                .expect("a map target")
        };
        let (first, second) = (draw(first_top_left), draw(second_top_left));
        assert_eq!(
            first,
            fixture.reference_image(step, first_top_left, view),
            "step {step}, first view"
        );
        assert_eq!(
            second,
            fixture.reference_image(step, second_top_left, view),
            "step {step}, second view"
        );
        let (width, height) = (view[0] as usize, view[1] as usize);
        let mut compared = 0;
        for y in 0..height - shift[1] {
            for x in 0..width - shift[0] {
                let (fx, fy) = (x + shift[0], y + shift[1]);
                assert_eq!(
                    first[(fy * width + fx) * 4..(fy * width + fx) * 4 + 4],
                    second[(y * width + x) * 4..(y * width + x) * 4 + 4],
                    "step {step}: world pixel ({}, {}) differs between the two views",
                    first_top_left[0] + i32::try_from(fx).expect("small"),
                    first_top_left[1] + i32::try_from(fy).expect("small"),
                );
                compared += 1;
            }
        }
        assert!(compared > 1000, "the views overlap widely");
        // The two views are not one image shifted by a whole tile: the pattern is a property of the world, not of the view.
        assert_ne!(first, second);
    }
}

/// The elevation mode (milestone 9, slice 10b): at two zoom steps the map target equals the reference byte for byte, on an input with
/// the owner grid and on one without (the mode reads the map's own elevations); the mode, a value table and off follow one another on
/// the same input, each drawing its own reference; and the elevation draws the greys of many heights, over land only.
pub(crate) fn readback_map_elevation_mode() {
    let with_owners = moded_input(1);
    let without = input_with(2);
    let stockpile = vec![stockpile_value(0, 1000), 500, 1000, 0xFFFF];
    for scenario in &mode_scenarios() {
        let plain = the_fixture().reference_image(scenario.step, scenario.top_left, scenario.view);
        let want = the_fixture().reference_image_with_elevation(
            scenario.step,
            scenario.top_left,
            scenario.view,
        );
        assert_ne!(want, plain, "{}: the mode changes the map", scenario.name);
        let greys: BTreeSet<u8> = want
            .chunks_exact(4)
            .filter(|pixel| pixel[0] == pixel[1] && pixel[1] == pixel[2])
            .map(|pixel| pixel[0])
            .collect();
        assert!(
            greys.len() >= 8,
            "{}: the fixture's heights draw many greys, saw {greys:?}",
            scenario.name
        );
        for (name, input) in [("with an owner grid", &with_owners), ("without", &without)] {
            let got = drawn_target(
                scenario,
                &moded_map(input, scenario, None).with_elevation(1),
            );
            let wrong = got
                .chunks_exact(4)
                .zip(want.chunks_exact(4))
                .enumerate()
                .filter(|(_, (got, want))| got != want)
                .map(|(index, (got, want))| {
                    (
                        index % scenario.view[0] as usize,
                        index / scenario.view[0] as usize,
                        got,
                        want,
                    )
                })
                .take(5)
                .collect::<Vec<_>>();
            assert!(
                wrong.is_empty(),
                "{} / {name}: differs from the reference at (x, y, got, want) {wrong:?}",
                scenario.name
            );
        }
        // One input through the modes in turn: a value table, the elevation, off, the elevation again, the table again.
        let draw = |map: MetalMap| drawn_target(scenario, &map);
        let table = moded_reference(scenario, &stockpile);
        assert_eq!(
            draw(moded_map(&with_owners, scenario, Some((10, &stockpile)))),
            table
        );
        assert_eq!(
            draw(moded_map(&with_owners, scenario, None).with_elevation(11)),
            want
        );
        assert_eq!(draw(moded_map(&with_owners, scenario, None)), plain);
        assert_eq!(
            draw(moded_map(&with_owners, scenario, None).with_elevation(12)),
            want
        );
        assert_eq!(
            draw(moded_map(&with_owners, scenario, Some((13, &stockpile)))),
            table
        );
    }
}

pub(super) fn readback_map_fertility_mode() {
    let with_owners = moded_input(1);
    let without = input_with(2);
    for scenario in &mode_scenarios() {
        let want = the_fixture().reference_image_with_fertility(
            scenario.step,
            scenario.top_left,
            scenario.view,
        );
        assert_ne!(
            want,
            the_fixture().reference_image(scenario.step, scenario.top_left, scenario.view)
        );
        for input in [&with_owners, &without] {
            assert_eq!(
                drawn_target(
                    scenario,
                    &moded_map(input, scenario, None).with_fertility(1)
                ),
                want
            );
        }
    }
}
