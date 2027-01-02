//! Whole-day soap tests (moved from `ck-economy` in CK-924).

use ck_economy::internal::testing::{
    comfort_store, has_spare_tallow, look_fuel_is_not_asked, set_recipe_church_light,
};
use ck_economy_production::internal::testing::{
    after_homes_answer, carry_spares_from_morning_plan, morning_plan_spare_tallow_left,
};
use contracts::PlaceEstateLocks;
use fractions::Fraction;

use super::*;

fn rules_without_monastery_upkeep() -> Rules {
    let mut rules = shipped_rules();
    for kind in ["farm", "monastery"] {
        for cost in rules.building_costs.get_mut(kind).unwrap().values_mut() {
            (cost.timber, cost.wood) = (0, 0);
        }
    }
    rules
}

fn monastery_with_boiler(rules: &Rules, clergy_people: u64, stock: &[(&str, u64)]) -> PlaceState {
    let mut place = place(rules, 1);
    place.pops.truncate(1);
    place.pops[0].kind = "clergy".into();
    place.pops[0].workers = clergy_people;
    place.pops[0].dependents = 0;
    place.pops[0].employment.clear();
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.comfort_milli = 0;
    let m = add_building(rules, &mut place, "monastery", 1);
    own(&mut place, m, 0, 1);
    let kind = rules
        .buildings
        .iter()
        .find(|k| k.id == "monastery")
        .unwrap();
    let boiler = kind
        .methods
        .iter()
        .position(|method| method.id == "bone_boiling")
        .unwrap();
    let building = &mut place.buildings[m];
    building.method_levels.fill(0);
    building.method_levels[boiler] = 1;
    sync_levels(rules, building);
    building.stock.fill(0);
    for &(id, units) in stock {
        building.stock[good_at(rules, id)] = units;
    }
    // The lamps have light opened for more than a month, so that no store is kept for them (CK-801).
    set_recipe_church_light(building, 1_000_000_000);
    prepare_test_people(&mut place);
    let heat = fuel::fuel_year_target(rules, &place, &place.pops[0]).unwrap();
    place.pops[0].consumption.hearth_milli =
        u64::try_from(heat * u128::from(rules.fuel_near_pm) / 1000).unwrap();
    place
}

fn clergy_light_near(rules: &Rules, place: &PlaceState, pop: usize) -> u128 {
    let store = comfort_store(
        rules,
        &place.pops[pop],
        &place.prices_milli,
        good_at(rules, "tallow"),
    )
    .unwrap()
    .unwrap();
    store
        .checked_mul(u128::from(rules.comfort_near_pm))
        .unwrap()
        .div_ceil(1000)
}

fn run_two_soap_passes(
    rules: &Rules,
    pantry_tallow: u64,
    whole_tallow: u64,
    wood_whole: u64,
    wood_pantry: u64,
    between: &dyn Fn(&mut PlaceState),
) -> u64 {
    let tallow = good_at(rules, "tallow");
    let hardwood = good_at(rules, "hardwood");
    let def = rules
        .buildings
        .iter()
        .find(|k| k.id == "monastery")
        .unwrap();
    let bb = def
        .methods
        .iter()
        .position(|m| m.id == "bone_boiling")
        .unwrap();
    let book = contracts::ContractBook::default();
    let mut p = monastery_with_boiler(
        rules,
        400,
        &[("tallow", whole_tallow), ("hardwood", wood_whole)],
    );
    if pantry_tallow > 0 {
        p.buildings[0]
            .recipe_state
            .pantry_milli
            .insert("tallow".into(), pantry_tallow * 1000);
    }
    if wood_pantry > 0 {
        p.buildings[0]
            .recipe_state
            .pantry_milli
            .insert("hardwood".into(), wood_pantry);
    }
    let near = clergy_light_near(rules, &p, 0);
    p.pops[0].stock[tallow] = u64::try_from((near - 40_000) / 1000).unwrap();
    let locks = PlaceEstateLocks::snapshot(&p, &book).unwrap();
    let prices = p.prices_milli.clone();
    let spare = after_homes_answer(rules, &p, 0, &locks, 768, &prices)
        .unwrap()
        .unwrap();
    p.buildings[0].recipe_state.spare_fuel = Some(spare.fuels);
    p.buildings[0].recipe_state.spare_tallow = spare.tallow;

    let estate = vec![daily_production::HoldSplit::default(); rules.goods.len()];
    let mut work1 = vec![Fraction::integer(0); def.methods.len()];
    work1[bb] = Fraction::ratio(6, 10);
    let m1 = daily_recipe::plan_morning(
        rules,
        def,
        &p.buildings[0],
        &p.prices_milli,
        6,
        &estate,
        &work1,
    )
    .unwrap();
    assert_eq!(morning_plan_spare_tallow_left(&m1), Some(4_000));

    for g in [tallow, hardwood] {
        let id = &rules.goods[g].id;
        let from_pantry = m1.reservation.pantry_milli[g];
        if from_pantry > 0 {
            let pantry = p.buildings[0]
                .recipe_state
                .pantry_milli
                .get(id)
                .copied()
                .unwrap_or(0);
            let left = pantry - from_pantry;
            if left == 0 {
                p.buildings[0].recipe_state.pantry_milli.remove(id);
            } else {
                p.buildings[0]
                    .recipe_state
                    .pantry_milli
                    .insert(id.clone(), left);
            }
        }
        p.buildings[0].stock[g] -= m1.reservation.stock[g];
    }
    carry_spares_from_morning_plan(&mut p.buildings[0], &m1);

    between(&mut p);

    let mut work2 = vec![Fraction::integer(0); def.methods.len()];
    work2[bb] = Fraction::integer(1);
    let m2 = daily_recipe::plan_morning(
        rules,
        def,
        &p.buildings[0],
        &p.prices_milli,
        6,
        &estate,
        &work2,
    )
    .unwrap();
    m2.recipes
        .iter()
        .filter(|r| r.method == bb && r.recipe == 1)
        .map(|r| {
            let b = r.plan.batches.to_exact_ratio().floor().to_integer();
            u64::try_from(b).unwrap()
        })
        .sum()
}

#[test]
fn ck820_both_passes_share_tallow_allowance_and_opening_fuel_cap() {
    let rules = rules_without_monastery_upkeep();
    let tallow = good_at(&rules, "tallow");
    let hardwood = good_at(&rules, "hardwood");

    // (i) Quiet between passes -> Pass 2 takes <= 4 lb.
    assert_eq!(run_two_soap_passes(&rules, 0, 50, 10, 0, &|_| {}), 4);
    // (ii) 5 lb taken by another use between passes -> 39 left (<= 40 reserve) -> Pass 2 takes 0.
    assert_eq!(
        run_two_soap_passes(&rules, 0, 50, 10, 0, &|p| {
            p.buildings[0].stock[tallow] -= 5;
        }),
        0
    );
    // (iii) 20 lb arrives between passes -> still capped at <= 4.
    assert_eq!(
        run_two_soap_passes(&rules, 0, 50, 10, 0, &|p| {
            p.buildings[0].stock[tallow] += 20;
        }),
        4
    );
    // (iv) 5 lb previously opened in pantry + 45 whole = 50 total -> counts against 10, leaving 4.
    assert_eq!(run_two_soap_passes(&rules, 5, 45, 10, 0, &|_| {}), 4);
    // (v) Opening hardwood exhausted in Pass 1 (162 milli); 5 loads arrive between passes -> Pass 2 takes 0.
    assert_eq!(
        run_two_soap_passes(&rules, 0, 50, 0, 162, &|p| {
            p.buildings[0].stock[hardwood] += 5;
        }),
        0
    );

    // Unspent allowance does not carry to tomorrow when run_daily_economy ends.
    let mut world_state = world(vec![monastery_with_boiler(
        &rules,
        400,
        &[("tallow", 50), ("hardwood", 10)],
    )]);
    let near = clergy_light_near(&rules, &world_state.places[0], 0);
    world_state.places[0].pops[0].stock[tallow] = u64::try_from((near - 40_000) / 1000).unwrap();
    rehydrate_market_prices(&rules, &mut world_state).unwrap();
    run_daily_economy(
        &rules,
        &mut world_state,
        Date {
            year: 768,
            month: 3,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    assert!(!has_spare_tallow(&world_state.places[0].buildings[0]));
    assert!(look_fuel_is_not_asked(&world_state.places[0].buildings[0]));
}
