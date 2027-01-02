//! Noon exchange within daily economy, spoilage, payments and prices.

use super::*;

pub(super) fn on(month: u8, day: u8) -> Date {
    Date {
        year: 768,
        month,
        day,
        hour: 12,
    }
}

// ---------------------------------------------------------------- one swap: the worked cases

#[test]
fn ck519_local_exchange_records_both_actual_sides() {
    let (rules, place) = example_a(PEASANT, 1_000_000);
    let oats = good(&rules, "oats");
    let fish = good(&rules, "white_fish");
    let opening = vec![place.prices_milli.clone()];
    let mut state = fixtures::world(vec![place]);
    let segments = swap::run_noon_exchange_traced(
        &rules,
        &mut state,
        &opening,
        &BTreeMap::new(),
        0,
        None,
        None,
    )
    .unwrap();
    assert_eq!(segments[0].left["exchange payments"][oats], 6);
    assert_eq!(segments[0].entered["exchange receipts"][oats], 6);
    assert_eq!(segments[0].left["exchange payments"][fish], 21);
    assert_eq!(segments[0].entered["exchange receipts"][fish], 21);
    assert!(segments[0].reconciles());
}

#[test]
fn rule_20_the_price_after_the_first_noon_is_the_literal_the_formula_gives_for_the_new_order() {
    // One pop that holds a pound of wool above its target, where nobody wants wool and no building offers any, at a price of 40: no
    // stock moves; the place's sell order for wool is one unit; and the price after the first noon is the one the formula gives.
    let rules = rules();
    let mut place = place(&rules, 1);
    let wool = good(&rules, "wool");
    place.pops[PEASANT].stock[wool] = 1;
    set_price(&rules, &mut place, "wool", 40);
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![place],
        trade: TradeCounters::default(),
    };
    let before_stock = state.places[0].pops[0].stock.clone();
    update_daily_prices(&rules, &mut state).unwrap();
    swap::run_daily_swaps(&rules, &mut state).unwrap();
    assert_eq!(state.places[0].pops[0].stock, before_stock);
    assert!(state.places[0].pops[0].consumption.market_orders.is_some());
    let orders = state.places[0].last_market_orders.as_ref().unwrap();
    assert_eq!(orders.sell_units[wool], 1);
    let expected = daily_price_target(&rules, &rules.goods[wool], 40_000, 0, 1).unwrap();
    assert!(expected < 40_000);
    let drifted = state.places[0].prices_milli[wool];
    assert!(drifted < 40_000 && drifted >= expected);
    // Review 1 computed 38 (where today the price stays 40).
    assert_eq!(drifted / 1000, 38);
}

// ---------------------------------------------------------------- rule 20: the accepted build's day

// The day's non-zero stocks and prices for this fixture. CK-518 r27 §§1, 4.1
// and 5 change spoilage, fresh-food values and targets; the fuel reserve is unchanged. CK-538 works the day's food
// in whole numbers on one body a pop, so what the households burn and eat moves in its last digits.
// CK-786: the households plan to their leanest month, which lies further off than the year did, and eat a little less.
// CK-696: each thousand people begin with a year of table salt, 9,125 pounds, and use 25 in the day.
// CK-793: half of the fish past the day's share is eaten as a second helping, 222 and 230 pounds.
// CK-875: the day's meals give each thousand people their first load of night soil.
