//! Tests for clothing.

use crate::{DailyConsumptionLedger, daily_ownership};
use ck_economy::fixtures::{flatten_pasture, good_at, shipped_production_fixture, shipped_rules};
use ck_economy::population;

#[test]
fn clothing_draws_owned_stock_only_below_sixty_days() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.truncate(1);
    place.buildings[0].employment.truncate(1);
    place.pops[0].workers = 100;
    place.pops[0].dependents = 0;
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 100;
    place.pops[0].stock.fill(0);
    let cloth = good_at(&rules, "woollen_cloth");
    place.buildings[0].stock[cloth] = 1000;
    let prices: Vec<_> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let (owners, mut allowances) = daily_ownership(place, rules.goods.len()).unwrap();
    crate::clothing::draw(&rules, place, 0, &prices, &owners, &mut allowances).unwrap();
    assert_eq!(place.pops[0].stock[cloth], 163);
    assert_eq!(place.buildings[0].stock[cloth], 837);
    place.pops[0].stock[cloth] = 27;
    crate::clothing::draw(&rules, place, 0, &prices, &owners, &mut allowances).unwrap();
    assert_eq!(place.pops[0].stock[cloth], 27);
    place.pops[0].stock[cloth] = 26;
    crate::clothing::draw(&rules, place, 0, &prices, &owners, &mut allowances).unwrap();
    assert_eq!(place.pops[0].stock[cloth], 163);
}

#[test]
fn ck462_clothing_use_is_recorded_on_opening_not_later_wear() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let pop = &mut state.places[0].pops[0];
    let cloth = good_at(&rules, "woollen_cloth");
    pop.cells = population::Population::default();
    pop.cells.men.adults = 1;
    pop.stock.fill(0);
    pop.stock[cloth] = 1;
    pop.clothing_state =
        ck_economy::internal::consumption::state_records::body::ClothingState::default();
    let culture = pop.culture.clone();
    let prices = rules
        .goods
        .iter()
        .map(|g| g.base_price * 1000)
        .collect::<Vec<_>>();
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    crate::clothing::consume(&rules, pop, &prices, &mut ledger).unwrap();
    assert_eq!(
        ledger.culture_used.get(&(culture.clone(), cloth)),
        Some(&1000)
    );
    crate::clothing::consume(&rules, pop, &prices, &mut ledger).unwrap();
    assert_eq!(ledger.culture_used.get(&(culture, cloth)), Some(&1000));
    assert_eq!(ledger.opened[cloth], 1);
}
