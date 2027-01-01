//! Tests for prepaid pooled inputs, priority ordering, and month-end closing clips.

use crate::daily_recipe::shear_close_with_exact_tools;
use crate::fractions::Fraction;
use ck_sim::exact_ratio::ExactRatio;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness covers the closing clip and its saved basis."
)]
fn ck519_closing_payday_clips_before_resetting_the_saved_basis() {
    use ck_sim::Canonical;
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    let sheep = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "sheep")
        .unwrap();
    rules.herd_species[sheep].births_pm_year = 0;
    rules.herd_species[sheep].deaths_pm_year = 0;
    let wool = crate::fixtures::good(&rules, "wool");
    let farm_rules = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let shear = farm_rules
        .methods
        .iter_mut()
        .find(|method| method.id == "shearing")
        .unwrap();
    shear.recipes[0].outputs_milli.insert("wool".into(), 5000);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let shearing = definition
        .methods
        .iter()
        .position(|method| method.id == "shearing")
        .unwrap();
    let herding = definition
        .methods
        .iter()
        .position(|method| method.id == "sheep_herding")
        .unwrap();
    let mut state = crate::tests::shipped_production_fixture(&rules);
    state.places[0]
        .market
        .enter(u32::try_from(wool).unwrap(), 1);
    crate::rehydrate_market_prices(&rules, &mut state).unwrap();
    state.places[0]
        .trade
        .worked_days_millionths
        .insert((0, 0, "peasant_labour".into()), 30_000_000);
    let building = state.places[0]
        .buildings
        .iter_mut()
        .find(|building| building.kind == "farm")
        .unwrap();
    building.wage_offers.insert("peasant_labour".into(), 10);
    building.stock[wool] = 1_000_000; // No source room for the clip.
    building.levels = 2;
    building.method_levels.fill(0);
    building.method_levels[shearing] = 1;
    building.method_levels[herding] = 1;
    crate::tests::sync_levels(&rules, building);
    building.herds.fill(0);
    building.herds[sheep] = 10;
    // The saved fleece would make 50 units at a full tools factor.
    building.recipe_state.fleece.insert("sheep".into(), 120_000);
    let record = building
        .level_records
        .iter_mut()
        .find(|record| record.method as usize == shearing)
        .unwrap();
    // Three fifths of the tools and nothing for the rest: the clip is four fifths.
    record
        .shear_month
        .exact_tools
        .add_day(
            &ExactRatio::ONE,
            &ExactRatio::from_signed(3, 5),
            &ExactRatio::ZERO,
        )
        .unwrap();
    record.shear_month.add_work(&Fraction::ratio(1, 2)).unwrap();
    let mut exact_clip = building.clone();
    exact_clip.condition.value = 30_000;
    let month = &mut exact_clip
        .level_records
        .iter_mut()
        .find(|record| record.method as usize == shearing)
        .unwrap()
        .shear_month;
    month.exact_tools = crate::upkeep::ShearTools::default();
    month
        .exact_tools
        .add_day(
            &ExactRatio::ONE,
            &ExactRatio::from_signed(1, 3),
            &ExactRatio::from_signed(2, 3),
        )
        .unwrap();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let output =
        shear_close_with_exact_tools(&rules, definition, &mut exact_clip, &prices, 6).unwrap();
    assert_eq!(output[wool], 20);
    assert_eq!(
        exact_clip.condition.production_value.current_milli,
        ExactRatio::from_signed(i128::from(250 * prices[wool]), 6)
    );
    ck_economy::internal::prepare_place_counters(&mut state.places[0].counters, rules.goods.len())
        .unwrap();
    let mut fully_supplied = state.clone();
    fully_supplied.places[0].buildings[0]
        .level_records
        .iter_mut()
        .find(|record| record.method as usize == shearing)
        .unwrap()
        .shear_month
        .exact_tools = crate::upkeep::ShearTools::default();
    let mut restored = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    crate::rehydrate_market_prices(&rules, &mut restored).unwrap();
    assert_eq!(state.places[0].counters, restored.places[0].counters);
    let closing_date = ck_sim::Date {
        year: 768,
        month: 7,
        day: 1,
        hour: 12,
    };
    let mut worn = fully_supplied.clone();
    worn.places[0].buildings[0].condition.value = 30_000;
    let opening_price = worn.places[0].prices_milli[wool];
    let worn_ledger = crate::run_closing_payday(&rules, &mut worn, closing_date).unwrap();
    assert_eq!(worn_ledger.produced[wool], 25);
    assert_eq!(
        worn.places[0].buildings[0]
            .condition
            .production_value
            .current_milli,
        ExactRatio::from(50 * opening_price)
    );
    let full_ledger = crate::run_closing_payday(&rules, &mut fully_supplied, closing_date).unwrap();
    assert_eq!(full_ledger.produced[wool], 50);
    let restored_ledger = crate::run_closing_payday(&rules, &mut restored, closing_date).unwrap();
    let ledger = crate::run_closing_payday(&rules, &mut state, closing_date).unwrap();
    assert_eq!(ledger, restored_ledger);
    assert_eq!(state, restored);
    assert_eq!(ledger.produced[wool], 40);
    let segment = crate::daily_ledger::payday_segment(&ledger.places[0]).unwrap();
    assert_eq!(segment.entered["closing-month clip"][wool], 40);
    assert_eq!(segment.left["wages allocated"][wool], 10);
    assert_eq!(segment.entered["wages routed"][wool], 10);
    assert!(segment.reconciles());
    assert!(state.places[0].pops[0].stock[wool] >= 10);
    let building = state.places[0]
        .buildings
        .iter()
        .find(|building| building.kind == "farm")
        .unwrap();
    assert_eq!(building.stock[wool], 1_000_000);
    let record = building
        .level_records
        .iter()
        .find(|record| record.method as usize == shearing)
        .unwrap();
    assert_eq!(record.shear_month.work(), Some(Fraction::integer(0)));
    assert_eq!(record.shear_month, crate::upkeep::ShearMonth::default());
}

#[test]
fn ck519_closing_payday_does_not_repeat_the_months_raw_output() {
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    crate::rehydrate_market_prices(&rules, &mut state).unwrap();
    for building in &mut state.places[0].buildings {
        building.herds.fill(0);
        building.recipe_state.fleece.clear();
    }
    let date = ck_sim::Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 12,
    };
    let mut made_raw = false;
    for day in 27..=31 {
        let daily = crate::run_daily_economy(
            &rules,
            &mut state,
            ck_sim::Date {
                month: 3,
                day,
                ..date
            },
        )
        .unwrap();
        made_raw |= daily.produced.iter().any(|&amount| amount > 0);
    }
    assert!(made_raw, "the daily fixture must produce before payday");
    let closing = crate::run_closing_payday(&rules, &mut state, date).unwrap();
    assert!(closing.produced.iter().all(|&amount| amount == 0));
}
