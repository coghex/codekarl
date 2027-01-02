//! Whole-day building-level test (moved from `ck-economy` in CK-924).

use ck_economy_consumption::internal::testing::butcher_emergency;

use super::*;

#[test]
fn resource_free_levels_have_no_ground_or_herd_room_or_breeding_floor() {
    let mut rules = level_rules();
    for good in &mut rules.goods {
        good.pop_limit_milli = 1_000_000;
    }
    let farm = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    let mut processor = farm.methods[0].clone();
    processor.id = "processor".into();
    processor.resource = "none".into();
    processor.size_units = 1;
    let processor_index = u32::try_from(farm.methods.len()).unwrap();
    farm.methods.push(processor);
    let mut state = shipped_production_fixture(&rules);
    let mut records = vec![level(0, 0, Some("pasture"), 13)];
    records.extend((1..=5).map(|number| level(number, processor_index, None, 13)));
    farm_with(&rules, &mut state, records);
    let farm = &mut state.places[0].buildings[0];
    farm.units = 10;
    farm.herds.fill(0);
    farm.herds[0] = 8;
    assert_eq!(herd_maximums(&rules, farm).unwrap()[0], Some(0));
    validate_level_records(&rules, &state).unwrap();
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    let mut restored = EconomyState::decode(&mut reader).unwrap();
    assert_eq!(restored.to_bytes().unwrap(), bytes);
    assert_eq!(
        restored.places[0].buildings[0].herds,
        state.places[0].buildings[0].herds
    );
    let mut bad = restored.clone();
    bad.places[0].buildings[0].level_records[1].ground = Some("pasture".into());
    assert!(
        validate_level_records(&rules, &bad)
            .unwrap_err()
            .contains("does not fit")
    );
    rehydrate_market_prices(&rules, &mut restored).unwrap();
    let mut next_month = restored.clone();
    next_month.places[0].buildings[0].herds[0] = 24;
    run_closing_payday(
        &rules,
        &mut next_month,
        Date {
            year: 768,
            month: 10,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(next_month.places[0].buildings[0].herds[0], 22);
    let place = &mut state.places[0];
    place.pops[0].consumption.necessities_pm = 400;
    place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
    place.pops[0].stock.fill(0);
    let mut ledger = DailyConsumptionLedger {
        butchered: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; rules.herd_species.len()],
        ..DailyConsumptionLedger::default()
    };
    butcher_emergency(&rules, place, 0, u128::MAX, &mut ledger).unwrap();
    assert_eq!(place.buildings[0].herds[0], 0);
}
