//! A household plans its food to the leanest month until the next harvest (CK-786).

use ck_economy_world::fixtures::food_records::{DAY, months, record};

use crate::TradeOrders as _;
use crate::common::tick;
use crate::food_energy::{FoodAhead, FoodHistory};

/// A trip home with iron, or with nothing, gives a household no day to look to (CK-786).
#[test]
fn a_load_without_food_leaves_the_plan_as_it_is() {
    use crate::expedition_tests::{at, hours, the_plan};
    use ck_economy_consumption::fixtures::expeditions::two_places;
    let mut rules = crate::fixtures::herd_rules();
    let mut state = two_places(&mut rules);
    let of = |id: &str| crate::fixtures::good(&rules, id);
    let mut wanted = the_plan(&rules, 6, 60);
    wanted.wanted[of("white_fish")] = 4;
    state
        .order_trade(&rules, 0, 0, wanted, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=12 {
        tick(&rules, &mut state, at(10, hour));
    }
    // The first of October after the payday: half a day's food at home, a day's food on every other day of the month, and enough after it.
    let place = &mut state.places[0];
    place.now = ck_sim::GameTime::from_date(at(1, 13)).unwrap();
    let mut received = record(9, months(100, 10, 0), months(0, 10, 30), 0);
    received.advance_month();
    place.pops[0].consumption.food_history = received;
    place.pops[0].consumption.food_out_history = FoodHistory::default();
    let ahead = |load: Option<(&str, u64)>| {
        let mut place = state.places[0].clone();
        assert_eq!(place.trade.expeditions.len(), 1);
        let cargo = &mut place.trade.expeditions[0].cargo;
        cargo.fill(0);
        match load {
            Some((id, units)) => cargo[of(id)] = units,
            None => place.trade.expeditions.clear(),
        }
        FoodAhead::of(&rules, &place, 0).unwrap()
    };
    let figure = |ahead: &FoodAhead| {
        let point = ahead.leanest(u128::from(DAY / 2)).unwrap();
        (point.food, point.days)
    };
    let alone = ahead(None);
    assert_eq!(figure(&alone), (30_500, 31));
    assert_eq!(ahead(Some(("wrought_iron", 5))), alone);
    assert_eq!(ahead(Some(("wrought_iron", 0))), alone);
    // The same trip with fish comes on the third day, and until then the home must do with what is there.
    let fish = ahead(Some(("white_fish", 5)));
    assert_eq!(figure(&fish), (2500, 3));
}
