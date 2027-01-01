//! CK-660: a place's food work goes where a level adds most to the unmet food need for each worker.

use crate::tests::opening_hands_tests::hands;
use std::{collections::BTreeMap, path::Path};

use super::*;
use crate::{
    Date, Ground, LandCounts, Placing, Recipe, ScenarioEconomy, Site, StartDefaults, StartLocation,
    StartOverride, build_structural_state,
    fixtures::tiny_rules,
    level_candidates, make_pop,
    opening_hands::{Crew, FreeHands},
};

mod part_tests;

const LATITUDE: i32 = 530_000;
const NONE: [u64; NUTRIENTS] = [0; NUTRIENTS];

fn shipped() -> Rules {
    Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
        .unwrap()
}

/// Goods of one unit each: `(id, kcal, spoil_ppm, nutrients)`. Every fresh one is tagged `fish`, and people store
/// a million of each.
fn rules_of(goods: &[(&str, u64, u32, [u64; NUTRIENTS])], profile: &[(&str, u16)]) -> Rules {
    let mut rules = tiny_rules();
    let plain = rules.goods[0].clone();
    rules.goods = goods
        .iter()
        .map(|(id, kcal, spoil_ppm, nutrients)| {
            let mut good = plain.clone();
            good.id = (*id).to_owned();
            good.kcal = *kcal;
            good.spoil_ppm = *spoil_ppm;
            good.pop_limit_milli = 1_000_000_000;
            [
                good.vitamin_c_mg,
                good.vitamin_a_ug,
                good.iron_mg,
                good.iodine_ug,
                good.vitamin_d_ug,
                good.calcium_mg,
            ] = *nutrients;
            if *spoil_ppm > 0 {
                good.tags = vec!["fish".to_owned()];
            }
            good
        })
        .collect();
    rules.diet_profiles.insert(
        "peasant".to_owned(),
        profile
            .iter()
            .map(|(id, weight)| ((*id).to_owned(), *weight))
            .collect(),
    );
    rules
}

/// Give the farm one method for each `(job places, good)`, each making one unit of its good.
fn with_methods(rules: &mut Rules, methods: &[(u32, &str)]) {
    let plain = rules.buildings[0].methods[0].clone();
    rules.buildings[0].methods = methods
        .iter()
        .enumerate()
        .map(|(index, (places, good))| {
            let mut method = plain.clone();
            method.id = format!("method_{index}");
            method.resource = "none".to_owned();
            method.annual_output = BTreeMap::from([((*good).to_owned(), 1)]);
            method.jobs[0].places = (*places).try_into().unwrap();
            if *places == 0 {
                method.jobs.clear();
            }
            method
        })
        .collect();
}

fn candidate(index: usize, output: &[(usize, u128)]) -> Candidate {
    Candidate {
        index,
        terrain: None,
        output: output.to_vec(),
        removed: Vec::new(),
        accompanies: Vec::new(),
        cut: None,
        burnt: None,
        keeps: None,
        crew: Crew::default(),
    }
}

/// Ten peasants: 8,760,000 kcal a year.
fn ten(rules: &Rules) -> StartDemand {
    let pops = [make_pop(rules, "peasant", "connachta", "christianity", 10).unwrap()];
    StartDemand::with_fuel_climate(rules, &pops, 365, 0, LATITUDE).unwrap()
}

fn food(demand: &StartDemand) -> &Nourishment {
    demand.nourishment.as_ref().unwrap()
}

fn counted(rules: &Rules, demand: &StartDemand) -> Counted {
    food(demand).count(rules, &food(demand).food)
}

#[test]
fn the_level_that_adds_most_for_each_worker_goes_first() {
    let mut rules = rules_of(&[("food", 8760, 0, NONE)], &[("food", 1000)]);
    with_methods(
        &mut rules,
        &[
            (10, "food"),
            (2, "food"),
            (5, "food"),
            (5, "food"),
            (0, "food"),
            (1, "food"),
        ],
    );
    let farm = &rules.buildings[0];
    let demand = ten(&rules);
    let first = |candidates: &[Candidate], units: [u32; 6]| {
        let chosen = demand.choose(&rules, farm, candidates, &units).unwrap();
        candidates[chosen].index
    };
    // 1,000 units are a whole need: 10 a worker against 20 a worker, whatever the second already holds.
    let ten_hands = || candidate(0, &[(0, 100)]);
    assert_eq!(
        first(&[ten_hands(), candidate(1, &[(0, 40)])], [0, 9, 0, 0, 0, 0]),
        1
    );
    // The same for each worker: the one holding fewer units, then the earlier method.
    let equal = || [ten_hands(), candidate(2, &[(0, 50)])];
    assert_eq!(first(&equal(), [3, 2, 1, 0, 0, 0]), 2);
    assert_eq!(first(&equal(), [3, 0, 3, 0, 0, 0]), 0);
    // A companion's workers count with the level's: 60 for ten workers, not for five.
    let mut accompanied = candidate(2, &[(0, 60)]);
    assert_eq!(first(&[ten_hands(), accompanied], [0; 6]), 2);
    accompanied = candidate(2, &[(0, 60)]);
    accompanied.accompanies = vec![3];
    assert_eq!(first(&[ten_hands(), accompanied], [0; 6]), 0);
    // No job places are scored as one worker.
    assert_eq!(first(&[ten_hands(), candidate(4, &[(0, 11)])], [0; 6]), 4);
    assert_eq!(
        first(
            &[candidate(4, &[(0, 11)]), candidate(5, &[(0, 12)])],
            [0; 6]
        ),
        5
    );
}

/// A keeping food, and two fresh fish of one class: one with vitamin D and one with nothing.
fn fish_rules() -> Rules {
    let mut rules = rules_of(
        &[
            ("food", 100, 0, NONE),
            ("rich", 100, 500_000, [0, 0, 0, 0, 10, 0]),
            ("poor", 100, 500_000, NONE),
        ],
        &[("fish", 100), ("food", 900)],
    );
    with_methods(&mut rules, &[(1, "food"), (1, "rich"), (1, "poor")]);
    for id in ["rich", "poor"] {
        rules
            .seasons
            .insert(id.to_owned(), vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
    rules
}

#[test]
fn a_score_is_what_counts_after_the_level_less_what_counts_before() {
    let rules = fish_rules();
    let farm = &rules.buildings[0];
    let mut demand = ten(&rules);
    demand.provide_by_month(&rules, &farm.methods[0], &vec![(0, 1000)], &Vec::new());
    // A year's need is 87,600 units of any of the goods.
    let mut losing = candidate(0, &[(0, 90)]);
    losing.removed = vec![(0, 100)];
    let before = food(&demand).clone();
    assert_eq!(demand.score(&rules, farm, &losing), -115);
    assert_eq!(
        demand.best_food(&rules, farm, &[losing], &[0, 0, 0], |_| true),
        None
    );
    assert_eq!(*food(&demand), before);
    // January's room is 10 × 2,400 × 31 × 100 ‰ = 74,400 kcal. 744 rich fish fill it with 7,440 µg of vitamin D.
    let rich = &farm.methods[1];
    demand.provide_by_month(&rules, rich, &vec![(1, 744)], &Vec::new());
    let before = food(&demand).clone();
    // As many poor fish halve the vitamin D that is eaten: −3,720 of 36,500 is −101,918 millionths, a sixth of it −16,987.
    let poor = candidate(2, &[(2, 744)]);
    assert_eq!(demand.score(&rules, farm, &poor), -16_987);
    assert_eq!(*food(&demand), before);
}

#[test]
fn a_nutrient_counts_up_to_the_buildings_part() {
    let mut rules = rules_of(
        &[
            ("food", 100, 0, NONE),
            ("greens", 100, 0, [10, 0, 0, 0, 0, 0]),
        ],
        &[("food", 1000)],
    );
    with_methods(&mut rules, &[(1, "food"), (1, "greens")]);
    let farm = &rules.buildings[0];
    let mut demand = ten(&rules);
    let plain = || candidate(0, &[(0, 1000)]);
    let greens = || candidate(1, &[(1, 1000)]);
    let first = |demand: &StartDemand| demand.choose(&rules, farm, &[plain(), greens()], &[0, 0]);
    // Alone the building's part is the whole need of 146,000 mg; with half the units, half of what is lacking.
    assert_eq!(food(&demand).part(0), 146_000);
    demand.provide(&rules, &vec![(1, 1460)]);
    demand.begin_building(&rules, 5, 10);
    assert_eq!(food(&demand).part(0), 14_600 + 131_400 / 2);
    assert_eq!(first(&demand), Some(1));
    // Its part filled, the greens are only their calories.
    demand.provide(&rules, &vec![(1, 6570)]);
    assert_eq!(counted(&rules, &demand).nutrients[0], 80_300);
    assert_eq!(
        demand.score(&rules, farm, &greens()),
        demand.score(&rules, farm, &plain())
    );
    assert_eq!(first(&demand), Some(0));
}

#[test]
fn food_counts_up_to_its_one_room_or_to_the_peoples_store() {
    let mut rules = fish_rules();
    let mut demand = ten(&rules);
    let rich = rules.buildings[0].methods[1].clone();
    demand.provide_by_month(&rules, &rich, &vec![(1, 1000)], &Vec::new());
    // 100,000 kcal against January's 74,400, with 10,000 µg of vitamin D beside the sun's.
    let count = counted(&rules, &demand);
    assert_eq!(count.kcal, 74_400);
    assert_eq!(count.nutrients[VITAMIN_D] - food(&demand).sun, 7440);
    assert_eq!(demand.provided_need().0, 74_400);
    // Named by an entry of its own as well as by its class, it is counted in its own entry's room only.
    rules.diet_profiles.insert(
        "peasant".to_owned(),
        BTreeMap::from([
            ("fish".to_owned(), 100),
            ("food".to_owned(), 850),
            ("rich".to_owned(), 50),
        ]),
    );
    let mut demand = ten(&rules);
    demand.provide_by_month(&rules, &rich, &vec![(1, 1)], &Vec::new());
    assert_eq!(counted(&rules, &demand).kcal, 100);
    demand.provide_by_month(&rules, &rich, &vec![(1, 999)], &Vec::new());
    assert_eq!(counted(&rules, &demand).kcal, 37_200);
    // Food that keeps.
    let mut rules = rules_of(
        &[
            ("grain", 100, 0, NONE),
            ("weed", 100, 0, [0, 0, 0, 10, 0, 0]),
        ],
        &[("grain", 1000)],
    );
    // Ten people store 50 of the weed, and more of the grain than they eat in a year.
    rules.goods[1].pop_limit_milli = 5000;
    with_methods(&mut rules, &[(1, "grain"), (1, "weed")]);
    let farm = &rules.buildings[0];
    let mut demand = ten(&rules);
    let weed = candidate(1, &[(1, 40)]);
    let first = demand.score(&rules, farm, &weed);
    demand.provide_by_month(&rules, &farm.methods[1], &weed.output, &Vec::new());
    assert_eq!(counted(&rules, &demand).kcal, 4000);
    // The second level fills the ten that are left, and a third adds nothing.
    assert!((1..first).contains(&demand.score(&rules, farm, &weed)));
    demand.provide_by_month(&rules, &farm.methods[1], &weed.output, &Vec::new());
    assert_eq!(counted(&rules, &demand).kcal, 5000);
    assert_eq!(counted(&rules, &demand).nutrients[3], 500);
    assert_eq!(demand.score(&rules, farm, &weed), 0);
    // Taking a level away leaves the units that are really there.
    demand.provide_by_month(&rules, &farm.methods[1], &Vec::new(), &weed.output);
    assert_eq!(counted(&rules, &demand).kcal, 4000);
    demand.provide_by_month(&rules, &farm.methods[0], &vec![(0, 87_000)], &Vec::new());
    assert_eq!(counted(&rules, &demand).kcal, 8_704_000);
}

#[test]
fn the_food_step_ends_when_the_calories_are_met() {
    let mut rules = rules_of(
        &[
            ("food", 100, 0, NONE),
            ("greens", 100, 0, [10, 0, 0, 0, 0, 0]),
        ],
        &[("food", 1000)],
    );
    with_methods(&mut rules, &[(1, "food"), (1, "greens")]);
    let farm = &rules.buildings[0];
    let mut demand = ten(&rules);
    let candidates = [candidate(0, &[(0, 1)]), candidate(1, &[(1, 1)])];
    demand.provide(&rules, &vec![(0, 87_599)]);
    assert_eq!(demand.choose(&rules, farm, &candidates, &[0, 0]), Some(1));
    demand.provide(&rules, &vec![(0, 1)]);
    // Every vitamin is still short, and nothing is ordered but the food that is there.
    assert_eq!(counted(&rules, &demand).nutrients[0], 0);
    assert_eq!(demand.unmet_needs(), Vec::<usize>::new());
    assert_eq!(demand.choose(&rules, farm, &candidates, &[0, 0]), None);
}

/// A recipe that makes one unit of `good` of each head it butchers.
fn butchers(good: &str) -> Recipe {
    Recipe {
        input: crate::RecipeInput::Butcher("cattle".to_owned()),
        input_units: 1,
        input_denominator: 1,
        extra_inputs: Vec::new(),
        physical_byproducts: Vec::new(),
        work_milli: 1000,
        outputs_milli: BTreeMap::from([(good.to_owned(), 1000)]),
        season: None,
    }
}

#[test]
fn a_raise_adds_a_year_to_all_but_fresh_food_and_is_undone_whole() {
    let mut rules = fish_rules();
    rules.goods[0].vitamin_c_mg = 10;
    let mut weed = rules.goods[0].clone();
    weed.id = "weed".to_owned();
    weed.vitamin_c_mg = 0;
    weed.pop_limit_milli = 5000;
    rules.goods.push(weed);
    with_methods(
        &mut rules,
        &[(1, "food"), (1, "rich"), (1, "poor"), (1, "weed")],
    );
    // Two more fresh goods that no method names as its yearly output: the first comes from butchering a herd, the
    // second, like buttermilk, from neither.
    for id in ["meat", "whey"] {
        let mut good = rules.goods[2].clone();
        good.id = id.to_owned();
        rules.goods.push(good);
    }
    let mut butchering = rules.buildings[0].methods[0].clone();
    butchering.annual_output.clear();
    butchering.recipes = vec![butchers("meat")];
    rules.buildings[0].methods.push(butchering);
    let farm = &rules.buildings[0];
    let mut demand = ten(&rules);
    demand.order = vec![500, 60, 70, 0, 80, 90];
    demand.target_order = demand.order.clone();
    // The building has half the units: its part is 73,000 mg of the vitamin C.
    demand.begin_building(&rules, 5, 10);
    demand.provide(&rules, &vec![(0, 7300)]);
    // Of a food the people store 50 of, 80 are made.
    demand.provide_by_month(&rules, &farm.methods[3], &vec![(3, 80)], &Vec::new());
    assert_eq!(demand.provided_need().0, 735_000);
    let level = candidate(0, &[(0, 876)]);
    assert_eq!(demand.score(&rules, farm, &level), 10_000);
    let before = demand.clone();
    let targets = demand.raise(&rules);
    assert_eq!(demand.target_need().0, 17_520_000);
    assert_eq!(demand.target_order, [1000, 60, 70, 0, 160, 90]);
    // The second store holds the rest of the 80.
    assert_eq!(demand.provided_need().0, 738_000);
    for nutrient in 0..NUTRIENTS {
        assert_eq!(
            food(&demand).target[nutrient],
            2 * food(&before).need[nutrient]
        );
    }
    assert!(food(&demand).sun > 0);
    assert_eq!(
        counted(&rules, &demand).nutrients[VITAMIN_D],
        2 * food(&demand).sun
    );
    assert_eq!(food(&demand).rooms, food(&before).rooms);
    // The part is now 146,000 mg, so the level's 8,760 mg count again: 60,000 millionths, a sixth of it 10,000.
    assert_eq!(food(&demand).part(0), 146_000);
    assert_eq!(demand.score(&rules, farm, &level), 20_000);
    demand.undo(&rules, targets);
    assert_eq!(demand, before);
    // The shipped goods whose order stays: table salt, and every fresh food but beef, pork, mutton and the two milks.
    let rules = shipped();
    let mut held = food(&ten(&rules))
        .unraised
        .iter()
        .map(|good| rules.goods[*good].id.clone())
        .collect::<Vec<_>>();
    held.sort();
    assert_eq!(
        held,
        [
            "bird_game",
            "buttermilk",
            "eels",
            "freshwater_fish",
            "oily_fish",
            "salmon",
            "sea_salt",
            "shellfish",
            "white_fish",
        ]
    );
}

/// A farm of `units` whose methods are the shipped ones of these ids in this order, with `bees` for a
/// very good one-unit method and `field` for a better one of five units: its levels in order with their
/// grounds, and what the opening reports of its shearers.
fn herd_farm(units: u32, methods: &[&str]) -> (Vec<(String, Option<String>)>, Vec<String>) {
    let mut rules = shipped();
    let farm = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    farm.methods = methods
        .iter()
        .map(|id| {
            let (shipped, better) = match *id {
                "bees" => ("beekeeping", Some(("honey", 10_000))),
                "field" => ("mixed_farming", Some(("oats", 20_000))),
                other => (other, None),
            };
            let mut method = farm
                .methods
                .iter()
                .find(|method| method.id == shipped)
                .unwrap()
                .clone();
            if let Some((good, units)) = better {
                method.id = (*id).to_owned();
                method.annual_output.insert(good.to_owned(), units);
            }
            method
        })
        .collect();
    let data = ScenarioEconomy {
        building_forms: BTreeMap::new(),
        stone_built: Vec::new(),
        horses_always: Vec::new(),
        defaults: BTreeMap::from([(
            "ringfort".to_owned(),
            BTreeMap::from([(
                "1".to_owned(),
                StartDefaults {
                    peasants: 500,
                    clergy: 0,
                    labourers: 0,
                    farm_levels: 0,
                    monastery_levels: 0,
                    storehouse_levels: 0,
                    wright_levels: 0,
                },
            )]),
        )]),
        places: BTreeMap::from([(
            "fort".to_owned(),
            StartOverride {
                culture: Some("connachta".to_owned()),
                religion: Some("christianity".to_owned()),
                clergy_religion: Some("christianity".to_owned()),
                farm_units: Some(units),
                ..StartOverride::default()
            },
        )]),
        nobles: BTreeMap::new(),
        opening_contracts: Vec::new(),
    };
    let location = StartLocation {
        id: "fort".to_owned(),
        kind: "ringfort".to_owned(),
        size: 1,
        latitude_e4: LATITUDE,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".to_owned(), 100)]),
            fertility_pm: BTreeMap::from([("pasture".to_owned(), 100_000)]),
            fertile_cells: 100,
            fertile_cells_by_terrain: BTreeMap::from([("pasture".to_owned(), 100)]),
            ..LandCounts::default()
        },
    };
    let start = Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 0,
    };
    let (state, report) =
        build_structural_state(&rules, &data, &[location], start, 1, &BTreeMap::new()).unwrap();
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let levels = state.places[0].buildings[0]
        .level_records
        .iter()
        .map(|record| {
            (
                farm.methods[record.method as usize].id.clone(),
                record.ground.clone(),
            )
        })
        .collect();
    let shearers = report
        .into_iter()
        .filter(|line| line.contains("sheep without shearers"))
        .collect();
    (levels, shearers)
}

#[test]
fn the_herds_and_shearers_are_those_of_levels_shared_evenly() {
    let plain = |id: &str| (id.to_owned(), None);
    let grazing = |id: &str| (id.to_owned(), Some("pasture".to_owned()));
    // Shared evenly, two units go to the two methods before the herd: no herd, and the better method has both.
    assert_eq!(
        herd_farm(2, &["bees", "beekeeping", "cattle_herding"]).0,
        [plain("bees"), plain("bees")]
    );
    // Shared evenly, six units are bees, a herd with its milker, bees, a second herd and bees. The herds stay
    // although the bees are far better for each worker. Cattle bring no butcher (CK-704). The place is short of food
    // and of dairy, and of the honey only what people may hold counts: each herd has its milker, and a third herd
    // takes the last units (CK-715).
    assert_eq!(
        herd_farm(6, &["bees", "cattle_herding", "butchering", "milking"]).0,
        [
            grazing("cattle_herding"),
            plain("milking"),
            grazing("cattle_herding"),
            plain("milking"),
            grazing("cattle_herding"),
            plain("milking"),
        ]
    );
    // Shared evenly, eight units are a field, a beekeeper and a flock with its milker, and the beekeeper gives way
    // to a shearer. The shearer stays although a field takes all that is left.
    let flock = ["sheep_herding", "butchering", "milking", "shearing"];
    let (levels, unshorn) = herd_farm(8, &[&["field", "beekeeping"][..], &flock].concat());
    assert_eq!(
        levels,
        [
            grazing("sheep_herding"),
            plain("milking"),
            plain("shearing"),
            grazing("field"),
        ]
    );
    assert!(unshorn.is_empty());
    // With seven units and no one-unit food the flock has no shearer, today or now, and the report says so.
    let (levels, unshorn) = herd_farm(7, &[&["field"][..], &flock].concat());
    assert_eq!(
        levels,
        [grazing("sheep_herding"), plain("milking"), grazing("field"),]
    );
    assert_eq!(unshorn, ["fort farm: sheep without shearers: no unit left"]);
}

/// The levels of a monastery of `units` with a one-unit method making `small` bushels of oats a year for one
/// worker, and farming, which makes 900 for six and brings the brewer with it if there is a unit for them.
fn monastery_of(units: u32, small: u64) -> Vec<String> {
    let rules = monastery_rules(small);
    staffed_monastery(&rules, units, None).0
}

fn monastery_rules(small: u64) -> Rules {
    let mut rules = shipped();
    let monastery = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "monastery")
        .unwrap();
    monastery
        .methods
        .retain(|method| ["monastic_farming", "monastic_garden", "brewing"].contains(&&*method.id));
    for method in &mut monastery.methods {
        let oats = match &*method.id {
            "monastic_farming" => 900,
            "monastic_garden" => small,
            _ => continue,
        };
        method.resource = "none".to_owned();
        method.byproducts.clear();
        method.annual_output = BTreeMap::from([("oats".to_owned(), oats)]);
    }
    rules
}

/// The levels of a monastery of `units` with these people, or with all it can use, and whom they leave.
fn staffed_monastery(
    rules: &Rules,
    units: u32,
    hands: Option<FreeHands>,
) -> (Vec<String>, Option<FreeHands>) {
    let mut buildings = rules.buildings.iter();
    let monastery = buildings.find(|building| building.id == "monastery");
    let monastery = monastery.unwrap();
    let pops = [make_pop(rules, "peasant", "connachta", "christianity", 1000).unwrap()];
    let mut demand = StartDemand::with_fuel_climate(rules, &pops, 365, 0, LATITUDE).unwrap();
    let site = Site {
        rules,
        building: monastery,
        quality_pm: &crate::FarmlandQuality::uniform(1000),
        culture: Some("connachta"),
        calendar: (768, 9),
    };
    let mut land = LandCounts::default();
    let mut budget = crate::land_claims::LandBudget::new(&land);
    let mut ground = Ground {
        land: &mut land,
        sea: 0,
        budget: Some(&mut budget),
        free: None,
        hands,
    };
    let mut placing = Placing::new(&site, units, &mut ground, None).unwrap();
    placing
        .fill(&site, units, &mut ground, &mut demand, None)
        .unwrap();
    let placed = placing.finish(&site).unwrap();
    let methods = placed
        .level_records
        .iter()
        .map(|record| monastery.methods[record.method as usize].id.clone())
        .collect();
    (methods, ground.hands)
}

#[test]
fn small_levels_tried_against_a_larger_one_use_each_adult_once_and_keep_nobody() {
    let of = |small: u64, labourers: u64| {
        let mut rules = monastery_rules(small);
        let methods = rules
            .buildings
            .iter_mut()
            .flat_map(|kind| &mut kind.methods);
        for garden in methods.filter(|method| method.id == "monastic_garden") {
            garden.jobs[0].pop_types = vec!["labourer".to_owned()];
        }
        let people = |labourers| hands(&rules, &[("clergy", 1), ("labourer", labourers)]);
        let (methods, left) = staffed_monastery(&rules, 5, Some(people(labourers)));
        let left = left.unwrap();
        let labourers = (0..=labourers).find(|labourers| {
            [0, 1].into_iter().any(|clergy| {
                left == hands(&rules, &[("clergy", clergy), ("labourer", *labourers)])
            })
        });
        (methods, labourers.unwrap())
    };
    // Seven labourers: five gardens make 850, and the field 900. The gardens that were tried hold nobody.
    assert_eq!(of(170, 7), (vec!["monastic_farming".to_owned()], 2));
    // Five gardens make 1,000.
    assert_eq!(of(200, 7), (vec!["monastic_garden".to_owned(); 5], 2));
    // Two labourers make 360 in the field and 340 in two gardens. Were they free again after each garden, five would make 850.
    assert_eq!(of(170, 2), (vec!["monastic_farming".to_owned()], 0));
    // And 400 in two gardens.
    assert_eq!(of(200, 2), (vec!["monastic_garden".to_owned(); 2], 0));
}

#[test]
fn a_small_level_does_not_shut_out_a_larger_one_that_adds_more() {
    // The field gives 150 bushels a worker, less than either garden. Five gardens make 850 or 1,000.
    assert_eq!(monastery_of(5, 170), ["monastic_farming"]);
    assert_eq!(monastery_of(5, 200), ["monastic_garden"; 5]);
    // With a sixth unit the field brings the brewer, a seventh worker. Six gardens make 840, though a garden and the
    // field alone would make 1,040.
    assert_eq!(monastery_of(6, 140), ["monastic_farming", "brewing"]);
}

#[test]
fn the_sun_gives_its_vitamin_d_by_latitude() {
    let rules = shipped();
    let sun = |latitude: i32| {
        let pops = [make_pop(&rules, "peasant", "connachta", "christianity", 1000).unwrap()];
        let demand = StartDemand::with_fuel_climate(&rules, &pops, 365, 0, latitude).unwrap();
        let expected = (1_u8..)
            .zip(MONTH_DAYS)
            .map(|(month, days)| {
                let part = food_energy::sun_millionths(&rules.food_energy, latitude, month);
                1000 * 10 * u128::from(days) * u128::try_from(part.unwrap()).unwrap() / 1_000_000
            })
            .sum::<u128>();
        assert_eq!(counted(&rules, &demand).nutrients[VITAMIN_D], expected);
        expected
    };
    // Full from May to August and half in April and September: 153 whole days of ten micrograms.
    assert_eq!(sun(LATITUDE), 1_530_000);
    assert!(sun(300_000) > sun(LATITUDE));
}

#[test]
fn clonards_first_fisher_and_first_garden_have_the_specs_scores() {
    let rules = shipped();
    let pops = [("peasant", 600), ("clergy", 104), ("labourer", 80)]
        .map(|(kind, people)| make_pop(&rules, kind, "connachta", "christianity", people).unwrap());
    let mut demand = StartDemand::with_fuel_climate(&rules, &pops, 365, 0, LATITUDE).unwrap();
    demand.begin_building(&rules, 50, 200);
    let monastery = rules
        .buildings
        .iter()
        .find(|building| building.id == "monastery")
        .unwrap();
    let land = LandCounts {
        river: true,
        ..LandCounts::default()
    };
    let candidates = level_candidates(
        &rules,
        monastery,
        &land,
        0,
        &crate::FarmlandQuality::uniform(1000),
        &vec![0; monastery.methods.len()],
        Some(&crate::land_claims::LandBudget::new(&land)),
        50,
        &[],
        Some("connachta"),
        (768, 9),
        None,
    )
    .unwrap();
    let scored = |id: &str| {
        let candidate = candidates
            .iter()
            .find(|candidate| monastery.methods[candidate.index].id == id)
            .unwrap();
        let mut after = demand.clone();
        after.provide_by_month(
            &rules,
            &monastery.methods[candidate.index],
            &candidate.output,
            &candidate.removed,
        );
        let (before, after) = (counted(&rules, &demand), counted(&rules, &after));
        let need = food(&demand).need;
        let shares: [i128; NUTRIENTS] = std::array::from_fn(|nutrient| {
            share(
                before.nutrients[nutrient],
                after.nutrients[nutrient],
                food(&demand).part(nutrient),
                need[nutrient],
            )
        });
        (
            share(before.kcal, after.kcal, u128::MAX, demand.food_need()),
            shares,
            demand.score(&rules, monastery, candidate),
            job_places(&monastery.methods[candidate.index]),
        )
    };
    assert_eq!(demand.food_need(), 686_784_000);
    assert_eq!(food(&demand).sun, 1_199_520);
    assert_eq!(
        scored("river_fishing"),
        (5469, [0, 32_618, 4409, 4984, 67_170, 18_381], 26_729, 2)
    );
    assert_eq!(
        scored("monastic_garden"),
        (611, [36_692, 4193, 3354, 279, 0, 3145], 8554, 1)
    );
}
