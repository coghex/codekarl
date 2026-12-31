use super::{
    Arc, BTreeMap, BTreeSet, CLEAR, CROP, MetalMap, MetalMapInput, ORIGIN, PreparedLocations,
    PreparedRiverNetwork, PreparedRivers, ViewSize, WorldPixel, fixture, fixture_pixel_inside_crop,
    fixture_rivers, float, input_with, map_at, readback_map, rect, reference_colour_with_locations,
    reference_colour_with_river_network, rules_of, signed, source, the_fixture,
};

// Off-screen: the production map pass and composition
// ---------------------------------------------------------------------------------------------

/// The map target equals the reference colour function byte for byte on every scenario of the fixture: steps coarser than a cell and
/// finer (the three octaves of sub-cell detail), views overlapping the crop's edge and lying wholly outside it, odd view sizes, the
/// coast, the lake, the shelf, the mountains with their caps and high ground. The last scenario is a view again after one far away: a
/// pan away and back, with identical bytes.
pub(crate) fn readback_map_full_rules() {
    let fixture = the_fixture();
    let input = input_with(1);
    let mut first_visit: Option<Vec<u8>> = None;
    for scenario in fixture::Fixture::scenarios() {
        let map = map_at(&input, scenario.step, scenario.top_left, scenario.view, 1);
        let drawn = readback_map(
            scenario.view[0] * 4,
            scenario.view[1] * 4,
            CLEAR,
            Some(&map),
            None,
        )
        .expect("the readback works");
        let target = drawn.target.expect("a map target");
        let expected = fixture.reference_image(scenario.step, scenario.top_left, scenario.view);
        let wrong = target
            .chunks_exact(4)
            .zip(expected.chunks_exact(4))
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
            "{}: the target differs from the reference at (x, y, got, want) {wrong:?}",
            scenario.name
        );
        assert_eq!(target, expected, "{}", scenario.name);
        if scenario.name.starts_with("half a cell") {
            first_visit = Some(target);
        } else if scenario.name.starts_with("back from far away") {
            assert_eq!(
                Some(target),
                first_visit,
                "away and back gives identical bytes"
            );
        }
    }
}

/// Prepared river pixels replace the reference byte-for-byte on two steps; the left view edge cuts a river line.
pub(crate) fn readback_map_rivers_overlay() {
    let fixture = the_fixture();
    let input = input_with(1);
    for (step, offset, view) in [(60, 2, [260, 180]), (36, 1, [52, 37])] {
        let corner = fixture::Fixture::crop_top_left(step);
        let top_left = [corner.x - offset, corner.y - offset];
        let rivers = fixture_rivers(step, top_left, view);
        assert!(!rivers.is_empty(), "step {step} has visible river pixels");
        let (mut sea, mut land, mut lake) = (false, false, false);
        for [x, y] in &rivers {
            let colour = fixture.reference(
                step,
                WorldPixel {
                    x: top_left[0] + signed(*x),
                    y: top_left[1] + signed(*y),
                },
            );
            sea |= colour == fixture.data.sea.0 || colour == fixture.data.shallow_sea.0;
            lake |= colour == fixture.data.lake.0;
            land |= colour != fixture.data.sea.0
                && colour != fixture.data.shallow_sea.0
                && colour != fixture.data.lake.0;
        }
        assert!(
            sea && land && lake,
            "rivers cross sea/coast/land and lake at step {step}"
        );
        assert!(
            rivers.iter().any(|pixel| pixel[0] == 0),
            "the view edge cuts a river"
        );
        let map = MetalMap::new_with_rivers(
            Arc::clone(&input),
            step,
            top_left,
            view,
            rect(0, 0, signed(view[0] * 4), signed(view[1] * 4)),
            source(0.0, 0.0, float(view[0]), float(view[1])),
            rivers.clone(),
        )
        .expect("a valid river map");
        let drawn = readback_map(view[0] * 4, view[1] * 4, CLEAR, Some(&map), None)
            .expect("the river readback works");
        let mut expected = fixture.reference_image(step, top_left, view);
        for [x, y] in rivers {
            let offset = usize::try_from((y * view[0] + x) * 4).expect("small fixture");
            expected[offset..offset + 4].copy_from_slice(&fixture.data.river.0);
        }
        assert_eq!(drawn.target.expect("a map target"), expected, "step {step}");
    }
}

/// The format-2 line, banks, locations and dark water use the existing two lists and match the reference at two zoom steps.
#[expect(
    clippy::too_many_lines,
    reason = "keep the real presenter readback and both format-2 reference comparisons together"
)]
pub(crate) fn readback_map_river_network_overlays() {
    let scenario = fixture::location_scenario();
    let loaded = &scenario.map;
    let network = loaded.river_network.as_ref().expect("fixture network");
    let mut prepared = PreparedRiverNetwork::new(&loaded.data, network);
    let mut location_cache = PreparedLocations::new(
        scenario.locations.clone(),
        scenario.location_kinds.clone(),
        loaded.data.crop,
    );
    let location_palette = scenario.location_kinds.overlay_palette();
    let mut rules = rules_of(the_fixture());
    rules.overlay_palette = location_palette
        .iter()
        .map(|colour| colour.0)
        .chain(std::iter::once(loaded.data.lake.0))
        .chain(loaded.data.terrains.iter().map(|terrain| terrain.solid.0))
        .collect();
    let crop = loaded.data.crop;
    let input = Arc::new(
        MetalMapInput::new(
            9,
            [crop.origin.x, crop.origin.y],
            [crop.width, crop.height],
            loaded.grid_a.pixels.iter().flatten().copied().collect(),
            loaded.grid_b.pixels.iter().flatten().copied().collect(),
            &rules,
        )
        .expect("format-2 palette fits the existing map input"),
    );

    for step in [15_u8, 53] {
        let origin = fixture::Fixture::crop_top_left(step);
        let top_left = [origin.x - 2, origin.y - 2];
        let view = [120, 72];
        let view_size = ViewSize {
            width: view[0],
            height: view[1],
        };
        let world_top = WorldPixel {
            x: top_left[0],
            y: top_left[1],
        };
        let mut location_pixels = location_cache
            .select_view(step, world_top, view_size)
            .expect("locations select for both steps")
            .into_iter()
            .map(|([x, y], index)| [x, y, u32::from(index)])
            .collect::<Vec<_>>();
        let parts = prepared
            .select_view(step, world_top, view_size)
            .expect("network tile cache remains selectable");
        // At step 15 the fixture has no dark water; exercise the line there and water at step 53.
        let overlaps = if step == 15 {
            assert!(parts.water.is_empty(), "far step has no dark water");
            vec![(true, &parts.line)]
        } else {
            assert!(!parts.water.is_empty(), "close step includes dark water");
            assert!(!parts.banks.is_empty(), "close step includes banks");
            vec![(false, &parts.water), (true, &parts.line)]
        };
        let mut added = Vec::<[u32; 3]>::new();
        for (abandoned, river_pixels) in overlaps {
            let mut found = None;
            'cells: for dy in 0..crop.height {
                for dx in 0..crop.width {
                    let mut location = scenario.locations[1].clone();
                    location.cell.x = crop.origin.x + i32::try_from(dx).expect("crop x");
                    location.cell.y = crop.origin.y + i32::try_from(dy).expect("crop y");
                    location.building_indices.clear();
                    location.abandoned = abandoned;
                    let pixels = PreparedLocations::new(
                        vec![location],
                        scenario.location_kinds.clone(),
                        crop,
                    )
                    .select_view(step, world_top, view_size)
                    .expect("marker selection");
                    if pixels.iter().any(|(xy, _)| {
                        let p = WorldPixel {
                            x: i32::try_from(xy[0]).expect("x"),
                            y: i32::try_from(xy[1]).expect("y"),
                        };
                        river_pixels.contains(&p)
                    }) && pixels
                        .iter()
                        .all(|(xy, _)| !added.iter().any(|v| v[..2] == xy[..]))
                    {
                        found = Some(pixels);
                        break 'cells;
                    }
                }
            }
            let pixels = found.expect("prepared marker footprint overlaps river");
            for (xy, index) in pixels {
                location_pixels.retain(|v| v[..2] != xy[..]);
                added.push([xy[0], xy[1], u32::from(index)]);
            }
        }
        location_pixels.extend(added);
        if step == 53 {
            let house_start = scenario.location_kinds.kinds.len() * 2
                + scenario.location_kinds.buildings.len() * 2;
            let mut house_pixels = None;
            'house_cells: for dy in 0..crop.height {
                for dx in 0..crop.width {
                    let mut town = scenario.locations[0].clone();
                    town.cell.x = crop.origin.x + i32::try_from(dx).expect("crop x");
                    town.cell.y = crop.origin.y + i32::try_from(dy).expect("crop y");
                    let pixels =
                        PreparedLocations::new(vec![town], scenario.location_kinds.clone(), crop)
                            .select_view(step, world_top, view_size)
                            .expect("house selection")
                            .into_iter()
                            .filter(|(_, index)| {
                                (house_start..house_start + 3).contains(&usize::from(*index))
                            })
                            .collect::<Vec<_>>();
                    if pixels.iter().any(|(xy, _)| {
                        let p = WorldPixel {
                            x: i32::try_from(xy[0]).expect("x"),
                            y: i32::try_from(xy[1]).expect("y"),
                        };
                        parts.water.contains(&p)
                            && !location_pixels.iter().any(|v| v[..2] == xy[..])
                    }) {
                        house_pixels = Some(pixels);
                        break 'house_cells;
                    }
                }
            }
            for (xy, index) in house_pixels.expect("prepared house overlaps water") {
                if !location_pixels.iter().any(|v| v[..2] == xy[..]) {
                    location_pixels.push([xy[0], xy[1], u32::from(index)]);
                }
            }
        }
        let grey = u32::try_from(
            scenario.location_kinds.kinds.len() * 2
                + scenario.location_kinds.buildings.len() * 2
                + 3,
        )
        .expect("grey palette index");
        let mut draw = prepared
            .select_map_view(
                step,
                world_top,
                view_size,
                &location_pixels,
                location_palette.len(),
            )
            .expect("network draw lists");
        draw.lift_markers(&location_pixels, &scenario.location_kinds);
        let halo_top_left = WorldPixel {
            x: world_top.x - 1,
            y: world_top.y - 1,
        };
        let halo_view = ViewSize {
            width: view_size.width + 2,
            height: view_size.height + 2,
        };
        let halo_draw = prepared
            .select_map_view(step, halo_top_left, halo_view, &[], location_palette.len())
            .expect("network reference includes a one-pixel halo");
        let halo_parts = prepared
            .select_view(step, halo_top_left, halo_view)
            .expect("water reference includes a one-pixel halo");
        let lines: BTreeSet<_> = halo_draw
            .rivers
            .iter()
            .map(|[x, y]| WorldPixel {
                x: halo_top_left.x + signed(*x),
                y: halo_top_left.y + signed(*y),
            })
            .collect();
        let waters: BTreeSet<_> = halo_parts
            .water
            .iter()
            .map(|pixel| WorldPixel {
                x: halo_top_left.x + pixel.x,
                y: halo_top_left.y + pixel.y,
            })
            .collect();
        let location_colours: BTreeMap<_, _> = location_pixels
            .iter()
            .map(|[x, y, index]| {
                (
                    WorldPixel {
                        x: top_left[0] + signed(*x),
                        y: top_left[1] + signed(*y),
                    },
                    location_palette[*index as usize],
                )
            })
            .collect();
        let map = MetalMap::new_with_overlays(
            Arc::clone(&input),
            step,
            top_left,
            view,
            rect(0, 0, signed(view[0] * 4), signed(view[1] * 4)),
            source(0.0, 0.0, float(view[0]), float(view[1])),
            draw.rivers,
            draw.indexed,
        )
        .expect("valid format-2 overlay lists");
        let drawn = readback_map(view[0] * 4, view[1] * 4, CLEAR, Some(&map), None)
            .expect("network readback works");
        let target = drawn.target.expect("map target");
        let expected: Vec<u8> = (0..view[1])
            .flat_map(|y| (0..view[0]).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let world = WorldPixel {
                    x: top_left[0] + signed(x),
                    y: top_left[1] + signed(y),
                };
                if let Some(&colour) = location_colours.get(&world) {
                    let index = location_pixels
                        .iter()
                        .find(|p| p[0] == x && p[1] == y)
                        .expect("location pixel")[2] as usize;
                    let count = scenario.location_kinds.kinds.len() * 2;
                    if index < count || (grey as usize..grey as usize + count).contains(&index) {
                        return colour.0;
                    }
                }
                reference_colour_with_river_network(
                    &loaded.data,
                    step,
                    world,
                    &lines,
                    &waters,
                    &location_colours,
                    None,
                )
                .expect("reference network pixel")
                .0
            })
            .collect();
        assert_eq!(target, expected, "format-2 network at step {step}");
    }
}

/// Palette-indexed locations are drawn between terrain and rivers, and an empty location list preserves the original image.
#[expect(
    clippy::too_many_lines,
    reason = "keep the two-step readback, pan control and empty-list control together"
)]
pub(crate) fn readback_map_location_overlays() {
    let fixture = the_fixture();
    let scenario = fixture::location_scenario();
    let palette = scenario
        .location_kinds
        .overlay_palette()
        .into_iter()
        .map(|colour| colour.0)
        .collect::<Vec<_>>();
    let mut prepared = PreparedLocations::new(
        scenario.locations.clone(),
        scenario.location_kinds.clone(),
        scenario.map.data.crop,
    );
    let mut rules = rules_of(fixture);
    rules.overlay_palette.clone_from(&palette);
    let input = Arc::new(
        MetalMapInput::new(
            2,
            ORIGIN,
            CROP,
            fixture.grid_a.clone().into(),
            fixture.grid_b.clone().into(),
            &rules,
        )
        .expect("location palette is carried by the map input"),
    );

    for (step, offset, view) in [(15, 1, [35, 25]), (46, 2, [99, 67])] {
        let crop_corner = fixture::Fixture::crop_top_left(step);
        let top_left = [crop_corner.x - offset, crop_corner.y - offset];
        let mut rivers = fixture_rivers(step, top_left, view)
            .into_iter()
            .filter(|pixel| fixture_pixel_inside_crop(step, top_left, *pixel))
            .collect::<Vec<_>>();
        let locations = prepared
            .select_view(
                step,
                WorldPixel {
                    x: top_left[0],
                    y: top_left[1],
                },
                ViewSize {
                    width: view[0],
                    height: view[1],
                },
            )
            .expect("fixture scenario step is supported")
            .into_iter()
            .map(|([x, y], index)| [x, y, u32::from(index)])
            .collect::<Vec<_>>();
        if step == 46 {
            let [x, y, _] = locations
                .iter()
                .find(|[_, _, index]| (6..9).contains(index))
                .copied()
                .expect("fixture scenario has a visible house pixel at step 46");
            let house = WorldPixel {
                x: top_left[0] + signed(x),
                y: top_left[1] + signed(y),
            };
            let mut crossing = PreparedRivers::new(vec![
                fixture::river_through_pixel(house, step)
                    .expect("fixture house river fits fixed-point coordinates"),
            ]);
            rivers.extend(
                crossing
                    .select_view(
                        step,
                        WorldPixel {
                            x: top_left[0],
                            y: top_left[1],
                        },
                        ViewSize {
                            width: view[0],
                            height: view[1],
                        },
                    )
                    .expect("fixture house river step is supported")
                    .into_iter()
                    .filter(|pixel| fixture_pixel_inside_crop(step, top_left, *pixel)),
            );
        }
        rivers.sort_unstable();
        rivers.dedup();
        let river_pixels = rivers
            .iter()
            .map(|[x, y]| WorldPixel {
                x: top_left[0] + signed(*x),
                y: top_left[1] + signed(*y),
            })
            .collect::<BTreeSet<_>>();
        let has_visible_location_colour = locations.iter().any(|[x, y, index]| {
            !river_pixels.contains(&WorldPixel {
                x: top_left[0] + signed(*x),
                y: top_left[1] + signed(*y),
            }) && *index < u32::try_from(palette.len()).expect("small palette")
        });
        let has_visible_palette_range = |range: std::ops::Range<u32>| {
            locations.iter().any(|[x, y, index]| {
                range.contains(index)
                    && !river_pixels.contains(&WorldPixel {
                        x: top_left[0] + signed(*x),
                        y: top_left[1] + signed(*y),
                    })
            })
        };
        let has_river_overlap = |range: std::ops::Range<u32>| {
            locations.iter().any(|[x, y, index]| {
                range.contains(index)
                    && river_pixels.contains(&WorldPixel {
                        x: top_left[0] + signed(*x),
                        y: top_left[1] + signed(*y),
                    })
            })
        };
        assert!(
            has_visible_location_colour,
            "prepared marker, house or building pixels remain visible off the river"
        );
        if step == 15 {
            assert!(
                has_visible_palette_range(0..4),
                "step 15 has a visible marker pixel"
            );
            assert!(
                has_river_overlap(0..4),
                "the river crosses a marker at step 15"
            );
        } else {
            assert!(
                has_visible_palette_range(4..6),
                "step 46 has a visible building pixel"
            );
            assert!(
                has_visible_palette_range(6..9),
                "step 46 has a visible house pixel"
            );
            assert!(
                has_river_overlap(6..9),
                "the river crosses a house at step 46"
            );
        }
        // A stable second capture pans away and back using the same selected pixels.
        let colour_by_pixel = locations
            .iter()
            .map(|[x, y, index]| {
                (
                    WorldPixel {
                        x: top_left[0] + signed(*x),
                        y: top_left[1] + signed(*y),
                    },
                    ck_map::Rgba8(
                        palette[usize::try_from(*index).expect("literal palette index fits")],
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let expected = (0..view[1])
            .flat_map(|y| (0..view[0]).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let world = WorldPixel {
                    x: top_left[0] + signed(x),
                    y: top_left[1] + signed(y),
                };
                reference_colour_with_locations(
                    &fixture.data,
                    step,
                    world,
                    &river_pixels,
                    &colour_by_pixel,
                )
                .expect("reference colour")
                .0
            })
            .collect::<Vec<_>>();
        let with_overlays = MetalMap::new_with_overlays(
            Arc::clone(&input),
            step,
            top_left,
            view,
            rect(0, 0, signed(view[0] * 4), signed(view[1] * 4)),
            source(0.0, 0.0, float(view[0]), float(view[1])),
            rivers.clone(),
            locations.clone(),
        )
        .expect("valid overlay map");
        let drawn = readback_map(view[0] * 4, view[1] * 4, CLEAR, Some(&with_overlays), None)
            .expect("the overlay readback works");
        let target = drawn.target.expect("map target");
        assert_eq!(target, expected, "location/rivers reference at step {step}");
        let fertility_map = MetalMap::new_with_overlays(
            Arc::clone(&input),
            step,
            top_left,
            view,
            rect(0, 0, signed(view[0] * 4), signed(view[1] * 4)),
            source(0.0, 0.0, float(view[0]), float(view[1])),
            rivers.clone(),
            locations.clone(),
        )
        .expect("valid overlay map")
        .with_fertility(1);
        let fertility_expected = (0..view[1])
            .flat_map(|y| (0..view[0]).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                ck_map::reference_colour_with_fertility(
                    &fixture.data,
                    step,
                    WorldPixel {
                        x: top_left[0] + signed(x),
                        y: top_left[1] + signed(y),
                    },
                    &river_pixels,
                    &colour_by_pixel,
                )
                .expect("fertility reference")
                .0
            })
            .collect::<Vec<_>>();
        assert_eq!(
            readback_map(view[0] * 4, view[1] * 4, CLEAR, Some(&fertility_map), None)
                .expect("fertility overlay readback")
                .target
                .expect("target"),
            fertility_expected
        );

        let far = MetalMap::new_with_rivers(
            Arc::clone(&input),
            step,
            [top_left[0] + 5_000, top_left[1] + 5_000],
            view,
            rect(0, 0, signed(view[0] * 4), signed(view[1] * 4)),
            source(0.0, 0.0, float(view[0]), float(view[1])),
            Vec::new(),
        )
        .expect("far-away pan is a valid camera");
        let _ = readback_map(view[0] * 4, view[1] * 4, CLEAR, Some(&far), None)
            .expect("the far-away pan readback works");
        let back = readback_map(view[0] * 4, view[1] * 4, CLEAR, Some(&with_overlays), None)
            .expect("the return pan readback works");
        assert_eq!(back.target.expect("returned map target"), target);
        let empty = MetalMap::new_with_overlays(
            Arc::clone(&input),
            step,
            top_left,
            view,
            rect(0, 0, signed(view[0] * 4), signed(view[1] * 4)),
            source(0.0, 0.0, float(view[0]), float(view[1])),
            rivers,
            Vec::new(),
        )
        .expect("empty locations accepted");
        let baseline = readback_map(view[0] * 4, view[1] * 4, CLEAR, Some(&empty), None)
            .expect("the empty control readback works");
        let expected_without_locations = (0..view[1])
            .flat_map(|y| (0..view[0]).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                reference_colour_with_locations(
                    &fixture.data,
                    step,
                    WorldPixel {
                        x: top_left[0] + signed(x),
                        y: top_left[1] + signed(y),
                    },
                    &river_pixels,
                    &BTreeMap::new(),
                )
                .expect("reference colour")
                .0
            })
            .collect::<Vec<_>>();
        assert_eq!(
            baseline.target.expect("baseline map target"),
            expected_without_locations,
            "no locations preserves the existing readback"
        );
    }
}
