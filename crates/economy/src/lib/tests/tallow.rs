//! Tests for tallow in a household: light, the comfort set-aside, the hearth's order and the start's forecast (CK-724).

use super::*;

/// One pop of peasants with this fuel and nothing else, on a day without cold.
fn household(rules: &Rules, people: u64, stock: &[(&str, u64)]) -> EconomyState {
    let mut state = shipped_production_fixture(rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.dh_months.fill(0);
    place.prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    let pop = &mut place.pops[0];
    pop.employment.clear();
    pop.workers = people;
    pop.dependents = 0;
    pop.stock.fill(0);
    for &(id, units) in stock {
        pop.stock[good_at(rules, id)] = units;
    }
    pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
    pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    pop.consumption.hearth_milli = 0;
    pop.consumption.comfort_milli = 0;
    state
}

fn noon(rules: &Rules, state: &mut EconomyState) -> DailyConsumptionLedger {
    let noon = Date {
        year: 768,
        month: 1,
        day: 2,
        hour: 12,
    };
    run_daily_consumption_with_ledger(rules, state, noon)
        .unwrap()
        .1
}

#[test]
fn ck724_a_household_burns_tallow_for_light_once_and_wood_for_heat() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let tallow = good_at(&rules, "tallow");
    let wood = good_at(&rules, "hardwood");
    // 375 peasants: cooking takes 7,500, light a pound and a half.
    let mut state = household(&rules, 375, &[("hardwood", 20), ("tallow", 10)]);
    let ledger = noon(&rules, &mut state);
    assert_eq!((ledger.opened[wood], ledger.opened[tallow]), (8, 0));
    assert_eq!(ledger.ticked[tallow], 1);
    assert_eq!(ledger.ticked_benefits_centi, [0, 100, 0]);
    let pop = &state.places[0].pops[0];
    assert_eq!((pop.stock[wood], pop.stock[tallow]), (12, 9));
    assert_eq!(pop.consumption.hearth_milli, 500, "no heat for the light");
    assert_eq!(pop.consumption.ticking_carries[tallow], 500_000);
    let ledger = noon(&rules, &mut state);
    assert_eq!(ledger.ticked[tallow], 2);
    let pop = &state.places[0].pops[0];
    assert_eq!(pop.consumption.ticking_carries[tallow], 0);
}

#[test]
fn ck724_light_leaves_the_comfort_set_aside_no_greater_than_the_fuel() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let tallow = good_at(&rules, "tallow");
    let mut state = household(&rules, 250, &[("tallow", 229)]);
    // A cold year keeps the set-aside; the day itself has no cold.
    state.places[0].dh_months.fill(2400);
    state.places[0].pops[0].consumption.comfort_milli = 38;
    validate_fuel_state(&rules, &state).unwrap();
    let ledger = noon(&rules, &mut state);
    assert_eq!((ledger.opened[tallow], ledger.ticked[tallow]), (228, 1));
    let pop = &state.places[0].pops[0];
    assert_eq!(pop.stock[tallow], 0);
    assert_eq!(pop.consumption.hearth_milli, 16);
    assert_eq!(pop.consumption.comfort_milli, 16);
    validate_fuel_state(&rules, &state).unwrap();
}

#[test]
fn ck724_tallow_is_the_last_fuel_at_the_rules_prices() {
    let rules = shipped_rules();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let ranking = fuel::fuel_ranking(&rules, &prices, false).unwrap();
    assert!(ranking.len() > 1);
    assert_eq!(ranking.last(), Some(&good_at(&rules, "tallow")));
}

#[test]
fn ck724_the_forecast_of_a_herd_and_a_butcher_gives_beef_hides_and_tallow() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let state = shipped_production_fixture(&rules);
    let farm = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let mut herd = state.places[0].buildings[0].level_records[0].clone();
    let mut butcher = herd.clone();
    let method = |wanted: &dyn Fn(&Method) -> bool| {
        u32::try_from(farm.methods.iter().position(wanted).unwrap()).unwrap()
    };
    herd.method = method(&|method| method.herding.as_deref() == Some("cattle"));
    butcher.method = method(&|method| method.id == "butchering");
    butcher.ground = None;
    let made =
        opening_recipes::project(&rules, farm, &[herd, butcher], "connachta", 768, 10).unwrap();
    for id in ["beef", "hides", "tallow"] {
        assert!(
            made[good_at(&rules, id)] > ck_sim::exact_ratio::ExactRatio::ZERO,
            "{id}"
        );
    }
}
