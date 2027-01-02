//! Tests for clothing.

use super::*;

#[test]
fn clothing_orders_share_one_year_target_across_goods_and_tiers() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    let pop = &mut place.pops[0];
    pop.workers = 100;
    pop.dependents = 0;
    pop.cells = population::Population::default();
    pop.cells.men.adults = 100;
    pop.stock.fill(0);
    pop.employment.clear();
    place.prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    let rows = budget::orders(&rules, place, &place.prices_milli).unwrap();
    let clothing = rows[0]
        .iter()
        .filter(|row| row.destination == budget::Destination::Clothing)
        .collect::<Vec<_>>();
    assert_eq!(clothing.len(), 2);
    assert_eq!((clothing[0].tier, clothing[0].units), (0, 30_295));
    assert_eq!((clothing[1].tier, clothing[1].units), (1, 334_705));
    assert_eq!(
        clothing.iter().map(|row| row.value).sum::<u128>(),
        11_406_251
    );
}
