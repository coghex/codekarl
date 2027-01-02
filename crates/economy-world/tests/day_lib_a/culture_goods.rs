//! Whole-day culture-goods tests (moved from `ck-economy` in CK-924).

use ck_economy_world::culture_goods::{Defaults, opening};

use super::*;

#[test]
fn ck462_monthly_learning_uses_the_live_culture_population() {
    let rules = rules();
    let place = place(&rules, 1);
    let culture = place.pops[0].culture.clone();
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut entries = opening(&ids, &Defaults::default(), &Defaults::default());
    let oats = good(&rules, "oats");
    entries[oats].used_year = 50_000;
    let mut state = world(vec![place]);
    state.culture_goods.insert(culture.clone(), entries);
    run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 2,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert!(state.culture_goods[&culture][oats].known);
}

#[test]
fn ck520_food_reference_stays_frozen_after_expiry_and_reload_until_next_first() {
    let mut rules = rules();
    let oats = good(&rules, "wine");
    for (index, good) in rules.goods.iter_mut().enumerate() {
        if index != oats && good.kcal > 0 {
            good.base_price = 1_000_000;
        }
    }
    rules.goods[oats].kcal = 72_000;
    rules.goods[oats].base_price = 12;
    let mut place = place(&rules, 1);
    place.buildings.clear();
    place.pops[0].employment.clear();
    place.pops[0].stock.fill(0);
    let key = u32::try_from(oats).unwrap();
    place.market.enter(key, 6_000);
    place.market.0.get_mut(&key).unwrap().absent_days = 364;
    place.month_food_reference = Some(contracts::FoodReference {
        price_milli: 6_000,
        kcal: 72_000,
    });
    let culture = place.pops[0].culture.clone();
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let entries = opening(&ids, &rules.culture_goods["isles"], &Defaults::default());
    let mut state = world(vec![place]);
    state.culture_goods.insert(culture, entries);
    let date = |month, day| Date {
        year: 768,
        month,
        day,
        hour: 12,
    };
    run_daily_economy(&rules, &mut state, date(2, 2)).unwrap();
    assert!(state.places[0].market.price(key).is_none());
    assert_eq!(
        state.places[0].month_food_reference.unwrap().price_milli,
        6_000
    );
    let mut state = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    rehydrate_market_prices(&rules, &mut state).unwrap();
    state.places[0].market.enter(key, 12_000);
    run_daily_economy(&rules, &mut state, date(2, 15)).unwrap();
    assert_eq!(
        state.places[0].month_food_reference.unwrap().price_milli,
        6_000
    );
    run_daily_economy(&rules, &mut state, date(3, 1)).unwrap();
    assert_eq!(
        state.places[0].month_food_reference.unwrap().price_milli,
        12_000
    );
}

#[test]
fn ck462_daily_wanted_is_recorded_for_known_food_and_survives_reload() {
    let rules = rules();
    let place = place(&rules, 1);
    let culture = place.pops[0].culture.clone();
    let oats = good(&rules, "oats");
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let entries = opening(&ids, &rules.culture_goods["isles"], &Defaults::default());
    let mut state = world(vec![place]);
    state.culture_goods.insert(culture.clone(), entries);
    run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 2,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let wanted = state.culture_goods[&culture][oats].wanted_year;
    assert!(wanted > 0);
    let restored = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(restored.culture_goods[&culture][oats].wanted_year, wanted);
}
