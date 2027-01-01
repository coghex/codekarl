//! Live-day processing and the order of raw output, wages, and recipes.

use super::*;

#[test]
fn ck519_live_day_produces_and_processes_own_raw_output() {
    let (rules, mut state) = live_day_fixture();
    let ledger = crate::run_daily_economy(
        &rules,
        &mut state,
        ck_sim::Date {
            year: 768,
            month: 3,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let oats = crate::fixtures::good(&rules, "oats");
    let mead = crate::fixtures::good(&rules, "mead");
    assert!(ledger.produced[oats] > 0);
    assert!(ledger.recipe_inputs_opened[oats] > 0);
    assert!(ledger.produced[mead] > 0);
    assert_eq!(
        ledger.supper_consumption.as_ref().unwrap().stock_after,
        crate::total_state_stored_goods(&rules, &state).unwrap()
    );
    for good in 0..rules.goods.len() {
        assert_eq!(
            i128::from(ledger.stock_after[good]),
            i128::from(ledger.stock_before[good]) + i128::from(ledger.produced[good])
                - i128::from(ledger.recipe_inputs_opened[good])
                - i128::from(ledger.lost[good])
                + ledger.intervening_stock_change[good]
                + ledger.settlement_stock_change[good]
        );
    }
    assert!(
        ledger.places[0]
            .daily
            .as_ref()
            .expect("daily ledger is recorded")
            .reconciles(false)
    );
}

#[test]
fn ck519_first_day_wages_take_make_before_the_recipe() {
    let (mut rules, mut state) = live_day_fixture();
    let barley = crate::fixtures::good(&rules, "barley");
    let kind = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = kind
        .methods
        .iter_mut()
        .find(|method| method.id == "test_oat_processor")
        .unwrap();
    method.recipes[0].input = crate::RecipeInput::Good("barley".into());
    method.recipes[0].work_milli = 500;
    let place = &mut state.places[0];
    place.prices_milli[barley] = 1;
    let farm = &mut place.buildings[0];
    // Its owners leave the barley of the recipe's next thirty days and take what is past it (CK-795).
    let mut held = vec![0; rules.goods.len()];
    held[barley] = 1_000;
    let month =
        crate::month_at_payday(&rules, farm, 768, &place.prices_milli, &held).unwrap()[barley];
    assert!((1..1_000).contains(&month), "{month}");
    farm.stock[barley] = month + 10;
    farm.monthly_make
        .insert(u32::try_from(barley).unwrap(), month + 10);
    farm.wage_offers.insert("peasant_labour".into(), 10);
    place
        .trade
        .worked_days_millionths
        .insert((0, 0, "peasant_labour".into()), 31_000_000);
    let ledger = crate::run_daily_economy(
        &rules,
        &mut state,
        ck_sim::Date {
            year: 768,
            month: 4,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let day = ledger.places[0].daily.as_ref().unwrap();
    let payday = day
        .segments
        .iter()
        .find(|segment| segment.phase == crate::daily_ledger::Phase::Payday)
        .unwrap();
    let processing = day
        .segments
        .iter()
        .find(|segment| segment.phase == crate::daily_ledger::Phase::Processing)
        .unwrap();
    assert_eq!(payday.left["wages allocated"][barley], 10);
    assert_eq!(processing.left["inputs opened"][barley], 20, "{month}");
    assert!(day.reconciles(true));
}

/// What the owners leave at payday is ordinary stock after it: the day goes on as if nothing had been due to them (CK-795).
#[test]
fn the_month_that_owners_leave_at_payday_is_held_no_longer() {
    let (mut rules, state) = live_day_fixture();
    let barley = crate::fixtures::good(&rules, "barley");
    let kind = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    let mut methods = kind.unwrap().methods.iter_mut();
    let method = methods.find(|method| method.id == "test_oat_processor");
    method.unwrap().recipes[0].input = crate::RecipeInput::Good("barley".into());
    let after_a_day = |offer: u64, days: u64| {
        let mut state = state.clone();
        let place = &mut state.places[0];
        place.prices_milli[barley] = 1;
        place.pops[0].stock.fill(0);
        let farm = &mut place.buildings[0];
        farm.stock.fill(0);
        farm.stock[barley] = 20;
        farm.monthly_make = BTreeMap::from([(u32::try_from(barley).unwrap(), 20)]);
        farm.wage_offers.insert("peasant_labour".into(), offer);
        let worked = (0, 0, "peasant_labour".into());
        let all = &mut place.trade.worked_days_millionths;
        all.insert(worked, days * 1_000_000);
        let date = ck_sim::Date {
            year: 768,
            month: 4,
            day: 1,
            hour: 12,
        };
        let ledger = crate::run_daily_economy(&rules, &mut state, date).unwrap();
        let day = ledger.places[0].daily.as_ref().unwrap();
        let mut segments = day.segments.iter();
        let payday = segments.find(|segment| segment.phase == crate::daily_ledger::Phase::Payday);
        assert_eq!(payday.unwrap().left["wages allocated"][barley], 0);
        let place = &state.places[0];
        let home = &place.pops[0];
        (
            place.buildings[0].stock.clone(),
            home.stock.clone(),
            home.consumption.pantry_kcal.clone(),
            home.consumption.last_food_eaten,
        )
    };
    assert_eq!(after_a_day(10, 31), after_a_day(10, 0));
}
