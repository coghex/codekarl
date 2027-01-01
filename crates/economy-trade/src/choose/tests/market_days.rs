//! Expected market days and receipts reserved for waiting trips.

#[test]
fn forecasts_subtract_waiting_receipts_only_at_the_destination() {
    use crate::TradeOrders as _;
    use crate::expedition_tests::{at, hours, the_plan, tick, two_places};
    use crate::fixtures::{PEASANT, good, herd_rules};

    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let fish = good(&rules, "white_fish");
    let plan = the_plan(&rules, 6, 5);
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    state.places[0].trade.expeditions[0].received[fish] = 3;
    let mut cached = super::LookCache::new(state.places.len());
    let mut uncached = super::LookCache::disabled(state.places.len());
    let a = cached.forecasts(&rules, &state);
    let b = uncached.forecasts(&rules, &state);
    assert_eq!(a.spoken, b.spoken);
    assert_eq!(a.expected, b.expected);
    assert_eq!(a.spoken[1][fish], 7);
    assert_eq!(a.expected[&(0, u32::try_from(PEASANT).unwrap())][fish], 10);
}

#[test]
fn days_count_only_traded_goods_and_ignore_a_zero_pool_axis() {
    let mut rules = crate::fixtures::shipped();
    let cattle = rules.goods.iter().position(|g| g.id == "cattle").unwrap();
    let sheep = rules.goods.iter().position(|g| g.id == "sheep").unwrap();
    rules.goods[cattle].volume_ml = 0;
    rules.goods[cattle].weight_g = 600;
    rules.goods[sheep].volume_ml = 0;
    rules.goods[sheep].weight_g = 400;
    let mut given = vec![0; rules.goods.len()];
    let mut received = given.clone();
    given[cattle] = 1;
    received[sheep] = 1;
    let pool = crate::market::PlacePool {
        volume_ml: 0,
        weight_g: 400,
    };
    assert_eq!(
        super::expected_market_days(&rules, pool, &given, &received),
        Some(3)
    );
    rules.goods[sheep].volume_ml = 9_000;
    assert_eq!(
        super::expected_market_days(&rules, pool, &given, &received),
        Some(3)
    );
    assert_eq!(
        super::expected_market_days(
            &rules,
            crate::market::PlacePool {
                volume_ml: 0,
                weight_g: 0
            },
            &given,
            &received
        ),
        Some(1)
    );
    rules.expedition.most_market_days = 2;
    assert_eq!(
        super::expected_market_days(&rules, pool, &given, &received),
        None
    );
}
