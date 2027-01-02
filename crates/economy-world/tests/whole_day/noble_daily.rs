//! Whole days: a noble house, its demesne and its rent (CK-359).

use super::*;
use ck_economy::internal::opening::{receive_pop, standing_places};
use ck_economy::internal::{manager_factor, total_stored_goods};
use ck_economy_consumption::fixtures::nobles::pay_rent;
use ck_economy_production::internal::opening::building_good_cap;
use ck_economy_world::fixtures::nobles::{
    Tenant, building, building_index, give_food, house, kind_index, paid_and_short, pasture,
    place_of, rent_rules, rules, start_data,
};
use ck_sim::days_in_month;

fn fort(land: LandCounts) -> [StartLocation; 1] {
    [StartLocation {
        id: "fort".to_owned(),
        kind: "ringfort".to_owned(),
        size: 1,
        latitude_e4: 530_000,
        land,
    }]
}

pub(super) fn start(
    rules: &Rules,
    data: &ScenarioEconomy,
    land: LandCounts,
) -> Result<(EconomyState, Vec<String>), DataError> {
    let (mut state, report) = starting_state(rules, data, &fort(land), 9)?;
    give_food(rules, &mut state);
    Ok((state, report))
}

fn next_day(date: Date) -> Date {
    let length = days_in_month(date.year, date.month).unwrap();
    if date.day < length {
        Date {
            day: date.day + 1,
            ..date
        }
    } else if date.month < 12 {
        Date {
            month: date.month + 1,
            day: 1,
            ..date
        }
    } else {
        Date {
            year: date.year + 1,
            month: 1,
            day: 1,
            ..date
        }
    }
}

fn run_days(rules: &Rules, state: &mut EconomyState, from: Date, days: u32) -> Date {
    let shelter = BTreeMap::from([("fort".to_owned(), 30)]);
    let mut date = from;
    for _ in 0..days {
        run_daily_economy_with_context(
            rules,
            state,
            date,
            &BTreeMap::new(),
            &shelter,
            &BTreeMap::new(),
        )
        .unwrap();
        date = next_day(date);
    }
    date
}

fn rent_total(state: &EconomyState) -> u64 {
    state
        .places
        .iter()
        .flat_map(|place| &place.pops)
        .map(|pop| pop.counters.current.rent_paid_milli + pop.counters.last.rent_paid_milli)
        .sum()
}

#[test]
fn the_live_housing_read_keeps_the_months_priority_until_the_next_first_and_survives_a_save() {
    let mut rules = rent_rules();
    rules
        .pop_types
        .iter_mut()
        .find(|pop| pop.id == "labourer")
        .unwrap()
        .min_wage_pm = 0;
    // The demesne has one paid position, held by a third household, and room for two: a workers-first
    // place for the worker and one spare place, so no one else is hired into it.
    rules
        .housing_milli_per_unit
        .insert("demesne".to_owned(), 400);
    let index = rules
        .buildings
        .iter()
        .position(|item| item.id == "demesne")
        .unwrap();
    rules.buildings[index].methods[0]
        .jobs
        .retain(|job| job.id == "field_hands");
    rules.buildings[index].methods[0].jobs[0].places = 1;
    for output in rules.buildings[index].methods[0].annual_output.values_mut() {
        *output = 0;
    }
    rules.buildings[index].methods[0]
        .made_by
        .retain(|_, job| job == "field_hands");
    // Two one-person households with no work contend for the spare place and have five makeshift
    // slots to fall back on. The first has no store, so its rent is short; the second can pay.
    let first = Tenant::new("labourer", "ulaid", 1);
    let second = Tenant::new("labourer", "mumu", 1).with_stock(&[("oats", 20)]);
    let worker = Tenant::new("labourer", "connachta", 1)
        .with_stock(&[("oats", 20)])
        .job(0, 0, 1);
    let mut place = place_of(&rules, &[("demesne", 1)], vec![first, second, worker], &[]);
    place.buildings[0].method_levels[0] = 1;
    place.buildings[0].level_records = vec![level(0, 0, Some("pasture"), 13)].into();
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
    prepare_test_people(&mut state.places[0]);
    let shelter = BTreeMap::from([("fixture".to_owned(), 5)]);
    let tick = |state: &mut EconomyState, month: u8| {
        let date = Date {
            year: 768,
            month,
            day: 1,
            hour: 12,
        };
        run_daily_economy_with_context(
            &rules,
            state,
            date,
            &BTreeMap::new(),
            &shelter,
            &BTreeMap::new(),
        )
        .unwrap();
    };
    let live = |state: &EconomyState| housing_fill(&rules, &state.places[0], 5).unwrap().housed;
    assert_eq!(
        live(&state),
        [[1], [0], [1]],
        "a tie in the award goes to the first pop"
    );

    // October 1st: the first household gets the spare place, cannot pay and falls short.
    tick(&mut state, 10);
    assert!(
        state.places[0].pops[0].short_on_rent,
        "its shortfall is this month's rent result"
    );
    assert!(
        !state.places[0].pops[0].housed_last,
        "but it takes effect only at the next 1st"
    );
    assert_eq!(
        live(&state),
        [[1], [0], [1]],
        "the same-day read is the housing the tick used"
    );

    // A save in the middle of the month changes nothing, on either side of the boundary.
    let mut reloaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(live(&reloaded), [[1], [0], [1]]);

    // November 1st: the result is promoted before the fill, so the short pop is housed last.
    tick(&mut state, 11);
    tick(&mut reloaded, 11);
    assert!(state.places[0].pops[0].housed_last);
    assert_eq!(live(&state), [[0], [1], [1]]);
    assert_eq!(
        state.to_bytes().unwrap(),
        reloaded.to_bytes().unwrap(),
        "save and load continue identically"
    );
}

fn september_first() -> Date {
    Date {
        year: 768,
        month: 9,
        day: 1,
        hour: 12,
    }
}

/// One in-season daily production step, followed by the live closing payday.
fn oats_produced(rules: &Rules, state: &mut EconomyState) -> (u64, ProductionLedger) {
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(rules, state).unwrap();
    let ledger = run_daily_economy(
        rules,
        state,
        Date {
            day: 15,
            ..september_first()
        },
    )
    .unwrap();
    seed_test_worked_days(&mut state.places[0], 30);
    run_closing_payday(
        rules,
        state,
        Date {
            month: 10,
            ..september_first()
        },
    )
    .unwrap();
    (ledger.produced[good(rules, "oats")], ledger)
}

#[test]
fn empty_steward_positions_reduce_output_while_field_hands_still_earn_pay() {
    let rules = rules();
    let data = start_data(Some(house("ulaid", 40, 2)), 0, 0, 0);
    let (state, _) = start(&rules, &data, pasture(40, 600)).unwrap();
    let place = &state.places[0];
    let demesne_index = building_index(place, "demesne");
    let nobles = kind_index(place, "noble");
    let labourers = kind_index(place, "labourer");
    let oats = good(&rules, "oats");

    let mut full = state.clone();
    let (full_oats, _) = oats_produced(&rules, &mut full);
    assert!(full_oats > 0);

    // The same pass with steward positions empty: the manager factor applies the 500‰ penalty.
    let mut without = state.clone();
    let place = &mut without.places[0];
    place.buildings[demesne_index].employment[nobles]
        .jobs
        .remove("steward");
    place.buildings[demesne_index].employment[nobles].workers = 0;
    place.pops[nobles].employment[demesne_index] =
        place.buildings[demesne_index].employment[nobles].clone();
    let efficiency = manager_factor(
        building(&rules, "demesne"),
        &place.buildings[demesne_index],
        &vec![0; place.pops.len()],
        1,
    );
    assert_eq!(efficiency, Ok(500));
    let before = place.pops[labourers].stock[oats];
    let (scaled_oats, _) = oats_produced(&rules, &mut without);
    assert!(
        (scaled_oats * 2..=scaled_oats * 2 + 1).contains(&full_oats),
        "500‰ penalty without stewards: {scaled_oats} against {full_oats}"
    );
    // The labourers earn their committed wage even when the manager penalty cuts output.
    let paid = without.places[0].pops[labourers].stock[oats] - before;
    assert!(paid > 0, "the labourers' pay arrives without stewards");
    let mut full_paid_state = state.clone();
    let before = full_paid_state.places[0].pops[labourers].stock[oats];
    oats_produced(&rules, &mut full_paid_state);
    assert!(full_paid_state.places[0].pops[labourers].stock[oats] > before);
}

#[test]
fn an_employed_demesne_keeps_its_overhead_in_the_monastery_sized_store() {
    let rules = rules();
    let data = start_data(Some(house("ulaid", 60, 3)), 0, 0, 0);
    let (mut state, _) = start(&rules, &data, pasture(40, 600)).unwrap();
    let place = &mut state.places[0];
    let demesne_index = building_index(place, "demesne");
    let oats = good(&rules, "oats");

    // Capacity follows the actual standing job places of the mixed methods.
    let places = standing_places(&rules, &place.buildings[demesne_index]).unwrap();
    assert_eq!(
        store_capacity_ml(&rules, &place.buildings[demesne_index]),
        Ok(places * 1_170_000)
    );

    // An empty store has no ages; the replay leaves aged pay here (CK-709).
    place.buildings[demesne_index].stock.fill(0);
    place.buildings[demesne_index].recipe_state.stock_spoilage = spoilage::Ages::default();
    let before = place.buildings[demesne_index].stock[oats];
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    run_daily_economy(
        &rules,
        &mut state,
        Date {
            day: 15,
            ..september_first()
        },
    )
    .unwrap();
    let after = state.places[0].buildings[demesne_index].stock[oats];
    assert!(
        after > before,
        "the 300‰ overhead stays in the demesne's own store"
    );
}

#[test]
fn with_the_demesne_store_full_the_excess_goes_on_by_the_overflow_route() {
    let rules = rules();
    let data = start_data(Some(house("ulaid", 60, 3)), 0, 0, 0);
    let (mut state, _) = start(&rules, &data, pasture(40, 600)).unwrap();
    let oats = good(&rules, "oats");
    let place = &mut state.places[0];
    let demesne_index = building_index(place, "demesne");
    let labourers = kind_index(place, "labourer");
    let cap = building_good_cap(&rules, &place.buildings[demesne_index], oats).unwrap();
    place.buildings[demesne_index].stock[oats] = cap;
    place.pops[labourers].stock[oats] = 0;
    let nobles = kind_index(place, "noble");
    let owner_before = place.pops[nobles].stock[oats];
    // Without the skins of the start (CK-802), with which they would buy oats of the nobles.
    let skins = good(&rules, "sheepskins");
    place.pops[labourers].stock[skins] = 0;
    let key = u32::try_from(skins).unwrap();
    place.pops[labourers].consumption.stock_spoilage.set(key, 0);
    let total_before = total_stored_goods(&rules, place).unwrap()[oats];
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();

    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            day: 15,
            ..september_first()
        },
    )
    .unwrap();
    assert!(ledger.produced[oats] > 0);
    let place = &state.places[0];
    // The labourers opened one unit of the full store for supper, as their part of its food (CK-796).
    let supper = ledger.supper_consumption.as_ref().unwrap();
    let meals = &supper.pantry_meals[&(place.id.clone(), place.pops[labourers].id)];
    assert_eq!(meals[0].opened_units[oats], 1);
    assert_eq!(
        place.buildings[demesne_index].stock[oats],
        cap - 1,
        "the store stays full"
    );
    // The overhead reached the demesne's owners, who have room, and not the labourers as alms (CK-661); nothing is lost on the way.
    assert!(place.pops[nobles].stock[oats] > owner_before);
    assert_eq!(place.pops[labourers].stock[oats], 0);
    let eaten = ledger.daily_consumption.as_ref().unwrap();
    assert_eq!(
        total_stored_goods(&rules, place).unwrap()[oats]
            + eaten.opened[oats]
            + eaten.ticked[oats]
            + ledger.supper_consumption.as_ref().unwrap().opened[oats],
        total_before + ledger.produced[oats] - ledger.lost[oats]
    );
}

#[test]
fn intervening_store_receipt_is_reconciled_before_a_lost_rent() {
    let mut rules = rent_rules();
    let ale = good(&rules, "ale");
    let barley = good(&rules, "barley");
    let hides = good(&rules, "hides");
    rules.goods[ale].pop_limit_milli = 100_000;
    rules.goods[barley].pop_limit_milli = 100_000;
    rules.goods[ale].volume_ml = 1;
    rules.goods[barley].volume_ml = 1;
    rules.goods[hides].volume_ml = 1;
    let tenant = Tenant::new("peasant", "a", 4)
        .with_stock(&[("barley", 252)])
        .job(0, 0, 0);
    let mut place = place_of(&rules, &[("demesne", 1)], vec![tenant], &[("ale", 1000)]);
    place.buildings[0]
        .level_records
        .push(level(0, 0, Some("pasture"), MATURE_PAYDAYS));
    place.buildings[0].stock[hides] =
        u64::try_from(store_capacity_ml(&rules, &place.buildings[0]).unwrap()).unwrap();
    let mut state = EconomyState {
        places: vec![place],
        ..EconomyState::default()
    };
    let date = Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 12,
    };
    let mut ledger = run_closing_payday(&rules, &mut state, date).unwrap();
    assert_eq!(ledger.places[0].production_stock_after[ale], 0);
    assert_eq!(
        receive_pop(&rules, &mut state.places[0].pops[0], ale, 200).unwrap(),
        0
    );
    let before_rent = total_stored_goods(&rules, &state.places[0]).unwrap();
    assert_eq!(before_rent[ale], 200);
    prepare_test_people(&mut state.places[0]);
    ledger.intake_pm = vec![vec![0; state.places[0].pops.len()]];
    let id = state.places[0].id.clone();
    let named = BTreeMap::from([(
        id,
        vec![population::Population::default(); state.places[0].pops.len()],
    )]);
    let prices = vec![state.places[0].prices_milli.clone()];
    place_hiring::monthly_phase(
        &rules,
        &mut state,
        &mut ledger,
        &place_hiring::MonthlyInputs {
            date,
            named: &named,
            shelter: &BTreeMap::new(),
            nearby: &BTreeMap::new(),
            prices: &prices,
            quality: &BTreeMap::new(),
            degree_hours: &BTreeMap::new(),
        },
    )
    .unwrap();
    let entry = &ledger.places[0];
    assert_eq!(entry.intervening_stock_change[ale], 200);
    assert_eq!(entry.settlement_stock_change[ale], -24);
    assert_eq!(entry.lost[ale], 24);
    assert_eq!(
        entry.stock_after,
        total_stored_goods(&rules, &state.places[0]).unwrap()
    );
    for good in 0..rules.goods.len() {
        assert_eq!(
            i128::from(entry.production_stock_after[good])
                + entry.intervening_stock_change[good]
                + entry.settlement_stock_change[good],
            i128::from(entry.stock_after[good])
        );
        assert_eq!(ledger.stock_after[good], entry.stock_after[good]);
        assert_eq!(
            ledger.intervening_stock_change[good],
            entry.intervening_stock_change[good]
        );
        assert_eq!(
            ledger.settlement_stock_change[good],
            entry.settlement_stock_change[good]
        );
    }
}

#[test]
fn the_rent_counters_roll_with_the_existing_counters_on_the_first_and_are_saved() {
    let rules = rent_rules();
    let tenant = Tenant::new("labourer", "a", 2)
        .with_stock(&[("oats", 1)])
        .job(0, 0, 2);
    let mut place = place_of(&rules, &[("demesne", 1)], vec![tenant], &[("oats", 1300)]);
    place.buildings[0].method_levels[0] = 1;
    place.buildings[0].level_records = vec![level(0, 0, Some("pasture"), 13)].into();
    pay_rent(&rules, &mut place, 0, 30);
    // 3 due, one 1.3 unit held: paid 1.3, short 1.7 (the whole store is paid; the rest is unpaid).
    assert_eq!(paid_and_short(&place.pops[0]), (1300, 1700));
    assert!(place.pops[0].short_on_rent);

    // They are saved with the flag, byte for byte.
    let state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![place.clone()],
        trade: TradeCounters::default(),
    };
    let mut loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.to_bytes().unwrap(), state.to_bytes().unwrap());
    assert_eq!(paid_and_short(&loaded.places[0].pops[0]), (1300, 1700));
    assert!(loaded.places[0].pops[0].short_on_rent);

    // The next first of the month rolls them into `last` and starts `current` from zero, where the
    // births and deaths roll.
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    let mut state = loaded;
    run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 10,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let counters = &state.places[0].pops[0].counters;
    assert_eq!(
        (
            counters.last.rent_paid_milli,
            counters.last.rent_short_milli
        ),
        (1300, 1700)
    );
    assert_eq!(
        (
            counters.current.rent_paid_milli,
            counters.current.rent_short_milli
        ),
        (0, 0)
    );
    assert!(counters.closed);
    assert!(
        state.places[0].pops[0].short_on_rent,
        "the flag persists until the next rent pass"
    );
}

#[test]
fn a_two_month_run_with_rent_is_the_same_twice_and_a_save_load_in_the_middle_changes_nothing() {
    let rules = rules();
    let data = start_data(Some(house("ulaid", 40, 2)), 20, 1, 3);
    let (mut start_state, _) = start(&rules, &data, pasture(60, 600)).unwrap();
    for place in &mut start_state.places {
        prepare_test_people(place);
    }
    let from = Date {
        year: 768,
        month: 8,
        day: 20,
        hour: 12,
    };

    let mut first = start_state.clone();
    run_days(&rules, &mut first, from, 62);
    let mut second = start_state.clone();
    run_days(&rules, &mut second, from, 62);
    assert!(
        rent_total(&first) > 0,
        "labourers in the demesne's housing paid rent"
    );
    assert_eq!(
        first.to_bytes().unwrap(),
        second.to_bytes().unwrap(),
        "the same state twice"
    );

    // Save at the middle (after the September 1st pass), load, and carry on: the same end state.
    let mut resumed = start_state;
    let middle = run_days(&rules, &mut resumed, from, 25);
    assert_eq!((middle.month, middle.day), (9, 14));
    let mut resumed = EconomyState::from_bytes(&resumed.to_bytes().unwrap()).unwrap();
    run_days(&rules, &mut resumed, middle, 37);
    assert_eq!(
        first.to_bytes().unwrap(),
        resumed.to_bytes().unwrap(),
        "save and load continue identically"
    );
}
