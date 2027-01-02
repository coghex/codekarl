//! Tests for culture goods.

use super::*;

#[test]
fn ck462_neutral_known_profiles_keep_the_existing_price_orders() {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 3);
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let wool = ck_economy::fixtures::good(&rules, "wool");
    place.pops[0].stock[oats] = 10_000;
    place.pops[1].stock[wool] = 50_000;
    let ids: Vec<_> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let entries = culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    let cultures = BTreeMap::from([(place.pops[0].culture.clone(), entries)]);
    let present = vec![true; rules.goods.len()];
    let taste = TasteSnapshot {
        cultures: &cultures,
        present: &present,
        latitude_e4: None,
    };
    let baseline = daily_market_orders(&rules, &place).unwrap();
    let actual = daily_market_orders_with_taste(&rules, &place, Some(&taste)).unwrap();
    assert_eq!(actual.buy_units, baseline.buy_units);
    assert_eq!(actual.sell_units, baseline.sell_units);
}
