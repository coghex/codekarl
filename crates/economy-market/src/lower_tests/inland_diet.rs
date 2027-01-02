//! Tests for inland diet.

use super::*;
use crate::fixtures::inland::inland_place;
use ck_economy_consumption::internal::opening::rent_basket_milli;

#[test]
fn a_place_with_no_sea_posts_fish_buy_orders_and_no_fish_sell_order() {
    let rules = direct_diet_fixture();
    let fish = good_at(&rules, "white_fish");
    // CK-518 r27 §5.1 caps fresh-fish buying to its keep days.
    for (kind, wanted) in [
        ("peasant", 26),
        ("labourer", 26),
        ("clergy", 84),
        ("noble", 42),
    ] {
        let place = inland_place(
            &rules,
            vec![inland_pop(&rules, kind, 100, &[("wool", 1_000_000)])],
            Vec::new(),
        );
        let orders = daily_market_orders(&rules, &place).unwrap();
        assert_eq!(orders.buy_units[fish], wanted, "{kind} fish buy order");
        assert_eq!(orders.sell_units[fish], 0, "{kind} fish sell order");
    }
}

#[test]
fn a_farm_keeps_its_owners_fresh_fish_and_the_rent_basket_holds_fish_with_no_sea() {
    let rules = direct_diet_fixture();
    let fish = good_at(&rules, "white_fish");
    let mut building = reserve_test_building(1, 0);
    building.stock = vec![0; rules.goods.len()];
    building.stock[fish] = 1000;
    let place = inland_place(
        &rules,
        vec![inland_pop(&rules, "peasant", 100, &[])],
        vec![building],
    );
    // Fresh fish counts for the few days it keeps, so the farm holds that much of it for the home and offers the rest (CK-810).
    let mut empty = place.clone();
    empty.buildings[0].stock[fish] = 0;
    let counted = live_food_targets(&rules, &empty, 0).unwrap()[fish];
    assert_eq!(counted, 26);
    assert_eq!(
        daily_market_orders(&rules, &place).unwrap().sell_units[fish],
        1000 - counted
    );
    // At 370 kcal/lb and price 8, the 30-day basket uses six lb of fish.
    assert_eq!(
        rent_basket_milli(&rules, &place, "peasant", 30),
        Ok(798_000)
    );
    let mut without_fish = place.clone();
    without_fish.prices_milli[fish] = 0;
    assert_eq!(
        rent_basket_milli(&rules, &without_fish, "peasant", 30),
        Ok(798_000 - 6 * 8_000)
    );
}

#[test]
fn fish_wanted_and_never_offered_climbs_to_one_and_a_half_times_base_and_stays() {
    let mut rules = direct_diet_fixture();
    let fish = good_at(&rules, "white_fish");
    // This price-drift witness needs a stable deficit and its original
    // fixture base price; fresh-fish spoilage is tested separately.
    rules.goods[fish].spoil_ppm = 0;
    rules.goods[fish].base_price = 30;
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![inland_place(
            &rules,
            vec![inland_pop(&rules, "peasant", 100, &[("wool", 1_000_000)])],
            Vec::new(),
        )],
        trade: TradeCounters::default(),
    };
    assert_eq!(state.places[0].prices_milli[fish], 30_000);
    update_daily_prices(&rules, &mut state).unwrap();
    assert_eq!(state.places[0].prices_milli[fish], 31_500);
    let mut reached = None;
    for day in 2..=120 {
        update_daily_prices(&rules, &mut state).unwrap();
        let price = state.places[0].prices_milli[fish];
        assert!(price <= 45_000, "day {day}: price {price} passed the cap");
        if price == 45_000 && reached.is_none() {
            reached = Some(day);
        }
        if reached.is_some() {
            assert_eq!(price, 45_000, "day {day}: the price left the cap");
        }
    }
    assert_eq!(reached, Some(97));
}
