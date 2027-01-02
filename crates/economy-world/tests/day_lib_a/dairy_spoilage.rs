//! Whole-day dairy spoilage tests (moved from `ck-economy` in CK-924).

use ck_economy_consumption::fixtures::home_place;
use std::collections::BTreeMap;

use ck_economy_production::internal::spoilage::spoil_place;

use super::*;

#[test]
fn ck518_live_dairy_keeps_old_milk_through_spoilage_and_processes_today() {
    let mut rules = shipped();
    flatten_pasture(&mut rules);
    rules.seasons.insert(
        "cow_milk".into(),
        vec![0, 0, 100, 900, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    // The homes eat oats and lack nothing by it, so the dairy comes before their helpings of its milk (CK-793).
    for profile in rules.diet_profiles.values_mut() {
        *profile = BTreeMap::from([("oats".into(), 1000)]);
    }
    enrich(&mut rules, "oats");
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let milking = definition
        .methods
        .iter()
        .position(|m| m.id == "milking")
        .unwrap();
    let butter = definition
        .methods
        .iter()
        .position(|m| m.id == "butter_making")
        .unwrap();
    let milk = good(&rules, "cow_milk");
    let salt = good(&rules, "sea_salt");
    let mut state = shipped_production_fixture(&rules);
    let farm = &mut state.places[0].buildings[0];
    farm.levels = 2;
    farm.method_levels.fill(0);
    farm.method_levels[milking] = 1;
    farm.method_levels[butter] = 1;
    farm.stock[milk] = 1;
    farm.stock[salt] = 100;
    stock_fixture_upkeep(&rules, farm);
    for pop in &mut state.places[0].pops {
        pop.stock[good(&rules, "oats")] = 100;
    }
    let farm = &mut state.places[0].buildings[0];
    sync_levels(&rules, farm);
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let mut before_day = state.places[0].clone();
    let mut before_book = state.contracts.clone();
    spoil_place(&rules, &mut before_day, &mut before_book).unwrap();
    assert_eq!(before_day.buildings[0].stock[milk], 1);
    assert_eq!(
        before_day.buildings[0]
            .recipe_state
            .stock_spoilage
            .get(u32::try_from(milk).unwrap()),
        500_000
    );
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 3,
            day: 6,
            hour: 12,
        },
    )
    .unwrap();
    let daily = ledger.places[0].daily.as_ref().unwrap();
    let spoil = &daily.segments[0];
    assert_eq!(spoil.phase, daily_ledger::Phase::Spoilage);
    assert_eq!(spoil.left["spoiled"][milk], 0);
    assert!(daily.reconciles(false));
    let raw = daily
        .segments
        .iter()
        .find(|s| s.phase == daily_ledger::Phase::Raw)
        .unwrap();
    // The dairy works in the evening (CK-792).
    let keeping = &ledger.supper_segments[2];
    assert_eq!(keeping.phase, daily_ledger::Phase::Keeping);
    assert_eq!(raw.closing[milk] - raw.opening[milk], 3, "milk A");
    assert_eq!(keeping.opening[milk] - keeping.closing[milk], 4, "milk B");
}

#[test]
fn ck518_day_starts_with_separate_measured_and_pantry_spoilage() {
    let mut rules = rules();
    let oats = good(&rules, "oats");
    rules.goods[oats].spoil_ppm = 500_000;
    rules.goods[oats].kcal = 3000;
    let mut place = home_place(&rules, "home", 40, 40);
    place.pops[0].stock[oats] = 2;
    place.pops[0].consumption.pantry_kcal = vec![0; rules.goods.len()];
    place.pops[0].consumption.pantry_kcal[oats] = 2000;
    let mut state = EconomyState {
        places: vec![place],
        ..EconomyState::default()
    };
    let ledger = run_daily_economy(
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
    let place = &ledger.places[0];
    let day = place.daily.as_ref().unwrap();
    assert_eq!(day.segments[0].phase, daily_ledger::Phase::Spoilage);
    assert_eq!(day.segments[0].left["spoiled"][oats], place.spoiled[oats]);
    assert!(day.spoilage.iter().any(|entry| entry.holding
        == daily_ledger::SpoilageHolding::Store(spoilage::StoreHolding::Pop(0))
        && entry.good == u32::try_from(oats).unwrap()
        && entry.amount == 1));
    assert!(day.spoilage.iter().any(|entry| entry.holding
        == daily_ledger::SpoilageHolding::PopPantry(0)
        && entry.good == u32::try_from(oats).unwrap()
        && entry.amount == 1000));
    assert!(day.reconciles(false));
}
