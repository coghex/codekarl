//! CK-495: straw, brushwood and hewn timber, and the wright's workshop that hews them.
//!
//! Straw is a by-product of the grain harvest at one and a half times the grain's weight, from the exact yield; brushwood is a fixed
//! by-product of land work in the hardwood season; hewn timber is made by wrights from hardwood.

use std::path::Path;

use super::tests::{
    farm_with, flatten_pasture, level, set_monastery_staffing, shipped_production_fixture,
    stock_fixture_upkeep, sync_levels, two_method_staffing_fixture,
};
use super::*;

/// The shipped production fixture with every building's upkeep stocked, so that no level is short of its tools (CK-454).
fn production_fixture(rules: &Rules) -> EconomyState {
    let mut state = shipped_production_fixture(rules);
    for building in &mut state.places[0].buildings {
        stock_fixture_upkeep(rules, building);
    }
    state
}

fn shipped() -> Rules {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    flatten_pasture(&mut rules);
    rules
}

fn at(month: u8) -> Date {
    Date {
        year: 768,
        month,
        day: 1,
        hour: 12,
    }
}

fn good_at(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|good| good.id == id).unwrap()
}

/// The units a good's carry holds in its method, as a fraction of a whole unit: the carry over the unit it is bounded by.
fn carried(
    rules: &Rules,
    state: &EconomyState,
    building: usize,
    method: usize,
    id: &str,
) -> (u128, u128) {
    let place = &state.places[0];
    let building = &place.buildings[building];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .unwrap();
    let pools = building_job_pools(definition, &working_method_levels(building).unwrap()).unwrap();
    let (_, positions) = good_staffing(
        &definition.methods[method],
        id,
        &pools,
        &vec![0; pools.len()],
        1,
    )
    .unwrap();
    let reference = if definition.methods[method].resource == "usable_land" {
        u128::from(reduced_ratio(rules.fertility_reference_pm, rules.fertility_reference_pm).1)
    } else {
        1
    };
    (
        building.production_carries[method][good_at(rules, id)],
        u128::from(positions) * 12_000_000_000 * reference,
    )
}

/// The carry a level holds of a good made of the weight of its grain, exactly, as a numerator and a denominator.
fn level_carried(
    _rules: &Rules,
    state: &EconomyState,
    building: usize,
    record: usize,
    id: &str,
) -> (num_bigint::BigInt, num_bigint::BigInt) {
    let record = &state.places[0].buildings[building].level_records[record];
    let value = recipe::fraction_value(record.byproduct_carries.get(id)).unwrap();
    (value.numer().clone(), value.denom().clone())
}

/// A farm level that harvests 300 bushels of oats in September also makes 261 trusses of straw (21.75 kg of straw a bushel over 25 kg a
/// truss) at the same payday, and none in any other month; its barley, 21.8 kg a bushel, makes 1.308 trusses a bushel.
#[test]
fn a_farms_straw_is_one_and_a_half_times_the_weight_of_its_grain_at_the_same_payday() {
    for (grain, annual, straw, carry) in [("oats", 300_u64, 261_u64, 0_u128), ("barley", 50, 65, 4)]
    {
        let mut rules = shipped();
        let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        farm.methods[0].annual_output = BTreeMap::from([(grain.to_owned(), annual)]);
        farm.methods[0].score_share_pm = BTreeMap::from([(grain.to_owned(), 1000)]);
        let mut state = production_fixture(&rules);
        let (grain_index, straw_index) = (good_at(&rules, grain), good_at(&rules, "straw"));
        for month in 1..=12 {
            let ledger = run_monthly_production(&rules, &mut state, at(month)).unwrap();
            let (expected_grain, expected_straw) =
                if month == 9 { (annual, straw) } else { (0, 0) };
            assert_eq!(
                ledger.produced[grain_index], expected_grain,
                "{grain}, month {month}"
            );
            assert_eq!(
                ledger.produced[straw_index], expected_straw,
                "{grain} straw, month {month}"
            );
        }
        // Oats: 300 x 14.5 x 1.5 / 25 = 261 trusses, nothing carried. Barley: 50 x 21.8 x 1.5 / 25 = 65.4 trusses: 65 made and four
        // tenths carried.
        let (kept, unit) = level_carried(&rules, &state, 0, 0, "straw");
        assert_eq!(
            kept * 10,
            unit * carry,
            "{grain}: the carried tenths of a truss"
        );
    }
}

/// A monastic level whose exact September harvest is 10.4 bushels of oats and 2.6 of barley (annual outputs of 104 and 26 on ground that
/// suits a tenth of them) makes its straw from the exact kilograms, before the grain is rounded to whole bushels: (10.4 x 14.5 + 2.6 x
/// 21.8) x 1.5 = 311.22 kg, 12.4488 trusses of 25 kg: 12 made and 0.4488 carried.
#[test]
fn a_mixed_harvests_straw_is_made_from_its_exact_kilograms_and_keeps_its_own_carry() {
    let (mut rules, mut state) = two_method_staffing_fixture(1000);
    let monastery = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "monastery")
        .unwrap();
    monastery.methods[0].annual_output =
        BTreeMap::from([("oats".to_owned(), 104), ("barley".to_owned(), 26)]);
    monastery.methods[0].score_share_pm =
        BTreeMap::from([("oats".to_owned(), 800), ("barley".to_owned(), 200)]);
    monastery.methods[0].made_by = BTreeMap::from([
        ("oats".to_owned(), "field_hands".to_owned()),
        ("barley".to_owned(), "field_hands".to_owned()),
    ]);
    // The fixture harvests in the spring; the case is the September harvest.
    rules.seasons.insert(
        "grain".to_owned(),
        vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0],
    );
    let table = rules.suitability.get_mut("pasture").unwrap();
    table.insert("oats".to_owned(), 100);
    table.insert("barley".to_owned(), 100);
    let (oats, barley, straw) = (
        good_at(&rules, "oats"),
        good_at(&rules, "barley"),
        good_at(&rules, "straw"),
    );
    for month in 1..=9 {
        let ledger = run_monthly_production(&rules, &mut state, at(month)).unwrap();
        if month == 9 {
            assert_eq!(
                (
                    ledger.produced[oats],
                    ledger.produced[barley],
                    ledger.produced[straw]
                ),
                (10, 2, 12),
                "the grain rounded down, the straw from the exact yield"
            );
        } else {
            assert_eq!(ledger.produced[straw], 0, "month {month}");
        }
    }
    let (kept, unit) = level_carried(&rules, &state, 1, 0, "straw");
    assert_eq!(kept * 10_000, unit * 4488, "0.4488 of a truss carried");
}

/// A monastic level with monks but no field hands makes no grain in September, and so no straw, though its monks make their own goods.
#[test]
fn without_field_hands_there_is_no_grain_and_no_straw() {
    let (rules, mut state) = two_method_staffing_fixture(1000);
    set_monastery_staffing(&mut state, 0, 7, 0, 0);
    let (oats, straw) = (good_at(&rules, "oats"), good_at(&rules, "straw"));
    for month in 1..=12 {
        let ledger = run_monthly_production(&rules, &mut state, at(month)).unwrap();
        assert_eq!(ledger.produced[oats], 0, "month {month}");
        assert_eq!(ledger.produced[straw], 0, "month {month}");
    }
}

/// The three goods, their classes and their categories (CK-495 section 1): brushwood is of the raw-wood class and the fuel class and
/// in the fuel category, and supplies fuel only; hardwood stays in `wood` and is also in `roundwood`, which brushwood is not; straw and
/// hewn timber are in the new `building materials` category; every culture knows all three.
#[test]
fn the_new_goods_have_their_classes_and_categories() {
    let rules = shipped();
    let good = |id: &str| &rules.goods[good_at(&rules, id)];
    let (brushwood, hardwood, straw, timber) = (
        good("brushwood"),
        good("hardwood"),
        good("straw"),
        good("hewn_timber_hard"),
    );
    assert_eq!(brushwood.tags, ["wood", "fuel"]);
    assert_eq!(brushwood.category, "fuel");
    assert_eq!(
        brushwood.category_supplied("fuel", 4),
        1000,
        "four faggots are a load's worth of a quarter each"
    );
    assert_eq!(
        brushwood.category_supplied("wood", 100),
        0,
        "brushwood is raw wood but supplies none of the wood a vehicle's inputs read"
    );
    assert_eq!(
        hardwood.tags,
        ["wood", "fuel", "roundwood", "tools", "container"]
    );
    assert_eq!(hardwood.category, "fuel");
    assert_eq!(hardwood.category_supplied("wood", 1), 1000);
    assert!(!brushwood.tags.iter().any(|tag| tag == "roundwood"));
    assert_eq!(
        (straw.category.as_str(), &straw.tags[..]),
        ("building_materials", &["straw".to_owned()][..])
    );
    assert_eq!(
        (timber.category.as_str(), &timber.tags[..]),
        ("building_materials", &["timber".to_owned()][..])
    );
    assert!(
        rules
            .categories
            .iter()
            .any(|category| category.id == "building_materials" && category.parent.is_none())
    );
    for (id, unit, weight, volume, price, cap) in [
        ("straw", "truss", 25_000, 250_000, 3, 4_000),
        ("brushwood", "faggot", 15_000, 100_000, 2, 20_000),
        ("hewn_timber_hard", "beam", 70_000, 100_000, 40, 2_000),
    ] {
        let item = good(id);
        assert_eq!(
            (
                item.unit.as_str(),
                item.weight_g,
                item.volume_ml,
                item.base_price,
                item.pop_limit_milli
            ),
            (unit, weight, volume, price, cap),
            "{id}"
        );
        assert!(item.stacked_outside, "{id} is stacked outside");
    }
    assert_eq!(
        rules.seasons["brushwood"], rules.seasons["hardwood"],
        "brushwood follows the hardwood season"
    );
    // Every culture knows all three at the start (CK-462).
    assert!(!rules.culture_goods.is_empty());
    for (culture, defaults) in &rules.culture_goods {
        for id in ["straw", "brushwood", "hewn_timber_hard"] {
            assert!(
                defaults.known.iter().any(|known| known == id),
                "the culture {culture} knows {id}"
            );
        }
    }
}

/// Brushwood is a fixed by-product of the methods that work land or shore (CK-495 section 3): 3,000 faggots a year a level from
/// woodcutting, 270 from the farming methods, 70 of driftwood from shore gathering, 35 from turf cutting, and none from herding, the
/// fisheries or the processors.
#[test]
fn brushwood_is_made_by_the_methods_of_land_and_shore_and_by_no_other() {
    let rules = shipped();
    for building in &rules.buildings {
        for method in &building.methods {
            let expected = match method.id.as_str() {
                "wood_focus" => Some(3000),
                "mixed_farming" | "monastic_farming" | "nunnery_farming" | "demesne_farming" => {
                    Some(270)
                }
                "shore_gathering" => Some(70),
                "turf_cutting" => Some(35),
                _ => None,
            };
            assert_eq!(
                method.byproducts.get("brushwood").copied(),
                expected,
                "{}.{}",
                building.id,
                method.id
            );
            // A method that names who makes each of its goods names who makes its faggots too, and never a manager.
            if expected.is_some() && !method.made_by.is_empty() {
                let job = method.made_by.get("brushwood").unwrap_or_else(|| {
                    panic!("{}.{} names no brushwood job", building.id, method.id)
                });
                assert!(
                    method
                        .jobs
                        .iter()
                        .any(|item| item.id == *job && !item.manager),
                    "{}.{}",
                    building.id,
                    method.id
                );
            }
            if method.herding.is_some() || !method.recipes.is_empty() && building.id != "wright" {
                assert!(
                    method.byproducts.is_empty(),
                    "{} makes no by-product",
                    method.id
                );
            }
        }
    }
}

/// What the farm of the fixture made in its last payday of one good.
fn farm_made(state: &EconomyState, good: usize) -> u64 {
    state.places[0].buildings[0]
        .last_made
        .get(good)
        .copied()
        .unwrap_or(0)
}

/// A woodcutting level makes its 3,000 faggots a year in the hardwood season, 750 a month from November to February, alongside the
/// hardwood; a farm level makes 270 in the same months (67 and 68 faggots in turn, the half a faggot carried).
#[test]
fn a_woodcutting_level_makes_3000_faggots_in_the_cutting_months_and_a_farm_level_270() {
    let rules = shipped();
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let (method_index, method) = farm
        .methods
        .iter()
        .enumerate()
        .find(|(_, method)| method.id == "wood_focus")
        .unwrap();
    let mut land = LandCounts {
        land_cells: BTreeMap::from([("forest".to_owned(), method.cells_per_level.unwrap())]),
        ..LandCounts::default()
    };
    let assignment = assign_building_levels(
        &rules,
        farm,
        1,
        &mut land,
        &mut 0,
        &mut StartDemand::fixture(&rules, 0, 100_000_000),
        1000,
    )
    .unwrap();
    assert_eq!(assignment.method_levels[method_index], 1);
    let mut state = production_fixture(&rules);
    let building = &mut state.places[0].buildings[0];
    building.method_levels = assignment.method_levels;
    building.level_records = assignment.level_records;
    building.method_suitability = assignment.method_suitability;
    building.herd_grazing_sums = assignment.herd_grazing_sums;
    let (hardwood, brushwood) = (good_at(&rules, "hardwood"), good_at(&rules, "brushwood"));
    let mut total = 0;
    for month in 1..=12 {
        run_monthly_production_with_quality(
            &rules,
            &mut state,
            at(month),
            &BTreeMap::from([("fixture".to_owned(), 1000)]),
        )
        .unwrap();
        eprintln!(
            "DBG month {month} hardwood {} brushwood {}",
            farm_made(&state, hardwood),
            farm_made(&state, brushwood)
        );
        let cutting = [11, 12, 1, 2].contains(&month);
        // The cutters keep back a unit of the January hardwood for their own tools (CK-454).
        assert_eq!(
            farm_made(&state, hardwood),
            match (cutting, month) {
                (false, _) => 0,
                (true, 1) => 749,
                (true, _) => 750,
            },
            "month {month}"
        );
        assert_eq!(
            farm_made(&state, brushwood),
            if cutting { 750 } else { 0 },
            "month {month}"
        );
        total += farm_made(&state, brushwood);
    }
    assert_eq!(total, 3000);

    // A farm level, fully staffed: 270 faggots a year, 67 and 68 in turn in the same months.
    let mut state = production_fixture(&rules);
    let mut year = Vec::new();
    for month in 1..=12 {
        run_monthly_production(&rules, &mut state, at(month)).unwrap();
        year.push(farm_made(&state, brushwood));
    }
    assert_eq!(year, [67, 68, 0, 0, 0, 0, 0, 0, 0, 0, 67, 68]);
    assert_eq!(year.iter().sum::<u64>(), 270);
}

/// Brushwood is a fuel like the others (CK-495 section 1.2): the cheapest per unit of fuel at base prices (8 for a thousand units, against
/// peat's 8.57 and hardwood's 10), counted and spared by the accepted fuel rules, and no part of the `wood` category a vehicle's inputs
/// read. A pop whose fuel is held in hardwood alone may hold no brushwood: nothing asks it to.
#[test]
fn brushwood_is_burnt_and_spared_with_the_other_fuels_and_builds_no_cart() {
    let rules = shipped();
    let prices: Vec<u64> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let (brushwood, peat, hardwood) = (
        good_at(&rules, "brushwood"),
        good_at(&rules, "peat"),
        good_at(&rules, "hardwood"),
    );
    assert_eq!(
        fuel::fuel_ranking(&rules, &prices, false).unwrap(),
        [brushwood, peat, hardwood],
        "the cheapest fuel per unit of heat first"
    );
    let mut stock = vec![0; rules.goods.len()];
    stock[hardwood] = 2;
    stock[brushwood] = 8;
    assert_eq!(
        fuel::fuel_holding(&rules, &stock, 0).unwrap(),
        2 * 1000 + 8 * 250,
        "a faggot is a quarter of a load of fuel"
    );
    // Held above a target of 3,000, the dearest is spared first: the hardwood load that lifts the holding clear of the target, and no
    // faggot while the holding stands at the target.
    let spare = fuel::fuel_spare(&rules, &stock, 0, 3000, &prices).unwrap();
    assert_eq!((spare[hardwood], spare[peat], spare[brushwood]), (1, 0, 0));
    // The pop that holds hardwood alone and enough of it has no want of brushwood.
    let mut hardwood_only = vec![0; rules.goods.len()];
    hardwood_only[hardwood] = 5;
    assert!(fuel::fuel_holding(&rules, &hardwood_only, 0).unwrap() >= 3000);
    let spare = fuel::fuel_spare(&rules, &hardwood_only, 0, 3000, &prices).unwrap();
    assert_eq!((spare[hardwood], spare[brushwood]), (2, 0));
    // Carts are never built of brushwood: hardwood alone supplies the `wood` category.
    let suppliers: Vec<&str> = rules
        .goods
        .iter()
        .filter(|good| good.category_supplied("wood", 1) > 0)
        .map(|good| good.id.as_str())
        .collect();
    assert_eq!(suppliers, ["hardwood"]);
}

/// A wright's workshop of `levels` levels added to the fixture's place, with `wrights` of its peasant pop employed in it.
fn add_wright(rules: &Rules, state: &mut EconomyState, levels: u32, wrights: u64) -> usize {
    let place = &mut state.places[0];
    let mut building = wright_workshop(rules, place.pops.len(), levels, None).unwrap();
    let entry = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("wrights".to_owned(), wrights)]),
        workers: wrights,
    };
    for (index, pop) in place.pops.iter_mut().enumerate() {
        if index == 0 {
            pop.workers += wrights;
            pop.employment.push(entry.clone());
        } else {
            pop.employment.push(Employment::default());
        }
    }
    building.employment[0] = entry;
    place.buildings.push(building);
    place.buildings.len() - 1
}

/// The job and the method of the wright's workshop (CK-495 section 4): 4 places a level, men first and women at most a tenth (CK-456),
/// peasants and labourers, a workshop of 100 m² a level that houses nobody and keeps no herd.
#[test]
fn the_wrights_workshop_is_a_footprint_and_a_job_and_a_recipe() {
    let rules = shipped();
    let wright = rules.buildings.iter().find(|b| b.id == "wright").unwrap();
    assert_eq!(wright.methods.len(), 1);
    let hewing = &wright.methods[0];
    assert_eq!((hewing.id.as_str(), hewing.size_units), ("hewing", 5));
    let job = &hewing.jobs[0];
    assert_eq!(
        (job.id.as_str(), job.places, job.manager),
        ("wrights", 4, false)
    );
    assert_eq!(job.pop_types, ["peasant", "labourer"]);
    assert_eq!(job.wage_weight_pm, 1000);
    let shares = |shares: &Option<SexShares>| shares.as_ref().map(|s| (s.women, s.men));
    assert_eq!(shares(&job.sex_target), Some((0, 1000)));
    assert_eq!(shares(&job.sex_max), Some((100, 1000)));
    assert_eq!(
        rules.footprint_m2_per_unit["wright"] * i64::from(hewing.size_units),
        100
    );
    assert_eq!(rules.housing_milli_per_unit["wright"], 0);
    assert!(wright.herds.is_empty() && wright.land_per_level == 0);
    assert_eq!(hewing.recipes.len(), 1);
    assert_eq!(
        hewing.recipes[0].input,
        RecipeInput::Good("hardwood".to_owned()),
        "hewing takes the good hardwood in this slice, and the roundwood class when CK-497 gives recipes class inputs"
    );
}

/// A level with four staffed wrights, enough hardwood and its upkeep supplied makes 300 beams (30 m³) and 750 faggots in a 30-day month
/// from 750 loads, the recipe debiting exactly the 750 loads and the upkeep drawing its own tools beside them; with no hardwood it makes
/// nothing. A workshop whose stock is only the loads the recipe opens first has no tools left for its upkeep and makes four fifths of
/// that (the tool shortage factor of CK-454), 240 beams and 600 faggots.
#[test]
fn a_wright_level_hews_300_beams_and_750_faggots_from_750_loads_in_a_month_and_nothing_without_hardwood()
 {
    for (loads, upkeep) in [(750_u64, true), (750, false), (0, false)] {
        let rules = shipped();
        let mut state = production_fixture(&rules);
        let workshop = add_wright(&rules, &mut state, 1, 4);
        let (hardwood, beams, faggots) = (
            good_at(&rules, "hardwood"),
            good_at(&rules, "hewn_timber_hard"),
            good_at(&rules, "brushwood"),
        );
        state.places[0].buildings[workshop].stock[hardwood] = loads;
        if upkeep {
            // The upkeep stock is its own, beside the loads the recipe opens.
            let stock = &mut state.places[0].buildings[workshop].stock;
            stock[hardwood] += 20;
            stock[good_at(&rules, "hemp")] += 50;
        }
        // May's payday settles April, a month of thirty days.
        run_monthly_production(&rules, &mut state, at(5)).unwrap();
        let building = &state.places[0].buildings[workshop];
        let made = |good: usize| building.last_made.get(good).copied().unwrap_or(0);
        match (loads, upkeep) {
            (750, true) => {
                assert_eq!((made(beams), made(faggots)), (300, 750));
                // 770 loads in the stock: the recipe opens exactly its 750, the upkeep opens one more for its tools and uses 33 thousandths
                // of it, and 19 are left beside the 967 thousandths waiting in the pantry.
                assert_eq!(building.stock[hardwood], 19);
                assert_eq!(
                    building.recipe_state.pantry_milli.get("hardwood"),
                    Some(&967)
                );
            }
            (750, false) => {
                assert_eq!((made(beams), made(faggots)), (240, 600), "short of tools");
            }
            _ => assert_eq!(
                (made(beams), made(faggots)),
                (0, 0),
                "no hardwood, no timber"
            ),
        }
    }
}

/// A fixture place with a wright's workshop of one level whose four wrights are three of the peasant pop (slot 0) and one of the labourer
/// pop (slot 2), with `loads` of hardwood in its stock.
fn workshop_place(rules: &Rules, loads: u64) -> (EconomyState, usize) {
    let mut state = shipped_production_fixture(rules);
    add_wright(rules, &mut state, 1, 3);
    let place = &mut state.places[0];
    // The workshop stands alone in its place.
    let building = place.buildings.pop().unwrap();
    place.buildings = vec![building];
    for pop in &mut place.pops {
        let entry = pop.employment.pop().unwrap();
        pop.employment = vec![entry];
    }
    let workshop = 0;
    place.pops[2].workers += 1;
    let entry = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("wrights".to_owned(), 1)]),
        workers: 1,
    };
    place.buildings[workshop].employment[2] = entry.clone();
    place.pops[2].employment[workshop] = entry;
    place.buildings[workshop].stock[good_at(rules, "hardwood")] = loads;
    // The wrights work for nothing, so that the profit of a level is that of its recipe.
    place.buildings[workshop].wage_offers = BTreeMap::from([("wrights".to_owned(), 0)]);
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    (state, workshop)
}

/// A workshop's owners are the pops that work it, by their employed wrights (CK-495 section 4.3): wrights of two pops, 3 and 1, own it
/// in shares of 750 and 250 per mille.
#[test]
fn a_wright_workshop_is_owned_by_its_wrights_pops_in_the_shares_of_their_employed_wrights() {
    let rules = shipped();
    let (mut state, workshop) = workshop_place(&rules, 0);
    let place = &mut state.places[0];
    assert_eq!(
        resolve_owner_shares(place, workshop).unwrap(),
        [750, 0, 250]
    );
}

/// With hardwood priced above what its timber and chips fetch (2.5 loads cost more than a beam and its 2.5 faggots) the level's profit is
/// below nothing and it pauses; the owners saved at the pause stay its owners through a reload and when it resumes. A shop that merely
/// has no hardwood makes nothing and keeps working, at no profit.
#[test]
fn a_loss_pauses_the_workshop_and_keeps_its_owners_while_no_hardwood_does_not_pause_it() {
    let rules = shipped();
    let hardwood = good_at(&rules, "hardwood");
    // No hardwood: the level is not paused.
    let (mut state, workshop) = workshop_place(&rules, 0);
    switching::monthly_pause(&rules, &mut state.places[0], 5, 1000).unwrap();
    assert!(!state.places[0].buildings[workshop].level_records[0].paused);
    assert!(state.places[0].buildings[workshop].paused_owners.is_empty());
    // Hardwood at a price above the output's value: paused, and the shares kept.
    let (mut state, workshop) = workshop_place(&rules, 750);
    state.places[0].prices_milli[hardwood] = 100_000;
    switching::monthly_pause(&rules, &mut state.places[0], 5, 1000).unwrap();
    let building = &state.places[0].buildings[workshop];
    assert!(
        building.level_records[0].paused,
        "the level pauses at a loss"
    );
    assert_eq!(building.paused_owners, BTreeMap::from([(0, 750), (2, 250)]));
    assert_eq!(
        building
            .employment
            .iter()
            .map(|entry| entry.workers)
            .sum::<u64>(),
        0
    );
    // A reload keeps them.
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(
        loaded.places[0].buildings[workshop].paused_owners,
        BTreeMap::from([(0, 750), (2, 250)])
    );
    validate_level_records(&rules, &BTreeMap::new(), &loaded).unwrap();
    // The price falls and the level resumes, with its owners kept until a new hire.
    let place = &mut state.places[0];
    place.prices_milli[hardwood] = 10_000;
    switching::monthly_pause(&rules, place, 5, 1000).unwrap();
    let building = &state.places[0].buildings[workshop];
    assert!(
        !building.level_records[0].paused,
        "the level resumes when it pays"
    );
    assert_eq!(building.paused_owners, BTreeMap::from([(0, 750), (2, 250)]));
}

/// The workshop of `workshop_place` with nobody hired to it, as the opening leaves an authored workshop.
fn unstaffed_workshop(rules: &Rules) -> (EconomyState, usize) {
    let (mut state, workshop) = workshop_place(rules, 10);
    let place = &mut state.places[0];
    for pop in &mut place.pops {
        pop.workers = pop.workers.saturating_sub(pop.employment[workshop].workers);
        pop.employment[workshop] = Employment::default();
    }
    place.buildings[workshop].employment = vec![Employment::default(); place.pops.len()];
    (state, workshop)
}

/// An authored workshop nobody was hired to at the opening saves an opening owner, the place's largest peasant pop (with no peasant pop,
/// its largest labourer pop; with neither it is abandoned). The opening owner is its sole owner while it has no wright, and survives a
/// save and reload; the first hire clears it for good, and the shares are those of the wrights' pops, 750 and 250 per mille.
#[test]
fn an_unstaffed_workshops_opening_owner_survives_a_reload_and_the_first_hire_clears_it() {
    let rules = shipped();
    let (mut state, workshop) = unstaffed_workshop(&rules);
    let place = &mut state.places[0];
    assign_opening_owners(&place.pops, &mut place.buildings);
    assert_eq!(
        place.buildings[workshop].opening_owner,
        Some(0),
        "the largest peasant pop"
    );
    assert!(!place.buildings[workshop].abandoned);
    assert_eq!(
        resolve_owner_shares(place, workshop).unwrap(),
        [1000, 0, 0],
        "its sole owner"
    );
    // A save and reload keep it.
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded.places[0].buildings[workshop].opening_owner, Some(0));
    validate_level_records(&rules, &BTreeMap::new(), &loaded).unwrap();
    // The first hires: three of the peasant pop and one of the labourer pop.
    let place = &mut state.places[0];
    assign_job(place, workshop, 0, "wrights", 3).unwrap();
    assign_job(place, workshop, 2, "wrights", 1).unwrap();
    let building = &place.buildings[workshop];
    assert_eq!(
        building.opening_owner, None,
        "the first hire clears it for good"
    );
    assert_eq!(
        resolve_owner_shares(place, workshop).unwrap(),
        [750, 0, 250]
    );
    // With no peasant pop the largest labourer pop; with neither, the workshop is abandoned.
    let (mut state, workshop) = unstaffed_workshop(&rules);
    let place = &mut state.places[0];
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    assign_opening_owners(&place.pops, &mut place.buildings);
    assert_eq!(
        place.buildings[workshop].opening_owner,
        Some(2),
        "the largest labourer pop"
    );
    let (mut state, workshop) = unstaffed_workshop(&rules);
    let place = &mut state.places[0];
    for index in [0, 2] {
        place.pops[index].workers = 0;
        place.pops[index].dependents = 0;
    }
    assign_opening_owners(&place.pops, &mut place.buildings);
    assert_eq!(place.buildings[workshop].opening_owner, None);
    assert!(place.buildings[workshop].abandoned);
}

/// The opening owner whose pop reaches no people before any hire is cleared that day and the workshop becomes abandoned, with its stock
/// kept; a new pop later filling the same slot does not become its owner; the first hire clears the abandonment and the hired wrights'
/// pops own it.
#[test]
fn an_opening_owner_that_dies_out_leaves_the_workshop_abandoned_and_a_new_pop_does_not_revive_it() {
    let rules = shipped();
    let hardwood = good_at(&rules, "hardwood");
    let (mut state, workshop) = unstaffed_workshop(&rules);
    let place = &mut state.places[0];
    assign_opening_owners(&place.pops, &mut place.buildings);
    assert_eq!(place.buildings[workshop].opening_owner, Some(0));
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    assert_eq!(resolve_owner_shares(place, workshop).unwrap(), [0, 0, 0]);
    let building = &place.buildings[workshop];
    assert_eq!(
        building.opening_owner, None,
        "cleared the day its pop has no people"
    );
    assert!(building.abandoned);
    assert_eq!(building.stock[hardwood], 10, "its stock is kept");
    // A new pop fills slot 0 later: it is not the owner.
    place.pops[0].workers = 4;
    assert_eq!(resolve_owner_shares(place, workshop).unwrap(), [0, 0, 0]);
    assert_eq!(place.buildings[workshop].opening_owner, None);
    // The first hire clears the abandonment, and the hired wrights' pops own it.
    assign_job(place, workshop, 2, "wrights", 1).unwrap();
    let building = &place.buildings[workshop];
    assert!(!building.abandoned);
    assert_eq!(resolve_owner_shares(place, workshop).unwrap(), [0, 0, 1000]);
}

/// Brushwood is made by the work of the method that yields it (review 1 of CK-495): a monastery's farming level makes its faggots with
/// its field hands whatever the fishermen of its fishery do, and a fishery nobody works makes none; a fully staffed fishery makes its own.
#[test]
fn a_methods_brushwood_is_staffed_by_the_methods_own_job_and_an_unstaffed_method_makes_none() {
    let (mut rules, mut state) = two_method_staffing_fixture(1000);
    let monastery = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "monastery")
        .unwrap();
    // The shipped data names each method's producing job for its brushwood, as the fixture has done for its grain and its fish.
    monastery.methods[0]
        .made_by
        .insert("brushwood".into(), "field_hands".into());
    monastery.methods[1]
        .made_by
        .insert("brushwood".into(), "fishermen".into());
    assert_eq!(monastery.methods[0].byproducts["brushwood"], 270);
    // The fixture's second method is a plain fishery with the job of its own; it makes 70 faggots a year for the case.
    monastery.methods[1].byproducts = BTreeMap::from([("brushwood".to_owned(), 70)]);
    let brushwood = good_at(&rules, "brushwood");
    let first = state.clone();

    // Five field hands and nobody at the fishery: only the farming level makes faggots, 270 a year in a quarter of it a month.
    run_monthly_production(&rules, &mut state, at(1)).unwrap();
    let building = &state.places[0].buildings[1];
    assert_eq!(building.last_made[brushwood], 67);
    assert_eq!(building.production_carries[1][brushwood], 0);
    let (carry, unit) = carried(&rules, &state, 1, 0, "brushwood");
    assert_eq!((carry * 2, unit), (unit, unit), "half a faggot carried");

    // Five of each: the fishery makes its own 70 a year, 17 and a half of them a month, on top.
    let mut state = first;
    set_monastery_staffing(&mut state, 0, 7, 0, 10);
    run_monthly_production(&rules, &mut state, at(1)).unwrap();
    let building = &state.places[0].buildings[1];
    assert_eq!(building.last_made[brushwood], 67 + 17);
    let (carry, unit) = carried(&rules, &state, 1, 1, "brushwood");
    assert_eq!((carry * 2, unit), (unit, unit), "half a faggot carried");
}

/// Straw has a fractional carry of its own on every level (review 1 of CK-495). Two mature monastic levels that harvest exactly one bushel
/// of oats each in September (an annual 10 on ground that suits a tenth of it) make 0.87 of a truss each (14.5 kg a bushel at one and a
/// half over 25 kg): no truss that payday and 0.87 carried by each level, which a reload keeps. The pooled 1.74 would have made a truss
/// and carried 0.74. The next September each makes a truss (0.87 + 0.87 = 1.74) and carries 0.74.
#[test]
fn each_level_keeps_its_own_straw_carry_through_a_reload() {
    let (mut rules, mut state) = two_method_staffing_fixture(1000);
    let monastery = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "monastery")
        .unwrap();
    monastery.methods[0].annual_output = BTreeMap::from([("oats".to_owned(), 10)]);
    monastery.methods[0].score_share_pm = BTreeMap::from([("oats".to_owned(), 1000)]);
    monastery.methods[0].made_by = BTreeMap::from([("oats".to_owned(), "field_hands".to_owned())]);
    rules.seasons.insert(
        "grain".to_owned(),
        vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0],
    );
    rules
        .suitability
        .get_mut("pasture")
        .unwrap()
        .insert("oats".to_owned(), 100);
    {
        let building = &mut state.places[0].buildings[1];
        building.levels = 2;
        building.method_levels = vec![2, 0];
    }
    sync_levels(&rules, &mut state.places[0].buildings[1]);
    set_monastery_staffing(&mut state, 0, 7, 0, 10);
    let (oats, straw) = (good_at(&rules, "oats"), good_at(&rules, "straw"));
    for month in 1..=9 {
        let ledger = run_monthly_production(&rules, &mut state, at(month)).unwrap();
        assert_eq!(
            ledger.produced[oats],
            if month == 9 { 2 } else { 0 },
            "month {month}"
        );
        assert_eq!(ledger.produced[straw], 0, "month {month}");
    }
    let records = state.places[0].buildings[1].level_records.len();
    assert_eq!(records, 2);
    for record in 0..records {
        let (kept, unit) = level_carried(&rules, &state, 1, record, "straw");
        assert_eq!(kept * 100, unit * 87, "level {record}: 0.87 of a truss");
    }
    assert_eq!(state.places[0].buildings[1].production_carries[0][straw], 0);
    let reloaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(
        reloaded.places[0].buildings[1].level_records,
        state.places[0].buildings[1].level_records
    );
    for record in 0..records {
        let (kept, unit) = level_carried(&rules, &reloaded, 1, record, "straw");
        assert_eq!(kept * 100, unit * 87, "level {record} after a reload");
    }
    for month in (10..=12).chain(1..=9) {
        let year = if month >= 10 { 768 } else { 769 };
        let ledger =
            run_monthly_production(&rules, &mut state, Date { year, ..at(month) }).unwrap();
        assert_eq!(
            ledger.produced[straw],
            if month == 9 { 2 } else { 0 },
            "a truss from each level in the second September (month {month})"
        );
    }
    for record in 0..records {
        let (kept, unit) = level_carried(&rules, &state, 1, record, "straw");
        assert_eq!(kept * 100, unit * 74, "level {record}: 0.74 of a truss");
    }
}

/// Pauses or resumes the levels of the monastery as the pause writer does: the flags, then the method carries rescaled to the levels
/// that work.
fn set_paused(rules: &Rules, state: &mut EconomyState, paused: &[bool]) {
    let building = &mut state.places[0].buildings[1];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .unwrap();
    let old = working_method_levels(building).unwrap();
    for (record, paused) in building.level_records.iter_mut().zip(paused) {
        record.paused = *paused;
    }
    let new = working_method_levels(building).unwrap();
    switching::rescale_carries_between(rules, building, definition, &old, &new).unwrap();
}

/// A level's straw carry does not depend on how many levels work (review 2 of CK-495): the two levels of the reload witness each carry
/// 0.87 of a truss after the first September, one pauses, and the other keeps exactly 0.87 (not 1.74 of a smaller capacity), makes no
/// truss in an October with no harvest and loads; with both paused the carries are kept and load; resumed, the next September makes a
/// truss from each as if nothing had paused, and the carries are the 0.74 of the unbroken run.
#[test]
fn a_pause_and_a_resume_keep_each_levels_straw_carry_as_it_was() {
    let (mut rules, mut state) = two_method_staffing_fixture(1000);
    let monastery = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "monastery")
        .unwrap();
    monastery.methods[0].annual_output = BTreeMap::from([("oats".to_owned(), 10)]);
    monastery.methods[0].score_share_pm = BTreeMap::from([("oats".to_owned(), 1000)]);
    monastery.methods[0].made_by = BTreeMap::from([("oats".to_owned(), "field_hands".to_owned())]);
    rules.seasons.insert(
        "grain".to_owned(),
        vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0],
    );
    rules
        .suitability
        .get_mut("pasture")
        .unwrap()
        .insert("oats".to_owned(), 100);
    {
        let building = &mut state.places[0].buildings[1];
        building.levels = 2;
        building.method_levels = vec![2, 0];
    }
    sync_levels(&rules, &mut state.places[0].buildings[1]);
    set_monastery_staffing(&mut state, 0, 7, 0, 10);
    let straw = good_at(&rules, "straw");
    for month in 1..=9 {
        run_monthly_production(&rules, &mut state, at(month)).unwrap();
    }
    let loads = |state: &EconomyState| {
        EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
        // The check a loaded save passes for its carries, on the monastery whose levels pause.
        let building = &state.places[0].buildings[1];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap();
        check_production_carries(
            &rules,
            definition,
            building,
            rules.fertility_reference_pm,
            "monastery",
        )
        .unwrap();
    };
    let carries = |state: &EconomyState| {
        (0..2)
            .map(|record| level_carried(&rules, state, 1, record, "straw"))
            .collect::<Vec<_>>()
    };
    let at_first = carries(&state);
    assert!(at_first.iter().all(|(kept, unit)| kept * 100 == unit * 87));

    // One level pauses: the job capacity halves, the carries stay what they were, and the working level makes no truss out of season.
    set_paused(&rules, &mut state, &[false, true]);
    loads(&state);
    assert_eq!(carries(&state), at_first);
    for month in 10..=12 {
        let ledger = run_monthly_production(&rules, &mut state, at(month)).unwrap();
        assert_eq!(ledger.produced[straw], 0, "month {month}");
    }
    assert_eq!(carries(&state), at_first);
    loads(&state);

    // Both pause: a carry is kept with no working position at all.
    set_paused(&rules, &mut state, &[true, true]);
    loads(&state);
    assert_eq!(carries(&state), at_first);

    // Both resume: the second September makes a truss from each, as it would have unbroken.
    set_paused(&rules, &mut state, &[false, false]);
    loads(&state);
    for month in 1..=9 {
        let ledger = run_monthly_production(
            &rules,
            &mut state,
            Date {
                year: 769,
                ..at(month)
            },
        )
        .unwrap();
        assert_eq!(
            ledger.produced[straw],
            if month == 9 { 2 } else { 0 },
            "month {month}"
        );
    }
    assert!(
        carries(&state)
            .iter()
            .all(|(kept, unit)| kept * 100 == unit * 74)
    );
}

/// A straw fraction one harvest leaves is kept exactly into the next when the staffing, and so the denominator, changes (review 3 of
/// CK-495). Seven identical mature farm levels of oats on fully suitable land with their upkeep supplied each yield 300 bushels and 261
/// trusses at full staffing. With 30 of the 70 positions staffed each level makes 111 + 6/7 trusses; with 40 of 70 the next harvest gives
/// each 149 + 1/7. The fractions sum to a whole truss: 150 each, 1,050 in all, and 1,827 over the two harvests with nothing carried, where
/// a carry rounded down to parts of a power of ten would lose one truss a level.
#[test]
fn a_straw_fraction_is_kept_exactly_when_the_staffing_changes_between_harvests() {
    let mut rules = shipped();
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    farm.methods[0].annual_output = BTreeMap::from([("oats".to_owned(), 300)]);
    farm.methods[0].score_share_pm = BTreeMap::from([("oats".to_owned(), 1000)]);
    let mut state = production_fixture(&rules);
    farm_with(
        &rules,
        &mut state,
        (0..7).map(|n| level(n, 0, Some("pasture"), 13)).collect(),
    );
    let (hardwood, hemp, straw) = (
        good_at(&rules, "hardwood"),
        good_at(&rules, "hemp"),
        good_at(&rules, "straw"),
    );
    state.places[0].buildings[0].stock[hardwood] = 10_000;
    state.places[0].buildings[0].stock[hemp] = 10_000;
    state.places[0].pops[0].workers = 70;
    let staff = |state: &mut EconomyState, workers: u64| {
        let entry = Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("peasant_labour".to_owned(), workers)]),
            workers,
        };
        state.places[0].buildings[0].employment[0] = entry.clone();
        state.places[0].pops[0].employment[0] = entry;
    };
    let mut made = Vec::new();
    staff(&mut state, 30);
    for month in 1..=9 {
        let ledger = run_monthly_production(&rules, &mut state, at(month)).unwrap();
        made.push(ledger.produced[straw]);
    }
    assert_eq!(made.iter().sum::<u64>(), 7 * 111);
    for record in 0..7 {
        let (kept, unit) = level_carried(&rules, &state, 0, record, "straw");
        assert_eq!((kept, unit), (6.into(), 7.into()), "level {record}");
    }
    staff(&mut state, 40);
    for month in (10..=12).chain(1..=9) {
        let year = if month >= 10 { 768 } else { 769 };
        let ledger =
            run_monthly_production(&rules, &mut state, Date { year, ..at(month) }).unwrap();
        made.push(ledger.produced[straw]);
    }
    assert_eq!(made.iter().sum::<u64>(), 7 * 261);
    for record in 0..7 {
        let (kept, _) = level_carried(&rules, &state, 0, record, "straw");
        assert_eq!(kept, 0.into(), "level {record} carries nothing");
    }
    // A save keeps the fractions exactly as well.
    let bytes = state.to_bytes().unwrap();
    let reloaded = EconomyState::from_bytes(&bytes).unwrap();
    assert_eq!(
        reloaded.places[0].buildings[0].level_records,
        state.places[0].buildings[0].level_records
    );
}

/// A stocked workshop nobody was hired to pauses at a loss on the recipe forecast (which restores full staffing on its copy), and keeps
/// its opening owner as its one ownership state through the pause (review 4 of CK-495): no retained owners beside it, so the save loads;
/// the opening owner survives a reload and the resume, and the first hire clears it for good as before.
#[test]
fn a_stocked_workshop_paused_before_its_first_hire_keeps_its_opening_owner_and_reloads() {
    let rules = shipped();
    let hardwood = good_at(&rules, "hardwood");
    let (mut state, workshop) = unstaffed_workshop(&rules);
    state.places[0].buildings[workshop].stock[hardwood] = 750;
    state.places[0].prices_milli[hardwood] = 100_000;
    let place = &mut state.places[0];
    assign_opening_owners(&place.pops, &mut place.buildings);
    switching::monthly_pause(&rules, &mut state.places[0], 5, 1000).unwrap();
    let place = &mut state.places[0];
    let building = &place.buildings[workshop];
    assert!(
        building.level_records[0].paused,
        "the level pauses at a loss before anyone is hired"
    );
    assert_eq!(building.opening_owner, Some(0));
    assert!(
        building.paused_owners.is_empty(),
        "one ownership state: the opening owner alone"
    );
    assert_eq!(resolve_owner_shares(place, workshop).unwrap(), [1000, 0, 0]);
    // The save loads through the loader's validator.
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded.places[0].buildings[workshop].opening_owner, Some(0));
    assert!(
        loaded.places[0].buildings[workshop]
            .paused_owners
            .is_empty()
    );
    validate_level_records(&rules, &BTreeMap::new(), &loaded).unwrap();
    // The price falls and the level resumes, still owned by the opening owner, and a reload of that loads too.
    let place = &mut state.places[0];
    place.prices_milli[hardwood] = 10_000;
    switching::monthly_pause(&rules, place, 5, 1000).unwrap();
    let building = &state.places[0].buildings[workshop];
    assert!(!building.level_records[0].paused, "it resumes when it pays");
    assert_eq!(building.opening_owner, Some(0));
    assert!(building.paused_owners.is_empty());
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    validate_level_records(&rules, &BTreeMap::new(), &loaded).unwrap();
    // The first hire clears it for good: the wrights' pops own the shop.
    let place = &mut state.places[0];
    assign_job(place, workshop, 0, "wrights", 3).unwrap();
    assign_job(place, workshop, 2, "wrights", 1).unwrap();
    assert_eq!(place.buildings[workshop].opening_owner, None);
    assert_eq!(
        resolve_owner_shares(place, workshop).unwrap(),
        [750, 0, 250]
    );
}

/// Driftwood (spec r7): a shore-gathering level makes 70 faggots a year at the farm, the monastery and the demesne alike, in the
/// brushwood season only, and as a water method its catch follows brushwood's own draw. With the water spreads at zero a level makes
/// exactly 70 over its year, in the four catch months of the season (paid the month after), 17 and 18 in turn; no sea fishing level
/// makes any.
#[test]
fn a_shore_gathering_level_makes_70_faggots_of_driftwood_a_year_and_a_fishery_none() {
    let rules = shipped();
    for (building, job) in [
        ("farm", "peasant_labour"),
        ("monastery", "gatherers"),
        ("demesne", "gatherers"),
    ] {
        let definition = rules.buildings.iter().find(|b| b.id == building).unwrap();
        let shore = definition
            .methods
            .iter()
            .find(|method| method.id == "shore_gathering")
            .unwrap();
        assert_eq!(shore.byproducts["brushwood"], 70, "{building}");
        assert_eq!(shore.made_by["brushwood"], job, "{building}");
        let sea = definition
            .methods
            .iter()
            .find(|method| method.id == "sea_fishing")
            .unwrap();
        assert!(
            sea.byproducts.is_empty(),
            "{building}: no driftwood from fishing"
        );
    }
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let shore = farm
        .methods
        .iter()
        .position(|method| method.id == "shore_gathering")
        .unwrap();
    let mut state = production_fixture(&rules);
    let records = vec![level(
        0,
        u32::try_from(shore).unwrap(),
        None,
        MATURE_PAYDAYS,
    )];
    farm_with(&rules, &mut state, records);
    let building = &mut state.places[0].buildings[0];
    let (hardwood, hemp, brushwood) = (
        good_at(&rules, "hardwood"),
        good_at(&rules, "hemp"),
        good_at(&rules, "brushwood"),
    );
    building.stock[hardwood] = 10_000;
    building.stock[hemp] = 10_000;
    let year = water::with_zero_spreads(|| {
        (1..=12)
            .map(|month| {
                run_monthly_production(&rules, &mut state, at(month)).unwrap();
                farm_made(&state, brushwood)
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(year.iter().sum::<u64>(), 70, "{year:?}");
    for (index, made) in year.iter().enumerate() {
        let month = index + 1;
        // The catch of November to February is paid in the following month.
        let paid = [12, 1, 2, 3].contains(&month);
        assert_eq!(*made > 0, paid, "month {month} made {made}: {year:?}");
        assert!(*made == 0 || (17..=18).contains(made), "{year:?}");
    }
}

/// Driftwood draws with its own good key (review 5 of CK-495): with the shipped spreads a shore level's faggots follow `brushwood`'s
/// daily factors, not shellfish's. The two goods share an annual of 70 million and the same season, so that the month's two catches are
/// in the ratio of their day factors; for a seed whose two keys differ by a tenth or more, the faggots made and the shellfish made are
/// in the ratio of the brushwood and shellfish sums, which a driftwood draw on the shellfish key (a ratio of one) could not give.
#[test]
fn driftwood_follows_brushwoods_own_water_draw_not_shellfishs() {
    let mut rules = shipped();
    let season = rules.seasons["brushwood"].clone();
    rules.seasons.insert("shellfish".to_owned(), season);
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    let shore = farm
        .methods
        .iter()
        .position(|method| method.id == "shore_gathering")
        .unwrap();
    farm.methods[shore].byproducts = BTreeMap::from([("brushwood".to_owned(), 70_000_000)]);
    farm.methods[shore].annual_output = BTreeMap::from([("shellfish".to_owned(), 70_000_000)]);
    farm.methods[shore].score_share_pm = BTreeMap::from([("shellfish".to_owned(), 1000)]);
    farm.methods[shore].made_by = BTreeMap::from([
        ("shellfish".to_owned(), "peasant_labour".to_owned()),
        ("brushwood".to_owned(), "peasant_labour".to_owned()),
    ]);
    let (hardwood, hemp, brushwood, shellfish) = (
        good_at(&rules, "hardwood"),
        good_at(&rules, "hemp"),
        good_at(&rules, "brushwood"),
        good_at(&rules, "shellfish"),
    );
    let (sigma, good_sigma) = water::spreads("shore_gathering").unwrap();
    // January settles December, the 31 days of the catch the draw is dated by.
    let sums = |seed: u64| {
        let sum = |good: &str| {
            water::day_factors(
                seed, "fixture", 0, 0, 767, 12, 31, good, sigma, good_sigma, 0,
            )
        };
        (sum("brushwood"), sum("shellfish"))
    };
    let seed = (1..200_u64)
        .find(|seed| {
            let (b, s) = sums(*seed);
            b.abs_diff(s) * 10 > b.max(s)
        })
        .expect("a seed whose two keys differ by a tenth");
    let (b, s) = sums(seed);
    let mut state = production_fixture(&rules);
    state.waters.seed = seed;
    farm_with(
        &rules,
        &mut state,
        vec![level(
            0,
            u32::try_from(shore).unwrap(),
            None,
            MATURE_PAYDAYS,
        )],
    );
    state.places[0].buildings[0].stock[hardwood] = 10_000;
    state.places[0].buildings[0].stock[hemp] = 10_000;
    run_monthly_production(&rules, &mut state, at(1)).unwrap();
    let (made_b, made_s) = (farm_made(&state, brushwood), farm_made(&state, shellfish));
    assert!(
        made_b > 1_000_000 && made_s > 1_000_000,
        "{made_b} {made_s}"
    );
    // made_b / made_s = b / s to within the whole-unit rounding of two numbers over a million.
    let left = u128::from(made_b) * s;
    let right = u128::from(made_s) * b;
    assert!(
        left.abs_diff(right) * 100_000 < left.max(right),
        "brushwood {made_b} shellfish {made_s} against sums {b} {s}"
    );
    assert_ne!(made_b, made_s, "the keys draw differently for seed {seed}");
}
