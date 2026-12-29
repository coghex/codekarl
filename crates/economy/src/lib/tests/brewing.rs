//! Tests for brewing.

use std::collections::BTreeSet;

use super::*;
use crate::opening_hands::Levels;

#[test]
fn shipped_garden_bees_and_brewing_have_separate_methods() {
    let rules = shipped_rules();
    let monastery = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    let garden = monastery
        .methods
        .iter()
        .find(|m| m.id == "monastic_garden")
        .unwrap();
    assert_eq!(
        (garden.size_units, garden.resource.as_str(), garden.grows),
        (1, "none", true)
    );
    assert_eq!(
        garden.annual_output,
        BTreeMap::from([("vegetables".into(), 60), ("herbs".into(), 30)])
    );
    assert_eq!(
        (garden.jobs[0].id.as_str(), garden.jobs[0].places),
        ("monks", 1)
    );
    for building in rules
        .buildings
        .iter()
        .filter(|b| ["farm", "monastery", "demesne"].contains(&b.id.as_str()))
    {
        let bees = building
            .methods
            .iter()
            .find(|m| m.id == "beekeeping")
            .unwrap();
        assert!(bees.grows);
        assert_eq!((bees.size_units, bees.resource.as_str()), (1, "none"));
        assert_eq!(
            bees.annual_output,
            BTreeMap::from([("honey".into(), 120), ("beeswax".into(), 30)])
        );
        let brewery = building.methods.iter().find(|m| m.id == "brewing").unwrap();
        assert_eq!(brewery.recipes[0].input, RecipeInput::Good("barley".into()));
        assert_eq!(brewery.recipes[0].outputs_milli["ale"], 8_000);
        assert_eq!(brewery.recipes[0].work_milli, 800);
        assert!(building.methods.iter().any(|m| m.id == "mead_making"));
    }
    for (building, crop) in [
        ("monastery", "monastic_farming"),
        ("demesne", "demesne_farming"),
    ] {
        let crop = rules
            .buildings
            .iter()
            .find(|b| b.id == building)
            .unwrap()
            .methods
            .iter()
            .find(|m| m.id == crop)
            .unwrap();
        for removed in ["honey", "beeswax", "ale", "mead"] {
            assert!(!crop.annual_output.contains_key(removed));
        }
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The ledger, companion picks and subsequent trade share one fixture."
)]
fn opening_drink_companions_debit_inputs_and_rebuild_after_shearing_trade() {
    let mut rules = shipped_rules();
    let holding_index = rules
        .buildings
        .iter()
        .position(|b| b.id == "monastery")
        .unwrap();
    let def = &mut rules.buildings[holding_index];
    let farm = def
        .methods
        .iter()
        .position(|m| m.id == "monastic_farming")
        .unwrap();
    let bees = def
        .methods
        .iter()
        .position(|m| m.id == "beekeeping")
        .unwrap();
    let brew = def.methods.iter().position(|m| m.id == "brewing").unwrap();
    let mead = def
        .methods
        .iter()
        .position(|m| m.id == "mead_making")
        .unwrap();
    let sheep = def
        .methods
        .iter()
        .position(|m| m.id == "sheep_herding")
        .unwrap();
    def.methods[farm].resource = "none".into();
    def.methods[farm].suitability = "none".into();
    def.methods[farm].annual_output = BTreeMap::from([("barley".into(), 30)]);
    def.methods[bees].annual_output = BTreeMap::from([("honey".into(), 90)]);
    let def = &rules.buildings[holding_index];
    let record = |number, method: usize, ground| {
        level(
            number,
            u32::try_from(method).unwrap(),
            ground,
            MATURE_PAYDAYS,
        )
    };
    let land = LandCounts::default();
    let budget = land_claims::LandBudget::new(&land);
    let counts = vec![0; def.methods.len()];
    let choices = level_candidates(
        &rules,
        def,
        &land,
        0,
        &FarmlandQuality::uniform(550),
        &counts,
        Some(&budget),
        6,
        &[],
        None,
        (768, 10),
        None,
    )
    .unwrap();
    let crop = choices.iter().find(|c| c.index == farm).unwrap();
    assert_eq!(crop.accompanies, [brew]);
    let no_room = level_candidates(
        &rules,
        def,
        &land,
        0,
        &FarmlandQuality::uniform(550),
        &counts,
        Some(&budget),
        5,
        &[],
        None,
        (768, 10),
        None,
    )
    .unwrap();
    assert!(
        no_room
            .iter()
            .find(|c| c.index == farm)
            .unwrap()
            .accompanies
            .is_empty()
    );
    let ale = good_at(&rules, "ale");
    let barley = good_at(&rules, "barley");
    assert!(crop.output.contains(&(ale, 240)));
    assert!(!crop.output.iter().any(|(good, _)| *good == barley));
    let mut counts = counts;
    counts[farm] = 1;
    counts[brew] = 1;
    let prior = vec![record(0, farm, None), record(1, brew, None)];
    let choices = level_candidates(
        &rules,
        def,
        &land,
        0,
        &FarmlandQuality::uniform(550),
        &counts,
        Some(&budget),
        2,
        &prior,
        None,
        (768, 10),
        None,
    )
    .unwrap();
    let pick = choices.iter().find(|c| c.index == bees).unwrap();
    assert_eq!(pick.accompanies, [mead]);
    assert!(pick.output.contains(&(good_at(&rules, "mead"), 30)));
    assert!(
        !pick
            .output
            .iter()
            .any(|(good, _)| *good == good_at(&rules, "honey"))
    );
    let records = vec![
        record(0, farm, None),
        record(1, brew, None),
        record(2, bees, None),
        record(3, mead, None),
        record(4, sheep, Some("pasture")),
    ];
    let full = opening_output_for_records(
        &rules,
        def,
        &records,
        None,
        (768, 10),
        &FarmlandQuality::uniform(550),
    )
    .unwrap();
    assert_eq!(
        (
            full.get("barley"),
            full.get("honey"),
            full["ale"],
            full["mead"]
        ),
        (None, None, 240, 30)
    );
    counts[bees] = 1;
    counts[mead] = 1;
    counts[sheep] = 1;
    let mut assignment = BuildingAssignment {
        method_levels: counts,
        hands: Levels::full(def, &records).hands,
        level_records: records,
        method_suitability: Vec::new(),
        herd_grazing_sums: Vec::new(),
        used_land: 2,
        used_sea: 0,
        used_units: 9,
        output: full,
        without: BTreeSet::new(),
        short: None,
        no_herders: false,
        fuel_hands: BTreeMap::new(),
    };
    trade_food_for_opening_shearing(
        &rules,
        def,
        &mut assignment,
        &mut LandCounts::default(),
        None,
        &FarmlandQuality::uniform(550),
        None,
    )
    .unwrap();
    let after = opening_output_for_records(
        &rules,
        def,
        &assignment.level_records,
        None,
        (768, 10),
        &FarmlandQuality::uniform(550),
    )
    .unwrap();
    assert_eq!(after["ale"], 240);
    assert!(!after.contains_key("honey"));
    assert!(!after.contains_key("mead"));
    assert_eq!(
        assignment.method_levels[mead], 1,
        "the companion remains placed"
    );
}

#[test]
fn opening_drink_companions_make_ale_and_mead_from_their_inputs() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let monastery = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    let method = |id: &str| monastery.methods.iter().position(|m| m.id == id).unwrap();
    let indexes = [
        method("monastic_farming"),
        method("brewing"),
        method("beekeeping"),
        method("mead_making"),
    ];
    let mut state = shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[1];
    building.method_levels = vec![0; monastery.methods.len()];
    building.level_records = indexes
        .iter()
        .enumerate()
        .map(|(number, method)| {
            level(
                u32::try_from(number).unwrap(),
                u32::try_from(*method).unwrap(),
                (*method == indexes[0]).then_some("pasture"),
                MATURE_PAYDAYS,
            )
        })
        .collect();
    for index in indexes {
        building.method_levels[index] = 1;
    }
    building.employment.fill(Employment::default());
    building.employment[1].jobs.insert("monks".into(), 3);
    building.employment[1].workers = 3;
    building.stock.fill(0);
    let barley = good_at(&rules, "barley");
    let honey = good_at(&rules, "honey");
    let ale = good_at(&rules, "ale");
    let mead = good_at(&rules, "mead");
    building.stock[barley] = 30;
    building.stock[honey] = 90;
    let pools = level_job_pools(monastery, &building.method_levels).unwrap();
    let staffed = pool_staffing(&pools, &building.employment, &[0, 0, 0], 30)
        .unwrap()
        .into_iter()
        .map(ck_sim::exact_ratio::ExactRatio::from)
        .collect::<Vec<_>>();
    let prices = rules.goods.iter().map(|g| g.base_price).collect::<Vec<_>>();
    let mut output = vec![0; rules.goods.len()];
    let mut opened = output.clone();
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut heads = vec![ck_sim::exact_ratio::ExactRatio::ZERO; rules.herd_species.len()];
    recipe::settle_all_exact(
        &rules,
        monastery,
        building,
        &pools,
        &staffed,
        30,
        30,
        1000,
        10,
        &prices,
        &mut output,
        &mut opened,
        &mut slaughter,
        &mut heads,
        &vec![Some(0); rules.herd_species.len()],
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(
        (opened[barley], opened[honey], output[ale], output[mead]),
        (30, 90, 240, 30)
    );
}

#[test]
fn a_full_holdings_reports_its_missing_brewing_companion() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let monastery = rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "monastery")
        .unwrap();
    monastery
        .methods
        .retain(|m| ["monastic_farming", "brewing"].contains(&m.id.as_str()));
    let mut data = tiny_start_data();
    let defaults = data
        .defaults
        .get_mut("ringfort")
        .unwrap()
        .get_mut("1")
        .unwrap();
    defaults.farm_levels = 0;
    defaults.monastery_levels = 1;
    defaults.storehouse_levels = 0;
    defaults.clergy = 20;
    defaults.labourers = 20;

    let location = StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 20)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 20_000)]),
            fertile_cells: 20,
            fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 20)]),
            ..Default::default()
        },
    };
    let (state, report) = starting_state_at_seed(
        &rules,
        &data,
        &[location],
        Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 0,
        },
        42,
    )
    .unwrap();
    let building = &state.places[0].buildings[0];
    let def = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    assert_eq!(building.units, 5);
    assert_eq!(
        building.method_levels[def.methods.iter().position(|m| m.id == "brewing").unwrap()],
        0
    );
    assert!(
        report
            .iter()
            .any(|line| line == "fort monastery: brewing companion not placed: no unit left")
    );
}

#[test]
fn a_full_holdings_reports_its_missing_mead_companion() {
    let mut rules = shipped_rules();
    let monastery = rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "monastery")
        .unwrap();
    monastery
        .methods
        .retain(|m| ["monastic_garden", "beekeeping", "mead_making"].contains(&m.id.as_str()));
    monastery
        .methods
        .iter_mut()
        .find(|m| m.id == "monastic_garden")
        .unwrap()
        .size_units = 4;
    let mut data = tiny_start_data();
    let defaults = data
        .defaults
        .get_mut("ringfort")
        .unwrap()
        .get_mut("1")
        .unwrap();
    defaults.farm_levels = 0;
    defaults.monastery_levels = 1;
    defaults.storehouse_levels = 0;
    defaults.clergy = 20;
    defaults.labourers = 20;

    let location = StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 20)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 20_000)]),
            fertile_cells: 20,
            fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 20)]),
            ..Default::default()
        },
    };
    let (state, report) = starting_state_at_seed(
        &rules,
        &data,
        &[location],
        Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 0,
        },
        42,
    )
    .unwrap();
    let building = &state.places[0].buildings[0];
    let def = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    let index = |id: &str| def.methods.iter().position(|m| m.id == id).unwrap();
    assert_eq!(building.units, 5);
    assert_eq!(building.method_levels[index("beekeeping")], 1);
    assert_eq!(building.method_levels[index("mead_making")], 0);
    assert!(
        report
            .iter()
            .any(|line| line == "fort monastery: mead_making companion not placed: no unit left")
    );
}
