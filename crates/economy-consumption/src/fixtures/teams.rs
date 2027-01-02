//! The living teams of vehicles: what they count for, how a lost animal is replaced, and what a home in need does with them (CK-882).

use crate::internal::testing::butcher_emergency;
use ck_economy::fixtures::THIRD;
use ck_economy::fixtures::cattle_farm;
use ck_economy::fixtures::expeditions::{kind, state_of};
use ck_economy::fixtures::place;
use ck_economy::{DailyConsumptionLedger, EconomyState, Rules, Vehicle, rehydrate_market_prices};
use ck_sim::{Canonical, Date, GameTime};

pub const CATTLE: usize = 0;

pub fn cart(rules: &Rules) -> usize {
    kind(rules, "ox_cart") as usize
}

/// An ox cart of the third household, numbered `number`.
pub fn given(rules: &Rules, number: u64) -> Vehicle {
    Vehicle::given(rules, (number, cart(rules), THIRD), |_| true).unwrap()
}

pub fn saved(rules: &Rules, state: &EconomyState) -> EconomyState {
    let mut state = state.clone();
    ck_economy::fixtures::save_fixture_prices(&mut state);
    let mut loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    rehydrate_market_prices(rules, &mut loaded).unwrap();
    assert_eq!(loaded, state);
    loaded
}

/// A world of one place whose third household has `carts` ox carts, and a farm with room for ten cattle and `cattle` there.
pub fn with_carts(rules: &Rules, carts: u64, cattle: u64) -> (EconomyState, usize) {
    let mut place = place(rules, 3);
    let farm = cattle_farm(rules, &mut place, cattle, &[(THIRD, 1)]);
    if cattle > 0 {
        place.buildings[farm].recipe_state.conditions.begin(CATTLE);
    }
    place.trade.vehicles = (1..=carts).map(|number| given(rules, number)).collect();
    let mut state = state_of(place);
    state.trade.vehicles = carts;
    (state, farm)
}

pub fn date(hour: u64) -> Date {
    GameTime::from_hours(hour).date().unwrap()
}

/// The food of `pop` at home, in kcal.
pub fn food(rules: &Rules, state: &EconomyState, pop: usize) -> u128 {
    crate::food_energy::drawable_kcal(rules, &state.places[0].pops[pop]).unwrap()
}

pub fn hungry(rules: &Rules, state: &mut EconomyState, missing: u128) -> DailyConsumptionLedger {
    let mut ledger = DailyConsumptionLedger::place_totals(rules);
    let wanted = food(rules, state, THIRD) + missing;
    butcher_emergency(rules, &mut state.places[0], THIRD, wanted, &mut ledger).unwrap();
    ck_economy::internal::consumption::trade_data::number_held(&mut state.places, &mut state.trade)
        .unwrap();
    ledger
}

/// Lets the third household burn at noon, when it lacks `lacking` thousandths of fuel. Its prices put hardwood before all else.
pub fn cold(rules: &Rules, state: &mut EconomyState, lacking: u128) -> DailyConsumptionLedger {
    let place = &mut state.places[0];
    let need = crate::fuel::fuel_daily_need_at(rules, &place.pops[THIRD], 0).unwrap();
    for (stock, good) in place.pops[THIRD].stock.iter_mut().zip(&rules.goods) {
        if good.category_supplied("fuel", 1) > 0 {
            *stock = 0;
        }
    }
    let home = &mut place.pops[THIRD].consumption;
    home.hearth_milli = u64::try_from(need - lacking).unwrap();
    (home.fuel_need_month, home.fuel_burned_month) = (0, 0);
    let mut ledger = DailyConsumptionLedger::place_totals(rules);
    let prices = place.prices_milli.clone();
    crate::fuel::draw_and_burn_with_owners(
        rules,
        place,
        THIRD,
        &prices,
        &mut ledger,
        &[],
        &mut [],
        0,
    )
    .unwrap();
    ck_economy::internal::consumption::trade_data::number_held(&mut state.places, &mut state.trade)
        .unwrap();
    ledger
}
