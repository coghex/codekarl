//! Mills in forecasts and offers.

use crate::fixtures::mill_farms::{Farm, index};
use crate::fixtures::{good, shipped};
use crate::forecast::monthly_forecasts::needed_raw_goods;
use crate::recipe::monthly_projection::monthly_recipe_projection;
use crate::to_order::judging_type;
use ck_economy::daily_rounding::MonthlyRound;
use ck_economy::internal::testing::{pantry_ages, set_opened_share, set_pantry_age};
use ck_economy::internal::to_order::judging;
use ck_sim::exact_ratio::ExactRatio;

const MONTH: u8 = 9;

/// Review 8, finding 3: the oats of the coming month take no room from the brewer's barley.
#[test]
fn a_mill_primes_no_grain_for_itself() {
    let (mut mill, mut bare) = (Farm::with_mill(), Farm::with_closed_room());
    for farm in [&mut mill, &mut bare] {
        farm.fill_but(2);
    }
    assert_eq!(mill.building().stock, bare.building().stock);
    let needed = |farm: &Farm| {
        let def = judging_type(&farm.rules, farm.def());
        needed_raw_goods(&farm.rules, def, farm.building())
    };
    assert_eq!(needed(&mill), needed(&bare));
    assert!(!needed(&mill)[good(&mill.rules, "oats")]);
    let month = mill.month();
    assert_eq!(month, bare.month());
    // The two bushels are the brewer's.
    let brewing = index(&mill.rules, "brewing");
    let mut records = mill.building().level_records.iter();
    let brewer = records.position(|it| it.method as usize == brewing);
    assert!(month[brewer.unwrap()] > ExactRatio::ZERO);
}

/// An idle farm offers what its best work would bring. A field of five units has no room beside a mill on a farm of five.
#[test]
fn the_room_of_a_mill_is_not_free_for_the_best_work_of_an_idle_farm() {
    let offers = |with_mill: bool| {
        let levels: &[&str] = if with_mill { &["hand_milling"] } else { &[] };
        let mut farm = Farm::of(shipped(), levels);
        farm.place.buildings[0].units = 4 + u32::from(with_mill);
        // Nothing but oats is worth anything, so that the field would be the best work.
        let oats = good(&farm.rules, "oats");
        farm.place.prices_milli.fill(0);
        farm.place.prices_milli[oats] = 1_000_000;
        farm.offers()
    };
    assert_eq!(offers(true), offers(false));
}

/// A year of months with half a load of stones open at the mill: no forecast spoils or uses it.
#[test]
fn a_forecast_keeps_the_stone_that_a_mill_has_opened() {
    let mut farm = Farm::with_mill();
    let stone = u32::try_from(good(&farm.rules, "stone")).unwrap();
    let mill = &mut farm.place.buildings[0];
    mill.recipe_state.pantry_milli.insert("stone".into(), 500);
    set_pantry_age(mill, stone, 7);
    let paid = MonthlyRound::default();
    set_opened_share(mill, stone, paid);
    let before = mill.clone();
    for offset in 0..12 {
        let month = (MONTH - 1 + offset) % 12 + 1;
        let prices = &farm.place.prices_milli;
        let projection = monthly_recipe_projection(
            judging(&farm.rules),
            judging_type(&farm.rules, farm.def()),
            farm.building(),
            month,
            30,
            prices,
            None,
        );
        farm.place.buildings[0] = projection.unwrap().projected;
        let after = &farm.building().recipe_state;
        assert_eq!(after.pantry_milli["stone"], 500, "{month}");
        assert_eq!(pantry_ages(farm.building()), pantry_ages(&before));
        assert_eq!(after.to_order, before.recipe_state.to_order);
        assert!(!after.spoiled_milli.contains_key("stone"));
    }
}
