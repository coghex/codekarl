//! Priority for noon payments, freed hands, and household and job receipts.

use super::*;
use ck_economy_consumption::fixtures::{settle_the_rest, spare, want};

/// A buyer whose job lacks four hides, with a store that takes three of them, and a seller of four hides for oats at equal prices:
/// `starter` is the pop that has the day's capacity and so starts the swap.
fn hides_for_a_job(starter: usize) -> (Rules, EconomyState) {
    let mut rules = herd_rules();
    let hides = good(&rules, "hides");
    rules.goods[hides].pop_limit_milli = 1000;
    rules.validate("fixture").unwrap();
    let mut place = place(&rules, 3);
    // Three people each: a store of three hides at most, and room for little else.
    for pop in &mut place.pops {
        pop.workers = 3;
        pop.dependents = 0;
        pop.cells = population::Population::opening(3, 0, false);
    }
    set_price(&rules, &mut place, "hides", 1);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats", "hides", "hardwood"]);
    for pop in &mut place.pops {
        pop.stock[hides] = 0;
    }
    place.pops[THIRD].culture = "ulaid".to_owned();
    // The buyer (THIRD) has wood for the job and oats to spare; the seller (CLERGY) has four hides and wants oats.
    place.pops[THIRD].stock[wood(&rules)] = 4;
    spare(&rules, &mut place, THIRD, "oats", 100);
    want(&rules, &mut place, CLERGY, "oats", 4);
    place.pops[CLERGY].stock[hides] = 4;
    capacity(&mut rules, &mut place, starter, 100_000_000);
    let mut state = state_of(place);
    state.order_build(&rules, 0, THIRD, "currach", 0).unwrap();
    (rules, state)
}

#[test]
fn funded_household_oats_are_received_before_a_waiting_jobs_oats() {
    let mut rules = herd_rules();
    let honey = good(&rules, "honey");
    let oats = good(&rules, "oats");
    rules.goods[honey].base_price = rules.goods[oats].base_price;
    let mut place = place(&rules, 2);
    settle_the_rest(&rules, &mut place, &[]);
    // Four oats of household need are funded, but the job's four oats are not.
    let payment = (4 * rules.goods[oats].base_price).div_ceil(rules.goods[honey].base_price);
    assert!(payment * rules.goods[honey].base_price < 8 * rules.goods[oats].base_price);
    want(&rules, &mut place, PEASANT, "oats", 4);
    spare(&rules, &mut place, PEASANT, "honey", payment);
    spare(&rules, &mut place, CLERGY, "oats", 4);
    want(&rules, &mut place, CLERGY, "honey", payment);
    capacity(&mut rules, &mut place, PEASANT, 100_000_000);
    let mut needs = vec![0; rules.goods.len()];
    needs[oats] = 4;
    place.trade.jobs.push(Job {
        number: 1,
        pop: u32::try_from(PEASANT).unwrap(),
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: needs,
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        conditions: herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    });
    let target = ck_economy_consumption::fixtures::target(&rules, &place, PEASANT, "oats");
    let mut state = state_of(place);
    swap::run_daily_swaps(&rules, &mut state).unwrap();
    assert_eq!(state.places[0].pops[PEASANT].stock[oats], target);
    assert_eq!(state.places[0].trade.jobs[0].stock[oats], 0);
}

#[test]
fn a_full_household_is_skipped_for_the_funded_part_of_a_job() {
    let mut rules = herd_rules();
    // The capacity-only farm has no competing structural material purchase.
    for cost in rules.building_costs.get_mut("farm").unwrap().values_mut() {
        *cost = BuildingCost {
            work_days: 1,
            ..BuildingCost::default()
        };
    }
    let oats = good(&rules, "oats");
    let honey = good(&rules, "honey");
    rules.goods[honey].base_price = rules.goods[oats].base_price;
    let mut place = place(&rules, 2);
    settle_the_rest(&rules, &mut place, &[]);
    want(&rules, &mut place, PEASANT, "oats", 4);
    spare(&rules, &mut place, PEASANT, "honey", 6);
    spare(&rules, &mut place, CLERGY, "oats", 4);
    want(&rules, &mut place, CLERGY, "honey", 4);
    let held = place.pops[PEASANT].stock[oats];
    rules.goods[oats].pop_limit_milli = held;
    capacity(&mut rules, &mut place, PEASANT, 100_000_000);
    place.buildings[0]
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 1000);
    let mut needs = vec![0; rules.goods.len()];
    needs[oats] = 4;
    place.trade.jobs.push(Job {
        number: 1,
        pop: u32::try_from(PEASANT).unwrap(),
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: needs,
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        conditions: herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    });
    let mut state = state_of(place);
    swap::run_daily_swaps(&rules, &mut state).unwrap();
    assert_eq!(state.places[0].pops[PEASANT].stock[oats], held);
    assert_eq!(state.places[0].trade.jobs[0].stock[oats], 2);
}

#[test]
fn a_jobs_swap_receipt_is_not_capped_by_its_traders_store_whichever_pop_starts_the_swap() {
    for starter in [THIRD, CLERGY] {
        let (rules, mut state) = hides_for_a_job(starter);
        let hides = good(&rules, "hides");
        state.places[0].prices_milli[hides] = 2_200; // one oat is a fair payment for one hide
        assert_eq!(state.places[0].trade.jobs[0].lack(hides), 4);
        swap::run_daily_swaps(&rules, &mut state).unwrap();
        let place = &state.places[0];
        assert_eq!(
            place.trade.jobs[0].stock[hides], 4,
            "all four hides reached the job when pop {starter} started"
        );
        assert_eq!(
            place.pops[THIRD].stock[hides], 0,
            "none went through the store"
        );
        assert_eq!(place.pops[CLERGY].stock[hides], 0);
    }
}
