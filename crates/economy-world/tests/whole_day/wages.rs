//! Whole days: wages.

use super::*;

#[test]
fn monthly_payday_deducts_trade_days_away_from_the_committed_offer() {
    let (mut rules, mut state) = daily_accounting_fixture();
    rules.seasons.insert(
        "herd_births".into(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    let place = &mut state.places[0];
    for pop in &mut place.pops {
        pop.workers = 100;
        pop.stock.fill(0);
    }
    place.buildings[0].fee_pending = vec![0; rules.goods.len()];
    place.buildings[0].fee_carries = vec![vec![0; rules.goods.len()]; 3];
    let farm = &mut place.buildings[1];
    farm.heir = Some(0);
    farm.fee_pending = vec![0; rules.goods.len()];
    farm.herds.clear();
    farm.herd_birth_carries.clear();
    farm.herd_death_carries.clear();
    farm.herd_grazing_sums.clear();
    farm.stock.fill(0);
    farm.stock[0] = 100;
    farm.wage_offers.insert("peasant_labour".into(), 6_000);
    farm.wage_arrears.clear();
    let date = Date {
        year: 768,
        month: 10,
        day: 1,
        hour: 12,
    };
    let run = |away| {
        let mut copy = state.clone();
        if away != 0 {
            copy.places[0].trade.days_away.insert((1, 1), away);
        }
        copy.places[0]
            .trade
            .worked_days_millionths
            .insert((1, 1, "peasant_labour".to_owned()), (30 - away) * 1_000_000);
        run_closing_payday(&rules, &mut copy, date).unwrap();
        copy.places[0].pops[1].stock.iter().sum::<u64>()
    };
    // September has 30 days: the worker earns 6 units in full, or 4 for 20 staffed days.
    assert_eq!(run(0), 6);
    assert_eq!(run(10), 4);
}
