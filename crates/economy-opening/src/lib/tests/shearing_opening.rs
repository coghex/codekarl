//! Tests for shearing opening.

use std::collections::BTreeSet;

use super::*;
use crate::opening_hands::Levels;

#[test]
fn opening_seeds_two_herding_records_once_over_their_pooled_room() {
    let mut rules = shipped_rules();
    rules.herd_opening.spread = [1000, 1000];
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap();
    let mut levels = vec![0; farm.methods.len()];
    levels[method] = 2;
    let mut grazing = vec![0; rules.herd_species.len()];
    grazing[cattle] = 2000;
    let herds = opening_herds(&rules, &levels, farm, &grazing, 1, "fixture", 0, false).unwrap();
    assert_eq!(herds[cattle], 33);
}

#[test]
fn opening_shearer_uses_only_units_left_after_all_food_picks() {
    let rules = shipped_rules();
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let index = |id: &str| {
        farm.methods
            .iter()
            .position(|method| method.id == id)
            .unwrap()
    };
    let sheep = farm
        .methods
        .iter()
        .position(|method| method.herding.as_deref() == Some("sheep"))
        .unwrap();
    let food = [sheep, index("butchering"), index("milking")];
    let mut levels = vec![0; farm.methods.len()];
    let records = food
        .iter()
        .enumerate()
        .map(|(number, &method)| {
            levels[method] += 1;
            level(
                u32::try_from(number).unwrap(),
                u32::try_from(method).unwrap(),
                farm.methods[method].herding.as_ref().map(|_| "pasture"),
                MATURE_PAYDAYS,
            )
        })
        .collect::<Vec<_>>();
    let used = food
        .iter()
        .map(|&method| farm.methods[method].size_units)
        .sum::<u32>();
    let assignment = || BuildingAssignment {
        method_levels: levels.clone(),
        level_records: records.clone(),
        method_suitability: vec![vec![0; rules.goods.len()]; farm.methods.len()],
        herd_grazing_sums: vec![0; rules.herd_species.len()],
        used_land: 0,
        used_sea: 0,
        used_units: used,
        output: BTreeMap::new(),
        hands: Levels::full(farm, &records).hands,
        without: BTreeSet::new(),
        short: Some(Short::Need),
        no_herders: false,
        fuel_hands: BTreeMap::new(),
    };
    let mut no_room = assignment();
    place_opening_shearing(&rules, farm, &mut no_room, used, true, None).unwrap();
    assert_eq!(no_room.level_records, records);
    assert_eq!(no_room.used_units, used);
    let mut one_unit = assignment();
    place_opening_shearing(&rules, farm, &mut one_unit, used + 1, true, None).unwrap();
    assert_eq!(&one_unit.level_records[..records.len()], &records);
    assert_eq!(one_unit.method_levels[index("shearing")], 1);
    assert_eq!(one_unit.used_units, used + 1);
    place_opening_shearing(&rules, farm, &mut one_unit, used + 2, true, None).unwrap();
    assert_eq!(one_unit.method_levels[index("shearing")], 1);
    let mut two_flocks = assignment();
    let mut another = two_flocks.level_records[0].clone();
    another.number = u32::try_from(two_flocks.level_records.len()).unwrap();
    two_flocks.level_records.push(another);
    two_flocks.method_levels[sheep] += 1;
    two_flocks.used_units += farm.methods[sheep].size_units;
    let capacity = two_flocks.used_units + 2;
    place_opening_shearing(&rules, farm, &mut two_flocks, capacity, true, None).unwrap();
    assert_eq!(two_flocks.method_levels[index("shearing")], 1);
    assert_eq!(two_flocks.used_units, capacity - 1);
}

#[test]
fn opening_shearing_uses_the_shared_pool_and_reports_only_an_empty_pool() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let def = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let sheep = def
        .methods
        .iter()
        .position(|method| method.herding.as_deref() == Some("sheep"))
        .unwrap();
    let shearing = def
        .methods
        .iter()
        .position(|method| method.id == "shearing")
        .unwrap();
    let building = &mut state.places[0].buildings[0];
    building.level_records = vec![
        level(
            0,
            u32::try_from(sheep).unwrap(),
            Some("pasture"),
            MATURE_PAYDAYS,
        ),
        level(1, u32::try_from(shearing).unwrap(), None, MATURE_PAYDAYS),
    ]
    .into();
    building.levels = 2;
    building.method_levels.fill(0);
    building.method_levels[sheep] = 1;
    building.method_levels[shearing] = 1;
    for entry in &mut building.employment {
        *entry = Employment::default();
    }
    building.employment[0] = Employment {
        workers: 3,
        jobs: BTreeMap::from([("peasant_labour".into(), 3)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { men: 3, women: 0 })]),
        labour: BTreeMap::new(),
    };
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    let pool = pools
        .iter()
        .position(|pool| pool.job.id == "peasant_labour")
        .unwrap();
    assert_eq!(pools[pool].places, 4);
    let staffed = pool_staffing(
        &pools,
        &building.employment,
        &vec![0; building.employment.len()],
        30,
    )
    .unwrap();
    assert_eq!(staffed[pool], 90);
    let attribution =
        attributed_job_days(def, building, &pools, &staffed, "peasant_labour").unwrap();
    assert_eq!(attribution[1], ck_sim::exact_ratio::ExactRatio::from(45));
    let mut report = Vec::new();
    report_unstaffed_shearers(
        &rules,
        "fixture",
        std::slice::from_ref(building),
        &mut report,
    );
    assert!(report.is_empty());
    building.employment[0] = Employment::default();
    report_unstaffed_shearers(
        &rules,
        "fixture",
        std::slice::from_ref(building),
        &mut report,
    );
    assert_eq!(report, ["fixture farm level 1: shearers not staffed"]);
}

fn october_sheep_opening(
    workers: u64,
    include_shearing: bool,
    fill_food: bool,
) -> (Rules, EconomyState, Vec<String>) {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    if workers == 1 {
        rules
            .pop_types
            .iter_mut()
            .find(|pop| pop.id == "peasant")
            .unwrap()
            .dependent_pm = 1000;
    }
    rules.herd_start_share = [1, 1];
    rules.herd_opening.keep_pm = 1000;
    rules.herd_opening.spread = [1000, 1000];
    let sheep = rules
        .herd_species
        .iter_mut()
        .find(|species| species.animal == "sheep")
        .unwrap();
    sheep.births_pm_year = 0;
    sheep.deaths_pm_year = 0;
    let farm = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    farm.herds.get_mut("sheep").unwrap().maximum = 100;
    farm.methods.retain(|method| {
        method.herding.as_deref() == Some("sheep")
            || ["butchering", "milking", "shearing"].contains(&method.id.as_str())
    });
    if !include_shearing {
        farm.methods.retain(|method| method.id != "shearing");
    }
    if fill_food {
        let mut food = farm
            .methods
            .iter()
            .find(|method| method.herding.as_deref() == Some("sheep"))
            .unwrap()
            .clone();
        food.id = "last_food".into();
        food.herding = None;
        food.herding_terrain.clear();
        food.herding_land_size = None;
        food.resource = "none".into();
        food.size_units = 1;
        food.annual_output = BTreeMap::from([("oats".into(), 1)]);
        food.score_share_pm = BTreeMap::from([("oats".into(), 1000)]);
        food.serves = "food".into();
        farm.methods.push(food);
    }
    let mut data = tiny_start_data();
    let defaults = data
        .defaults
        .get_mut("ringfort")
        .unwrap()
        .get_mut("1")
        .unwrap();
    defaults.peasants = workers;
    defaults.storehouse_levels = 0;

    let location = StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 2)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 2000)]),
            fertile_cells: 2,
            fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 2)]),
            sea: 0,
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
    (rules, state, report)
}

#[test]
fn october_opening_seeds_sheep_fleece() {
    let (rules, state, _) = october_sheep_opening(100, true, false);
    let sheep = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "sheep")
        .unwrap();
    let farm = &state.places[0].buildings[0];
    assert_eq!(farm.herds[sheep], 100);
    assert_eq!(farm.recipe_state.fleece["sheep"], 300_000);
    let definition = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let shearing = definition
        .methods
        .iter()
        .position(|method| method.id == "shearing")
        .unwrap();
    assert_eq!(farm.method_levels[shearing], 1);
}

#[test]
fn shearing_still_pauses_off_season_and_reopens_mature() {
    let (rules, mut state, _) = october_sheep_opening(100, true, false);
    let place = &mut state.places[0];
    let mut owner = place.pops[0].clone();
    owner.workers = 1;
    owner.dependents = 0;
    owner.employment.fill(Employment::default());
    place.pops.push(owner);
    for building in &mut place.buildings {
        building.employment.push(Employment::default());
    }
    place.buildings[0].heir = Some(u32::try_from(place.pops.len() - 1).unwrap());
    for offer in place.buildings[0].wage_offers.values_mut() {
        *offer = 1;
    }
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let shearing = definition
        .methods
        .iter()
        .position(|m| m.id == "shearing")
        .unwrap();
    let date = Date {
        year: 768,
        month: 10,
        day: 1,
        hour: 12,
    };
    ck_economy::internal::switching::monthly_pause_seeded(
        &rules,
        &mut state.places[0],
        date,
        &FarmlandQuality::uniform(1000),
        0,
        None,
        None,
    )
    .unwrap();
    let record = state.places[0].buildings[0]
        .level_records
        .iter()
        .find(|r| r.method as usize == shearing)
        .unwrap();
    assert!(record.paused);
    assert_eq!((record.paydays_at_pause, record.paused_month), (None, None));
    let june = Date {
        year: 769,
        month: 6,
        day: 1,
        hour: 12,
    };
    ck_economy::internal::switching::monthly_pause_seeded(
        &rules,
        &mut state.places[0],
        june,
        &FarmlandQuality::uniform(1000),
        0,
        None,
        None,
    )
    .unwrap();
    let record = state.places[0].buildings[0]
        .level_records
        .iter()
        .find(|r| r.method as usize == shearing)
        .unwrap();
    assert!(!record.paused);
    assert_eq!(record.paydays, MATURE_PAYDAYS);
}

#[test]
fn full_sheep_building_with_no_eligible_pick_keeps_its_food() {
    let (with_rules, with, report) = october_sheep_opening(100, true, true);
    let (without_rules, without, _) = october_sheep_opening(100, false, true);
    let names = |rules: &Rules, state: &EconomyState| {
        let farm = &state.places[0].buildings[0];
        let def = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        farm.level_records
            .iter()
            .map(|record| def.methods[record.method as usize].id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&with_rules, &with), names(&without_rules, &without));
    assert_eq!(
        names(&with_rules, &with).last().map(String::as_str),
        Some("last_food")
    );
    assert!(
        report
            .iter()
            .any(|line| line == "fort farm: sheep without shearers: no unit left")
    );
}

#[test]
fn shearing_trades_the_least_hunger_and_last_equal_pick() {
    let mut rules = shipped_rules();
    let farm_index = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    let river = rules.buildings[farm_index]
        .methods
        .iter()
        .position(|m| m.id == "river_fishing")
        .unwrap();
    rules.buildings[farm_index].methods[river].annual_output =
        BTreeMap::from([("salmon".into(), 1)]);
    let farm = &rules.buildings[farm_index];
    let index = |id: &str| {
        farm.methods
            .iter()
            .position(|method| method.id == id)
            .unwrap()
    };
    let (sheep, bees, shearing) = (
        index("sheep_herding"),
        index("beekeeping"),
        index("shearing"),
    );
    let records = [sheep, bees, river, river]
        .into_iter()
        .enumerate()
        .map(|(number, method)| {
            level(
                u32::try_from(number).unwrap(),
                u32::try_from(method).unwrap(),
                (method == sheep).then_some("pasture"),
                MATURE_PAYDAYS,
            )
        })
        .collect::<Vec<_>>();
    let mut levels = vec![0; farm.methods.len()];
    levels[sheep] = 1;
    levels[bees] = 1;
    levels[river] = 2;
    let mut assignment = BuildingAssignment {
        method_levels: levels,
        level_records: records.clone(),
        method_suitability: Vec::new(),
        herd_grazing_sums: Vec::new(),
        used_land: 2,
        used_sea: 0,
        used_units: 4,
        output: BTreeMap::new(),
        hands: Levels::full(farm, &records).hands,
        without: BTreeSet::new(),
        short: None,
        no_herders: false,
        fuel_hands: BTreeMap::new(),
    };
    let before = opening_output_for_records(
        &rules,
        farm,
        &assignment.level_records,
        None,
        (768, 10),
        &FarmlandQuality::uniform(550),
    )
    .unwrap();
    trade_food_for_opening_shearing(
        &rules,
        farm,
        &mut assignment,
        &mut LandCounts::default(),
        None,
        &FarmlandQuality::uniform(550),
        None,
    )
    .unwrap();
    assert_eq!(assignment.level_records, records[..3]);
    let after = opening_output_for_records(
        &rules,
        farm,
        &assignment.level_records,
        None,
        (768, 10),
        &FarmlandQuality::uniform(550),
    )
    .unwrap();
    assert_eq!(before["salmon"], 2);
    assert_eq!(after["salmon"], 1);
    assert_eq!(before["honey"], after["honey"]);
    place_opening_shearing(&rules, farm, &mut assignment, 4, true, None).unwrap();
    assert_eq!(assignment.method_levels[shearing], 1);
    assert_eq!(assignment.used_units, 4);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture compares all three buildings with and without the trade"
)]
fn shearing_trade_waits_until_all_buildings_have_picked() {
    let open = |with_shearing: bool| {
        let mut rules = shipped_rules();
        flatten_pasture(&mut rules);
        rules.herd_opening.keep_pm = 1000;
        let monastery = rules
            .buildings
            .iter_mut()
            .find(|building| building.id == "monastery")
            .unwrap();
        monastery.methods.retain(|method| {
            method.herding.as_deref() == Some("sheep")
                || [
                    "butchering",
                    "milking",
                    "shearing",
                    "beekeeping",
                    "river_fishing",
                ]
                .contains(&method.id.as_str())
        });
        for method in &mut monastery.methods {
            if ["beekeeping", "river_fishing"].contains(&method.id.as_str()) {
                for amount in method.annual_output.values_mut() {
                    *amount = 1;
                }
            }
        }
        if !with_shearing {
            for building in &mut rules.buildings {
                for method in &mut building.methods {
                    if method.id == "shearing" {
                        method.id = "disabled_shearing".into();
                    }
                }
            }
        }
        let mut data = tiny_start_data();
        let defaults = data
            .defaults
            .get_mut("ringfort")
            .unwrap()
            .get_mut("1")
            .unwrap();
        defaults.peasants = 100;
        defaults.clergy = 40;
        // People for all the monastery's levels (CK-815).
        defaults.labourers = 40;
        defaults.monastery_levels = 1;
        defaults.farm_levels = 1;
        defaults.storehouse_levels = 0;

        data.nobles.insert(
            "fort".into(),
            NobleStart {
                culture: "connachta".into(),
                religion: "christianity".into(),
                people: 20,
                demesne_levels: 1,
            },
        );
        let location = StartLocation {
            id: "fort".into(),
            kind: "ringfort".into(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts {
                land_cells: BTreeMap::from([("pasture".into(), 100)]),
                fertility_pm: BTreeMap::from([("pasture".into(), 100_000)]),
                fertile_cells: 100,
                fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 100)]),
                river: true,
                ..Default::default()
            },
        };
        let (state, _) = starting_state_at_seed(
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
        (rules, state)
    };
    let (rules, with) = open(true);
    let (_, without) = open(false);
    let mut traded_holdings = false;
    for (current, baseline) in with.places[0]
        .buildings
        .iter()
        .zip(&without.places[0].buildings)
    {
        let def = rules
            .buildings
            .iter()
            .find(|def| def.id == current.kind)
            .unwrap();
        let ids = |building: &BuildingState| {
            building
                .level_records
                .iter()
                .map(|r| def.methods[r.method as usize].id.as_str())
                .collect::<Vec<_>>()
        };
        let mut old = ids(baseline);
        let mut new = ids(current);
        // The shearer stands with its flock, before the other levels (CK-660).
        if let Some(shearer) = new.iter().position(|id| *id == "shearing") {
            new.remove(shearer);
            if old.len() > new.len() {
                let removed = old
                    .iter()
                    .zip(&new)
                    .position(|(a, b)| a != b)
                    .unwrap_or(new.len());
                let method = old.remove(removed);
                assert!(
                    [
                        "beekeeping",
                        "river_fishing",
                        "shore_gathering",
                        "seabird_fowling",
                        "monastic_garden"
                    ]
                    .contains(&method)
                );
                traded_holdings |= current.kind == "monastery";
            }
        }
        assert_eq!(new, old, "{} later food picks must match", current.kind);
    }
    assert!(traded_holdings, "fixture must exercise a monastery trade");
}

#[test]
fn shearing_trade_releases_the_removed_food_levels_land_and_output() {
    let mut rules = shipped_rules();
    let farm_index = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    let bee = rules.buildings[farm_index]
        .methods
        .iter()
        .position(|m| m.id == "beekeeping")
        .unwrap();
    rules.buildings[farm_index].methods[bee].resource = "usable_land".into();
    let farm = &rules.buildings[farm_index];
    let sheep = farm
        .methods
        .iter()
        .position(|m| m.id == "sheep_herding")
        .unwrap();
    let mut levels = vec![0; farm.methods.len()];
    levels[sheep] = 1;
    levels[bee] = 1;
    let records = [sheep, bee]
        .into_iter()
        .zip(0..)
        .map(|(method, number)| {
            let method = u32::try_from(method).unwrap();
            level(number, method, Some("pasture"), MATURE_PAYDAYS)
        })
        .collect::<Vec<_>>();
    let mut assignment = BuildingAssignment {
        method_levels: levels,
        hands: Levels::full(farm, &records).hands,
        level_records: records,
        method_suitability: Vec::new(),
        herd_grazing_sums: Vec::new(),
        used_land: 4,
        used_sea: 0,
        used_units: 2,
        output: BTreeMap::new(),
        without: BTreeSet::new(),
        short: None,
        no_herders: false,
        fuel_hands: BTreeMap::new(),
    };
    let original = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 4)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 4000)]),
        ..LandCounts::default()
    };
    let mut land = original.clone();
    land.fertility_pm.insert("pasture".into(), 0);
    let mut budget = land_claims::LandBudget::new(&original);
    budget.claim_herd("pasture", 2000).unwrap();
    budget.claim_crop("pasture", 2000).unwrap();
    trade_food_for_opening_shearing(
        &rules,
        farm,
        &mut assignment,
        &mut land,
        Some(&mut budget),
        &FarmlandQuality::uniform(550),
        None,
    )
    .unwrap();
    assert_eq!(land.fertility_pm["pasture"], 2000);
    assert_eq!(budget.terrains["pasture"].used_fertility, 2000);
    assert_eq!(assignment.used_land, 2);
    assert!(
        !opening_output_for_records(
            &rules,
            farm,
            &assignment.level_records,
            None,
            (768, 10),
            &FarmlandQuality::uniform(550)
        )
        .unwrap()
        .contains_key("honey")
    );
    assert_eq!(assignment.method_levels[sheep], 1);
}

#[test]
fn opening_shearing_leaves_the_full_food_pick_sequence_unchanged() {
    let (with_rules, with, _) = october_sheep_opening(100, true, false);
    let (without_rules, without, _) = october_sheep_opening(100, false, false);
    let names = |rules: &Rules, state: &EconomyState| {
        let farm = &state.places[0].buildings[0];
        let definition = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        farm.level_records
            .iter()
            .filter_map(|record| {
                let id = &definition.methods[record.method as usize].id;
                (id != "shearing").then(|| id.clone())
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&with_rules, &with), names(&without_rules, &without));
    assert_eq!(
        with.places[0].buildings[0].units,
        without.places[0].buildings[0].units + 1
    );
    assert_eq!(
        with.places[0].prepared_m2,
        without.places[0].prepared_m2
            + u64::try_from(with_rules.footprint_m2_per_unit["farm"]).unwrap()
    );
}

#[test]
fn october_opening_reports_sheep_with_nobody_to_shear_them() {
    // Nobody of age keeps no sheep; two herders and two milkers keep them, and no level is given to shearing (CK-815).
    for (peasants, adults, herds, lines) in [
        (
            1,
            0,
            0,
            &[
                "fort farm: another herd not kept: no eligible hands",
                "fort farm: cut units 5 -> 0 (no method has enough land or sea)",
            ][..],
        ),
        (
            6,
            4,
            1,
            &["fort farm: sheep without shearers: no eligible hands"],
        ),
    ] {
        let (rules, state, report) = october_sheep_opening(peasants, true, false);
        let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
        let methods = &farm.unwrap().methods;
        let place = &state.places[0];
        assert_eq!(place.pops[0].workers, adults);
        let levels = |id: &str| {
            let method = methods.iter().position(|method| method.id == id);
            place.buildings[0].method_levels[method.unwrap()]
        };
        assert_eq!((levels("sheep_herding"), levels("shearing")), (herds, 0));
        for line in lines {
            assert!(report.iter().any(|told| told == line), "{report:?}");
        }
    }
}

#[test]
fn a_dedicated_shearing_job_leaves_its_unfilled_place_vacant() {
    let (mut rules, state, _) = october_sheep_opening(100, true, false);
    let definition = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    let shearing = definition
        .methods
        .iter()
        .position(|method| method.id == "shearing")
        .unwrap();
    definition.methods[shearing].producer = Some("shearers".into());
    definition.methods[shearing].jobs[0].id = "shearers".into();
    let mut building = state.places[0].buildings[0].clone();
    building.level_records = vec![level(
        0,
        u32::try_from(shearing).unwrap(),
        None,
        MATURE_PAYDAYS,
    )]
    .into();
    building.method_levels.fill(0);
    building.method_levels[shearing] = 1;
    building.levels = 1;
    building.employment = vec![Employment::default()];
    let mut pop = state.places[0].pops[0].clone();
    pop.workers = 1;
    pop.cells = population::Population::default();
    pop.cells.men.adults = 1;
    pop.employment = vec![Employment::default()];
    let mut pops = vec![pop];
    let mut buildings = vec![building];
    fill_starting_employment(&rules, &mut pops, &mut buildings);
    assert_eq!(buildings[0].employment[0].jobs.get("shearers"), Some(&1));
    let definition = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let pools = level_job_pools(definition, &buildings[0].method_levels).unwrap();
    assert_eq!(
        pools
            .iter()
            .find(|pool| pool.job.id == "shearers")
            .unwrap()
            .places,
        2
    );
    let mut report = Vec::new();
    report_unstaffed_shearers(&rules, "fort", &buildings, &mut report);
    assert!(report.is_empty());
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Both openings share the complete noble-seat fixture and compare its actual household."
)]
fn noble_household_sizing_counts_the_added_shearing_places() {
    let open = |include_shearing: bool| {
        let mut rules = shipped_rules();
        flatten_pasture(&mut rules);
        rules.herd_start_share = [1, 1];
        rules.herd_opening.keep_pm = 1000;
        rules.herd_opening.spread = [1000, 1000];
        let def = rules
            .buildings
            .iter_mut()
            .find(|building| building.id == "demesne")
            .unwrap();
        def.herds.get_mut("sheep").unwrap().maximum = 100;
        def.methods.retain(|method| {
            method.herding.as_deref() == Some("sheep")
                || ["butchering", "milking", "shearing"].contains(&method.id.as_str())
        });
        if !include_shearing {
            def.methods.retain(|method| method.id != "shearing");
        }
        let mut data = tiny_start_data();
        let defaults = data
            .defaults
            .get_mut("ringfort")
            .unwrap()
            .get_mut("1")
            .unwrap();
        defaults.peasants = 100;
        defaults.farm_levels = 0;
        defaults.storehouse_levels = 0;

        data.nobles.insert(
            "fort".into(),
            NobleStart {
                culture: "connachta".into(),
                religion: "christianity".into(),
                people: 20,
                demesne_levels: 1,
            },
        );
        let location = StartLocation {
            id: "fort".into(),
            kind: "ringfort".into(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts {
                land_cells: BTreeMap::from([("pasture".into(), 2)]),
                fertility_pm: BTreeMap::from([("pasture".into(), 2000)]),
                fertile_cells: 2,
                fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 2)]),
                sea: 0,
                ..Default::default()
            },
        };
        let (state, _) = starting_state_at_seed(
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
        (rules, state)
    };
    let (with_rules, with) = open(true);
    let (without_rules, without) = open(false);
    let jobs = |rules: &Rules, state: &EconomyState| {
        let building = state.places[0]
            .buildings
            .iter()
            .find(|building| building.kind == "demesne")
            .unwrap();
        let def = rules
            .buildings
            .iter()
            .find(|def| def.id == "demesne")
            .unwrap();
        def.methods
            .iter()
            .zip(&building.method_levels)
            .map(|(method, count)| {
                u64::from(*count)
                    * method
                        .jobs
                        .iter()
                        .filter(|job| !job.manager)
                        .map(|job| u64::from(job.places))
                        .sum::<u64>()
            })
            .sum::<u64>()
    };
    let with_jobs = jobs(&with_rules, &with);
    let without_jobs = jobs(&without_rules, &without);
    assert_eq!(with_jobs, without_jobs + 2);
    let labourers = |state: &EconomyState| {
        state.places[0]
            .pops
            .iter()
            .filter(|pop| pop.kind == "labourer")
            .map(|pop| pop.workers)
            .sum::<u64>()
    };
    assert_eq!(labourers(&with), with_jobs);
    assert_eq!(labourers(&without), without_jobs);
}
