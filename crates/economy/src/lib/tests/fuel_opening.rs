//! Tests for fuel opening.

use super::*;

#[test]
fn opening_cold_coverage_uses_held_survival_fuel_before_first_noon() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(2);
    for pop in &mut place.pops {
        pop.workers = 1;
        pop.dependents = 0;
        pop.stock.fill(0);
        pop.consumption.hearth_milli = 0;
    }
    let wood = good_at(&rules, "hardwood");
    place.pops[1].stock[wood] = 1000;
    initialize_cold_coverage(&rules, &mut state, &BTreeMap::new()).unwrap();
    assert_eq!(state.places[0].pops[0].cold_state.cover_pm, 0);
    assert!(state.places[0].pops[1].cold_state.cover_pm > 0);
    assert_eq!(state.places[0].pops[1].stock[wood], 1000);
}

#[test]
fn fuel_and_crop_levels_do_not_add_an_emergency_breeding_floor() {
    let mut rules = shipped_rules();
    for levels in [vec![0, 0, 1, 1], vec![1, 0, 1, 0]] {
        flatten_pasture(&mut rules);
        let mut state = shipped_production_fixture(&rules);
        let place = &mut state.places[0];
        place.pops[0].consumption.necessities_pm = 400;
        place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        place.buildings[0].method_levels = levels;
        sync_levels(&rules, &mut place.buildings[0]);
        place.buildings[0].herds = vec![4, 4, 4];
        let mut ledger = DailyConsumptionLedger {
            butchered: vec![0; rules.goods.len()],
            lost: vec![0; rules.goods.len()],
            herd_slaughter: vec![0; 3],
            ..DailyConsumptionLedger::default()
        };
        butcher_emergency(&rules, place, 0, 1_000_000, &mut ledger).unwrap();
        assert!(ledger.herd_slaughter.iter().sum::<u64>() > 0);
        for (before, (after, slaughtered)) in [4_u64; 3]
            .into_iter()
            .zip(place.buildings[0].herds.iter().zip(&ledger.herd_slaughter))
        {
            assert_eq!(before, after + slaughtered);
        }
    }
}

#[test]
fn fuel_sale_protects_inputs_without_a_building_reserve() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.truncate(1);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].employment.truncate(1);
    place.buildings[0].employment.truncate(1);
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let wood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    place.buildings[0].stock[wood] = 1000;
    place.buildings[0].stock[peat] = 1;
    let (_, protected) = building_supply_protection(&rules, place, &place.prices_milli).unwrap();
    let reserved = protected[0][wood];
    assert!(reserved > 0);
    place.buildings[0].stock[wood] = reserved + 1;
    let orders = daily_market_orders(&rules, place).unwrap();
    assert_eq!((orders.sell_units[wood], orders.sell_units[peat]), (1, 1));
    place.buildings[0].stock[wood] = reserved;
    let orders = daily_market_orders(&rules, place).unwrap();
    assert_eq!((orders.sell_units[wood], orders.sell_units[peat]), (0, 1));
}
