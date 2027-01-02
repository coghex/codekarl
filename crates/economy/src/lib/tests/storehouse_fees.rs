//! Tests for storehouse fees.

use super::*;

#[test]
fn stale_recorded_closing_rejects_a_larger_fee_debit() {
    let mut ledger = PlaceProductionLedger::new("fixture", 1, 0);
    ledger.stock_after[0] = 2;
    let error = record_stock_change(&mut ledger, &[3], &[0], "fee").unwrap_err();
    assert_eq!(error.entry, "ledger.stock");
    assert_eq!(ledger.stock_after, [2]);
}

#[test]
fn payday_delivers_all_creditors_before_routing_overflow() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let early = 0;
    let later = rules.goods.iter().position(|g| g.id == "beef").unwrap();
    let filler = rules.goods.iter().position(|g| g.id == "hides").unwrap();
    for good in [early, later, filler] {
        rules.goods[good].volume_ml = 720_000;
        rules.goods[good].pop_limit_milli = 1_000;
    }
    let place = &mut state.places[0];
    for pop in &mut place.pops {
        pop.workers = 1;
        pop.dependents = 0;
        pop.stock.fill(0);
    }
    place.pops[0].stock[filler] = 1;
    let building = &mut place.buildings[1];
    building.employment.fill(Employment::default());
    building.stock.fill(0);
    building.wage_arrears = BTreeMap::from([(0, 1000), (1, 1000)]);
    let mut output = vec![0; rules.goods.len()];
    output[early] = 1;
    output[later] = 1;
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let pending = pay_committed_wages(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        building,
        def,
        1,
        &output,
        &[],
        30,
        &[0, 0],
    )
    .unwrap();
    assert_eq!(place.pops[1].stock[later], 1);
    assert_eq!(place.pops[1].stock[early], 0);
    assert_eq!(pending.len(), 1);
    assert_eq!((pending[0].0, pending[0].1), (1, early));
    assert_eq!(pending[0].2.len(), 1);
    assert_eq!((pending[0].2[0].0, pending[0].2[0].1.units), (Some(0), 1));
}
