//! Level selection and placement cases, fallback and noble ordering.

use super::*;

#[test]
fn a_method_must_serve_food_fuel_or_materials() {
    let mut rules = farm_of(vec![farming("farming")], 0);
    rules.validate("fixture").unwrap();
    rules.buildings[0].methods[0].serves = "ghost".to_owned();
    let error = rules.validate("fixture/economy.toml").unwrap_err();
    assert_eq!(error.entry, "buildings[0].methods.farming.serves");
    assert_eq!(error.problem, "must be `food`, `fuel` or `materials`");
}

// ---------------------------------------------------------------- the worked cases

#[test]
fn case_a_fuel_and_food_share_the_levels_by_need() {
    let rules = farm_of(vec![farming("farming"), wood()], 4);
    let place = Place::new(50);
    assert_eq!(place.sequence(&rules, "farm", 10), "FWFFWFFWFF");
    assert_eq!(
        place.sequence(&rules, "farm", 40),
        "FWFFWFFWFF".to_owned() + "FWFFWFFFWF" + "FWFFFWFFWF" + "FFWFFWFFFW"
    );
    let (counts, demand) = place_levels(
        &rules,
        &peasants(&rules, 50),
        land(AMPLE, AMPLE),
        &[("farm", 40)],
    );
    assert_eq!(counts, [[28, 12]]);
    // Seven farming levels meet both needs; the eighth level goes to fuel.
    let (_, demand_ten) = place_levels(
        &rules,
        &peasants(&rules, 50),
        land(AMPLE, AMPLE),
        &[("farm", 10)],
    );
    assert_eq!(demand_ten.provided_goods()[units(&rules, "oats")], 6300);
    assert_eq!(demand_ten.provided_goods()[units(&rules, "beef")], 730);
    assert_eq!(demand_ten.provided_goods()[units(&rules, "hardwood")], 300);
    assert_eq!(demand.provided_goods()[units(&rules, "hardwood")], 1200);
    // Forty levels: 28 farming make 25,200 oats and 2,800 beef, 12 wood 120 more beef and 1,200 hardwood.
    assert_eq!(supply(&rules, &demand), [25_200, 0, 2920, 0, 1200, 0]);
    assert_eq!(supply(&rules, &demand_ten), [6300, 0, 730, 0, 300, 0]);
}

#[test]
fn case_a_wood_and_turf_share_the_fuel_levels_and_a_place_without_wood_room_cuts_turf() {
    // The wood focus is a sea method here and turf cutting a land one, so the sea cells decide
    // whether wood has room: this base has no forest or bog resource.
    let rules = farm_of(vec![farming("farming"), wood(), turf()], 4);
    let with_wood = Place::new(50);
    assert_eq!(with_wood.sequence(&rules, "farm", 10), "FWFFTFFWFF");
    let without_wood = Place {
        land: land(AMPLE, 0),
        ..with_wood
    };
    assert_eq!(without_wood.sequence(&rules, "farm", 10), "FTFFTFFTFF");
    // Seven farming levels, and fuel from two wood and one turf, or from three turf where wood has no room.
    for (sea, expected) in [
        (AMPLE, [6300, 0, 730, 0, 200, 100]),
        (0, [6300, 0, 730, 0, 0, 300]),
    ] {
        let (_, demand) = place_levels(
            &rules,
            &peasants(&rules, 50),
            land(AMPLE, sea),
            &[("farm", 10)],
        );
        assert_eq!(supply(&rules, &demand), expected, "sea cells {sea}");
    }
}

#[test]
fn case_b_farming_and_fishing_take_turns_then_the_orders_decide() {
    let rules = farm_of(vec![farming("farming"), fishing()], 0);
    let place = Place::new(50);
    assert_eq!(place.sequence(&rules, "farm", 12), "FFFFFSFFFFSF");
    let (counts, _) = place_levels(
        &rules,
        &peasants(&rules, 50),
        land(AMPLE, AMPLE),
        &[("farm", 12)],
    );
    assert_eq!(counts, [[10, 2]]);
    // Ten farming levels make 9,000 oats and 1,000 beef, two fishing levels 1,600 fish.
    let (_, demand) = place_levels(
        &rules,
        &peasants(&rules, 50),
        land(AMPLE, AMPLE),
        &[("farm", 12)],
    );
    assert_eq!(supply(&rules, &demand), [9000, 1600, 1000, 0, 0, 0]);
}

#[test]
fn case_c_no_fuel_need_means_no_fuel_level_and_a_by_product_is_not_a_reason() {
    let rules = farm_of(vec![farming("farming"), wood()], 0);
    let place = Place {
        land: land(2, AMPLE),
        ..Place::new(50)
    };
    // The wood focus has room and would make beef, and beef may be wanted: it is not taken.
    assert_eq!(place.sequence(&rules, "farm", 4), "FFxx");
    let report = Place {
        farm: 4,
        ..place.clone()
    }
    .start(&rules)
    .1;
    // The wood focus has room, so the cut is for want of a method that serves food or a need, not for want of land or sea.
    assert!(
        report.iter().any(|line| line.ends_with(
            "cut levels 4 -> 2 (a method has room, but none serves food or an unmet need)"
        )),
        "{report:?}"
    );
    let (_, demand) = place_levels(&rules, &peasants(&rules, 50), place.land, &[("farm", 4)]);
    assert_eq!(supply(&rules, &demand), [1800, 0, 200, 0, 0, 0]);
}

#[test]
fn a_cut_for_want_of_land_and_sea_is_reported_as_that() {
    // Farming is the only method and its field room is two levels: the two cut levels have no room, whatever they serve.
    let rules = farm_of(vec![farming("farming")], 0);
    let place = Place {
        land: land(2, 0),
        farm: 4,
        ..Place::new(50)
    };
    let (state, report) = place.start(&rules);
    let farm = state.places[0]
        .buildings
        .iter()
        .find(|building| building.kind == "farm")
        .unwrap();
    assert_eq!(farm.units, 10);
    assert_eq!(
        building_footprint(&rules, std::slice::from_ref(farm)).unwrap(),
        4000
    );
    assert!(
        report
            .iter()
            .any(|line| line.ends_with("cut levels 4 -> 2 (no method has enough land or sea)")),
        "{report:?}"
    );
}

#[test]
fn case_d_the_count_of_what_is_provided_carries_from_building_to_building() {
    let rules = rules_with(
        vec![
            monastery_of(vec![farming("monastic")]),
            building("farm", vec![farming("farming"), wood()]),
        ],
        4,
    );
    let place = Place {
        monastery: 2,
        ..Place::new(50)
    };
    assert_eq!(place.sequence(&rules, "monastery", 2), "MM");
    assert_eq!(place.sequence(&rules, "farm", 8), "WFWFFWFF");
    // Seven farming levels, two of them the monastery', make 6,300 oats; the three wood levels add 30 beef to their 700.
    let (_, demand) = place_levels(
        &rules,
        &peasants(&rules, 50),
        land(AMPLE, AMPLE),
        &[("monastery", 2), ("farm", 8)],
    );
    assert_eq!(supply(&rules, &demand), [6300, 0, 730, 0, 300, 0]);
}

#[test]
fn case_e_where_no_people_are_counted_the_fallback_fills_the_levels() {
    let rules = farm_of(vec![farming("farming"), fishing()], 4);
    let place = Place {
        land: land(2, AMPLE),
        ..Place::new(0)
    };
    // Nobody lives there to work a level (CK-815).
    assert_eq!(place.sequence(&rules, "farm", 3), "xxx");
    let (_, demand) = place_levels(&rules, &[], land(2, AMPLE), &[("farm", 3)]);
    assert_eq!(supply(&rules, &demand), [1800, 800, 200, 0, 0, 0]);
}

#[test]
fn deposit_only_opening_does_not_fill_a_farm_with_material_methods() {
    let mut clay = method("clay_digging", "clay", "materials", &[("oats", 900)]);
    clay.cells_per_level = Some(2);
    let rules = farm_of(vec![clay], 4);
    let mut deposits = land(0, 0);
    deposits.material_pm.insert("clay".into(), 4000);
    let (counts, _) = place_levels(&rules, &peasants(&rules, 50), deposits, &[("farm", 1)]);
    assert_eq!(counts, vec![vec![0]]);
}

#[test]
fn case_f_a_noble_seat_counts_only_its_authored_pops_and_sizes_its_household_from_placed_levels() {
    let rules = rules_with(
        vec![
            building("demesne", vec![farming("demesne_farming")]),
            building("farm", vec![farming("farming")]),
        ],
        4,
    );
    let place = Place {
        land: land(5, AMPLE),
        demesne: 2,
        ..Place::new(50)
    };
    // The place's needs and orders are those of the fifty peasants alone.
    let demand = StartDemand::new(&rules, &peasants(&rules, 50)).unwrap();
    assert_eq!(
        (demand.food_need(), demand.fuel_need()),
        (43_800_000, 73_000)
    );
    assert_eq!(place.sequence(&rules, "demesne", 2), "DD");
    assert_eq!(place.sequence(&rules, "farm", 4), "FFFx");
    // Five farming levels in all, the demesne's two among them.
    let (_, demand) = place_levels(
        &rules,
        &peasants(&rules, 50),
        land(5, AMPLE),
        &[("demesne", 2), ("farm", 4)],
    );
    assert_eq!(supply(&rules, &demand), [4500, 0, 500, 0, 0, 0]);
    let household = |place: &Place| {
        let (state, _) = place.start(&rules);
        let pops = &state.places[0].pops;
        let demesne = state.places[0]
            .buildings
            .iter()
            .find(|item| item.kind == "demesne")
            .unwrap()
            .levels;
        let labourers = pops
            .iter()
            .filter(|pop| pop.kind == "labourer")
            .map(|pop| pop.workers + pop.dependents)
            .sum::<u64>();
        (demesne, labourers)
    };
    let whole = Place {
        farm: 4,
        ..place.clone()
    };
    let (levels, labourers) = household(&whole);
    assert_eq!(levels, 2);
    assert_eq!(labourers, labourer_household_heads(&rules, 20).unwrap());
    // With field room for one demesne level it is sized from one.
    let narrow = Place {
        land: land(1, AMPLE),
        farm: 4,
        ..place
    };
    let (levels, labourers) = household(&narrow);
    assert_eq!(levels, 1);
    assert_eq!(labourers, labourer_household_heads(&rules, 10).unwrap());
}

#[test]
fn case_g_the_method_that_fills_more_of_what_is_ordered_wins_whatever_its_order_or_size() {
    let monastery = |fish: u64| {
        monastery_of(vec![method(
            "pre",
            "sea",
            "food",
            &[("oats", 3700), ("beef", 800), ("white_fish", fish)],
        )])
    };
    for (fish, winner, provided) in [
        (650, "farming", [4600_u128, 650, 900]),
        (500, "fishing", [3700, 1300, 800]),
    ] {
        let rules = rules_with(
            vec![
                monastery(fish),
                building("farm", vec![fishing(), farming("farming")]),
            ],
            0,
        );
        let pops = peasants(&rules, 50);
        let (counts, demand) = place_levels(
            &rules,
            &pops,
            land(AMPLE, AMPLE),
            &[("monastery", 1), ("farm", 1)],
        );
        // The monastery feeds everyone (5,150 or 4,500 units of food, in hundredths 365 each).
        let level = if winner == "fishing" { [1, 0] } else { [0, 1] };
        assert_eq!(counts, [vec![1], level.to_vec()], "{winner}");
        let place = Place {
            monastery: 1,
            ..Place::new(50)
        };
        assert_eq!(
            place.sequence(&rules, "farm", 1),
            letter(winner).to_string(),
            "{winner}"
        );
        let got =
            ["oats", "white_fish", "beef"].map(|id| demand.provided_goods()[units(&rules, id)]);
        assert_eq!(got, provided, "{winner}: oats, fish and beef provided");
    }
}

#[test]
fn case_h_a_comfort_order_can_decide_the_last_levels() {
    let mut rules = rules_with(
        vec![monastery_of(vec![
            method(
                "monastic",
                "usable_land",
                "food",
                &[("oats", 900), ("beef", 100), ("ale", 50)],
            ),
            fishing(),
        ])],
        0,
    );
    // The fifty people expect niceties at 100‰, ale is the whole of them, and a unit of ale is
    // worth 365 hundredths of niceties: a yearly order of 500 ale.
    with_ale_order(&mut rules, 100);
    let place = Place {
        monastery: 12,
        ..Place::new(50)
    };
    // Ten farming levels fill the order of ale, so the twelfth level fishes; without the order the
    // eleventh does, as either method gives the little food still lacking.
    assert_eq!(place.sequence(&rules, "monastery", 12), "MMMMMSMMMMMS");
    let (_, demand) = place_levels(
        &rules,
        &peasants(&rules, 50),
        land(AMPLE, AMPLE),
        &[("monastery", 12)],
    );
    assert_eq!(supply(&rules, &demand), [9000, 1600, 1000, 500, 0, 0]);
    // With nobody ordering ale the same monastery fishes before its last level.
    with_ale_order(&mut rules, 0);
    assert_eq!(place.sequence(&rules, "monastery", 12), "MMMMMSMMMMSM");
    // The totals end the same; one level sooner the two monasteries differ.
    let (_, demand) = place_levels(
        &rules,
        &peasants(&rules, 50),
        land(AMPLE, AMPLE),
        &[("monastery", 11)],
    );
    assert_eq!(supply(&rules, &demand), [8100, 1600, 900, 450, 0, 0]);
}

#[test]
fn case_i_a_raise_that_placed_a_level_carries_to_the_next_building() {
    let rules = rules_with(
        vec![
            monastery_of(vec![fishing()]),
            building("farm", vec![fishing(), farming("farming")]),
        ],
        0,
    );
    let place = Place {
        monastery: 8,
        ..Place::new(50)
    };
    assert_eq!(place.sequence(&rules, "monastery", 8), "SSSSSSSS");
    // The farm starts from the raised need, with 56,064,000 of 87,600,000 kcal provided.
    // Three farming levels leave little lacking, which either method gives, so the fourth fishes. Without
    // the raise all five would be farming, for the oats and beef ordered.
    assert_eq!(place.sequence(&rules, "farm", 5), "FFFSF");
    let (_, demand) = place_levels(
        &rules,
        &peasants(&rules, 50),
        land(AMPLE, AMPLE),
        &[("monastery", 8)],
    );
    assert_eq!(demand.provided_need(), (56_064_000, 0));
    assert_eq!(demand.target_need(), (87_600_000, 0));
    // Nine fishing levels (eight the monastery's, one the farm's) and four farming levels in all.
    let (_, demand) = place_levels(
        &rules,
        &peasants(&rules, 50),
        land(AMPLE, AMPLE),
        &[("monastery", 8), ("farm", 5)],
    );
    assert_eq!(supply(&rules, &demand), [3600, 7200, 400, 0, 0, 0]);
}

#[test]
fn case_j_a_raise_that_ends_in_a_cut_is_undone_so_the_next_building_is_not_overfed() {
    let rules = rules_with(
        vec![
            monastery_of(vec![wood()]),
            building("farm", vec![fishing(), farming("farming")]),
        ],
        1,
    );
    let place = Place {
        monastery: 5,
        ..Place::new(25)
    };
    // The first level meets the fuel need (9,125) four times over; the rest are cut.
    assert_eq!(place.sequence(&rules, "monastery", 5), "Wxxxx");
    // Three levels feed the twenty-five: two of farming, which gives more, and one of fishing, as either
    // gives the little still lacking. The oats order takes the fourth and a year's raise the fifth. Had
    // the failed raise been kept, the farm would be working to two years' food and never fish.
    assert_eq!(place.sequence(&rules, "farm", 5), "FFSFF");
    let (_, demand) = place_levels(
        &rules,
        &peasants(&rules, 25),
        land(AMPLE, AMPLE),
        &[("monastery", 5)],
    );
    assert_eq!(
        demand.target_need(),
        (21_900_000, 9_125),
        "the raise was undone"
    );
    // Four farming levels, one fishing, and the one wood level: 3,600 oats, 800 fish, 410 beef, 100 hardwood.
    let (_, demand) = place_levels(
        &rules,
        &peasants(&rules, 25),
        land(AMPLE, AMPLE),
        &[("monastery", 5), ("farm", 5)],
    );
    assert_eq!(supply(&rules, &demand), [3600, 800, 410, 0, 100, 0]);
}

#[test]
fn a_noble_counted_early_would_change_the_levels_so_it_is_not() {
    // The noble house's people need ten times the fuel of a peasant, so counting its twelve people when the levels are placed would
    // ask for more wood than the fifty peasants alone. The start places the farm's twenty levels for the peasants only, and adds the
    // house afterwards (the demesne's labourer household, when there is a demesne, the same).
    let mut rules = rules_with(
        vec![
            building("demesne", vec![farming("demesne_farming")]),
            building("farm", vec![farming("farming"), wood()]),
        ],
        4,
    );
    rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == "noble")
        .unwrap()
        .fuel_need_milli_day = 40;
    let authored = peasants(&rules, 50);
    let mut with_noble = authored.clone();
    with_noble.push(make_pop(&rules, "noble", "connachta", "christianity", 12).unwrap());
    let wood_levels =
        |pops: &[PopState]| place_levels(&rules, pops, land(AMPLE, AMPLE), &[("farm", 20)]).0[0][1];
    let (peasants_only, counted_early) = (wood_levels(&authored), wood_levels(&with_noble));
    assert!(
        counted_early > peasants_only,
        "the fixture must tell the two apart: {peasants_only} and {counted_early} wood levels"
    );
    let place = Place {
        farm: 20,
        house: Some(12),
        ..Place::new(50)
    };
    let started = place.levels(&rules);
    assert_eq!(
        started["farm"],
        [20 - peasants_only, peasants_only],
        "the farm is placed for the authored peasants alone"
    );
}
