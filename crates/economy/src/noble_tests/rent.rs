//! Rent assessment, settlement, saved counters and exact arithmetic.

use super::*;

/// What the monthly pass does to the flags on the 1st, before the housing fill.
fn first_of_month(place: &mut PlaceState) {
    for pop in &mut place.pops {
        pop.housed_last = pop.short_on_rent;
    }
}

#[test]
fn the_rent_basket_is_one_persons_necessities_for_the_month_at_local_prices() {
    let rules = rent_rules();
    let place = place_of(&rules, &[], vec![], &[("oats", 1300), ("barley", 1000)]);
    // 30 days at 2,400 kcal a unit: 30 units of oats at 1.3 each is 39.
    assert_eq!(
        rent_basket_milli(&rules, &place, "labourer", 30),
        Ok(39_000)
    );
    assert_eq!(rent_basket_milli(&rules, &place, "peasant", 30), Ok(30_000));
    assert_eq!(
        rent_basket_milli(&rules, &place, "labourer", 28),
        Ok(36_400)
    );
    // Each good rounds up to whole units before it is priced: 7 days of the real oats (18 a unit) is 1.
    let mut slow = rules.clone();
    let oats = good(&slow, "oats");
    slow.goods[oats].kcal = 18 * 2400;
    assert_eq!(rent_basket_milli(&slow, &place, "labourer", 7), Ok(1300));
}

#[test]
fn a_labourer_pop_housed_workers_first_in_a_demesne_pays_a_twentieth_of_the_basket_per_head() {
    let rules = rent_rules();
    let prices = [("oats", 1300)];
    // The pop of 10 workers and 6 dependents, all in the demesne's housing: 16 people, V = 39.
    let labourers = Tenant::new("labourer", "a", 10)
        .dependents(6)
        .with_stock(&[("oats", 100)])
        .job(0, 0, 10);
    let nobles = Tenant::new("noble", "b", 12)
        .dependents(8)
        .with_stock(&[("oats", 100)])
        .job(0, 1, 0);
    let mut place = place_of(&rules, &[("demesne", 1)], vec![labourers, nobles], &prices);
    let ledger = pay_rent(&rules, &mut place, 0, 30);
    let oats = good(&rules, "oats");

    // ⌊16 × 39 / 20⌋ = 31 value units due; the proportional share of 100 oats is 23 units (29.9), and
    // what is owed after it, 1.1, is below one unit: residue, forgiven. The pop is not short.
    assert_eq!(paid_and_short(&place.pops[0]), (29_900, 1100));
    assert_eq!(place.pops[0].stock[oats], 77);
    assert!(!place.pops[0].short_on_rent);
    assert_eq!(
        place.buildings[0].stock[oats], 23,
        "the rent arrives in the building's stockpile"
    );
    assert_eq!(ledger.lost[oats], 0);
    assert_eq!(ledger.stock_after[oats], 200, "nothing left the place");

    // The nobles who own the demesne pay nothing, though they live in it.
    assert_eq!(place.pops[1].counters.current, MonthlyCounters::default());
    assert_eq!(place.pops[1].stock[oats], 100);
}

#[test]
fn two_labourers_with_a_basket_of_39_owe_three() {
    let rules = rent_rules();
    // V = 39 and n = 2 give ⌊2 × 39 / 20⌋ = 3 value units due.
    let labourers = Tenant::new("labourer", "a", 2)
        .with_stock(&[("oats", 10)])
        .job(0, 0, 2);
    let mut place = place_of(
        &rules,
        &[("demesne", 1)],
        vec![labourers],
        &[("oats", 1300)],
    );
    pay_rent(&rules, &mut place, 0, 30);
    // 10 oats are worth 13: more than 3, so the proportional share is 2 units (2.6) and 0.4 is forgiven.
    let (paid, short) = paid_and_short(&place.pops[0]);
    assert_eq!((paid, short), (2600, 400));
    assert_eq!(paid + short, 3000, "the due is three whole value units");
    assert!(!place.pops[0].short_on_rent);
}

#[test]
fn rent_moves_the_paid_goods_spoilage_age() {
    let rules = rent_rules();
    let labourers = Tenant::new("labourer", "a", 2)
        .with_stock(&[("oats", 10)])
        .job(0, 0, 2);
    let mut place = place_of(
        &rules,
        &[("demesne", 1)],
        vec![labourers],
        &[("oats", 1300)],
    );
    let oats = good(&rules, "oats");
    let key = u32::try_from(oats).unwrap();
    place.pops[0].consumption.stock_spoilage.set(key, 500_000);
    pay_rent(&rules, &mut place, 0, 30);
    assert_eq!(place.pops[0].stock[oats], 8);
    assert_eq!(place.pops[0].consumption.stock_spoilage.get(key), 400_000);
    assert_eq!(place.buildings[0].stock[oats], 2);
    assert_eq!(
        place.buildings[0].recipe_state.stock_spoilage.get(key),
        100_000
    );
}

#[test]
fn comfort_set_aside_stays_within_the_holding_when_rent_takes_the_fuel() {
    let rules = rent_rules();
    let wood = good(&rules, "hardwood");
    let labourers = Tenant::new("labourer", "a", 2)
        .with_stock(&[("hardwood", 90)])
        .job(0, 0, 2);
    // Two people owe 3 value units and the 90 loads are worth 0.9, so the rent takes the whole store.
    let mut place = place_of(
        &rules,
        &[("demesne", 1)],
        vec![labourers],
        &[("oats", 1300), ("hardwood", 10)],
    );
    place.dh_months = vec![60_000; 12];
    place.pops[0].consumption.hearth_milli = 700;
    fuel::assign_comfort_with_locks(&rules, &mut place, &contracts::PlaceEstateLocks::default())
        .unwrap();
    assert!(place.pops[0].consumption.comfort_milli > 700);
    let mut state = EconomyState {
        places: vec![place],
        ..EconomyState::default()
    };
    validate_fuel_state(&rules, &state).unwrap();

    let ledger = pay_rent(&rules, &mut state.places[0], 0, 30);

    let place = &state.places[0];
    assert_eq!(paid_and_short(&place.pops[0]), (900, 2_100));
    assert_eq!(place.pops[0].stock[wood], 0);
    assert_eq!(place.buildings[0].stock[wood], 90);
    assert_eq!((ledger.lost[wood], ledger.stock_after[wood]), (0, 90));
    validate_fuel_state(&rules, &state).unwrap();
    let pop = &place.pops[0];
    let holding = fuel::fuel_holding(&rules, &pop.stock, pop.consumption.hearth_milli).unwrap();
    assert!(u128::from(pop.consumption.comfort_milli) <= holding);
}

#[test]
fn peasants_in_a_farm_and_nobles_in_their_own_demesne_pay_nothing() {
    let mut rules = rent_rules();
    rules.housing_milli_per_unit.insert("farm".to_owned(), 3200);
    let peasants = Tenant::new("peasant", "a", 10)
        .dependents(6)
        .with_stock(&[("barley", 50)])
        .job(0, 1, 10);
    let nobles = Tenant::new("noble", "b", 12)
        .dependents(8)
        .with_stock(&[("oats", 50)])
        .job(1, 1, 0);
    let mut place = place_of(
        &rules,
        &[("farm", 1), ("demesne", 1)],
        vec![peasants, nobles],
        &[],
    );
    pay_rent(&rules, &mut place, 0, 30);
    for pop in &place.pops {
        assert_eq!(pop.counters.current, MonthlyCounters::default());
        assert!(!pop.short_on_rent);
    }
    assert_eq!(place.pops[0].stock[good(&rules, "barley")], 50);
    assert_eq!(place.pops[1].stock[good(&rules, "oats")], 50);
    assert_eq!(place.buildings[1].stock, vec![0; rules.goods.len()]);
}

#[test]
fn spare_housed_people_pay_where_they_land_and_a_mixed_overflow_charges_only_the_demesne_tenant() {
    let rules = rules_with_small_housing();
    let prices = [("oats", 2000), ("barley", 1000)];
    // A noble owner fills the demesne's only place and a farm owner the farm's. A peasant and a
    // labourer, each one person with no work, have nowhere: one overflows into each building.
    let tenants = vec![
        Tenant::new("noble", "n", 1).job(0, 1, 0),
        Tenant::new("peasant", "f", 1).job(1, 1, 0),
        Tenant::new("peasant", "p", 1).with_stock(&[("barley", 10)]),
        Tenant::new("labourer", "l", 1).with_stock(&[("oats", 10)]),
    ];
    let mut place = place_of(&rules, &[("demesne", 1), ("farm", 1)], tenants, &prices);
    let fill = housing_fill(&rules, &place, 0).unwrap();
    // The stated allocation: the peasant, first in the pop order, is in the demesne; the labourer in the farm.
    assert_eq!(fill.housed, [[1, 0], [0, 1], [1, 0], [0, 1]]);
    pay_rent(&rules, &mut place, 0, 30);

    // Only the peasant pays, by its own diet: V = 30 barley at 1.0, n = 1, ⌊30 / 20⌋ = 1 value unit,
    // a unit of barley. The labourer's own basket (60) would have charged 3.
    assert_eq!(paid_and_short(&place.pops[2]), (1000, 0));
    assert_eq!(place.pops[2].stock[good(&rules, "barley")], 9);
    // The steward is paid, so the demesne has storage for the rent.
    assert_eq!(place.buildings[0].stock[good(&rules, "barley")], 1);
    assert_eq!(place.pops[3].stock[good(&rules, "barley")], 0);
    assert_eq!(place.pops[3].counters.current, MonthlyCounters::default());
    assert_eq!(place.pops[3].stock[good(&rules, "oats")], 10);
}

#[test]
fn a_full_demesne_store_with_two_tenants_debits_both_before_the_receipt_goes_on_by_the_overflow_route()
 {
    let rules = rent_rules();
    let prices = [("oats", 1000), ("ale", 5000)];
    // Four people each, V = 28 on a 28-day month: ⌊4 × 28 / 20⌋ = 5 value units owed by each.
    let first = Tenant::new("labourer", "a", 4).job(0, 0, 4);
    let second = Tenant::new("labourer", "b", 4)
        .with_stock(&[("ale", 1)])
        .job(0, 0, 4);
    let mut place = place_of(&rules, &[("demesne", 1)], vec![first, second], &prices);
    let ale = good(&rules, "ale");
    let cap = building_good_cap(&rules, &place.buildings[0], ale).unwrap();
    place.buildings[0].stock[ale] = cap;
    let before = total_stored_goods(&rules, &place).unwrap();

    let ledger = pay_rent(&rules, &mut place, 0, 28);
    // The first has nothing: short, flagged, pays nothing. The second's one unit is worth exactly 5: paid whole.
    assert_eq!(paid_and_short(&place.pops[0]), (0, 5000));
    assert!(place.pops[0].short_on_rent);
    assert_eq!(paid_and_short(&place.pops[1]), (5000, 0));
    assert!(
        !place.pops[1].short_on_rent,
        "a store worth exactly the due is not short"
    );
    // The store was full, so the unit went on by the overflow route (alms: labourers first, in pop
    // order) after both debits: the first, short tenant received it, and it did not fund its own rent.
    assert_eq!(place.buildings[0].stock[ale], cap);
    assert_eq!(place.pops[1].stock[ale], 0);
    assert_eq!(place.pops[0].stock[ale], 1);
    // Conservation per good: the debits equal the building's gain plus what the overhead path forwarded.
    assert_eq!(total_stored_goods(&rules, &place).unwrap(), before);
    assert_eq!(ledger.lost, vec![0; rules.goods.len()]);
}

#[test]
fn a_rent_no_store_can_take_is_lost_and_booked_as_the_overheads_loss_is() {
    let mut rules = rent_rules();
    // Ale cannot be kept anywhere here: no building store, no pop store.
    let ale = good(&rules, "ale");
    rules.goods[ale].pop_limit_milli = 0;
    let tenant = Tenant::new("labourer", "a", 4)
        .with_stock(&[("ale", 1)])
        .job(0, 0, 4);
    let mut place = place_of(
        &rules,
        &[("demesne", 1)],
        vec![tenant],
        &[("oats", 1000), ("ale", 5000)],
    );
    let ledger = pay_rent(&rules, &mut place, 0, 28);
    assert_eq!(paid_and_short(&place.pops[0]), (5000, 0));
    assert_eq!(ledger.lost[ale], 1);
    assert_eq!(place.counters.current.losses, 1);
    assert_eq!(place.counters.current.lost[ale], 1);
    assert_eq!(
        ledger.stock_after[ale], 0,
        "the closing stock follows the loss"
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
        .push(tests::level(0, 0, Some("pasture"), MATURE_PAYDAYS));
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
    tests::prepare_test_people(&mut state.places[0]);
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
fn rent_is_paid_in_whole_units_and_the_remainder_is_forgiven() {
    // A due of 7 against one unit each of two goods worth 5: the proportional shares are 0 and 0,
    // then one unit of the first (ties in rules order) is taken; 2 are left, below any unit: residue.
    assert_eq!(
        rent_payment_units(&[5000, 5000], &[1, 1], 10_000, 7000).unwrap(),
        [1, 0]
    );
    // A store worth no more than the due is paid whole.
    assert_eq!(
        rent_payment_units(&[5000, 5000], &[1, 1], 10_000, 10_000).unwrap(),
        [1, 1]
    );
    assert_eq!(
        rent_payment_units(&[5000, 5000], &[1, 1], 10_000, 12_000).unwrap(),
        [1, 1]
    );
    // Unequal prices: shares ⌊20·4/36⌋ = 2, ⌊20·5/36⌋ = 2 and ⌊20·2/36⌋ = 1 take 17; of the 3 still owed
    // only the second and third goods have stock left at a price within it, and the cheapest, the
    // second, gives one unit; 1 is left, below any unit.
    assert_eq!(
        rent_payment_units(&[3000, 2000, 7000], &[4, 5, 2], 36_000, 20_000).unwrap(),
        [2, 3, 1]
    );
    // The cheapest unit that fits goes first, taken as many times as fits in one step: a share of 4 units
    // of the first good, then the 2 still owed in one step.
    assert_eq!(
        rent_payment_units(&[1000, 4000], &[10, 1], 14_000, 6000).unwrap(),
        [6, 0]
    );
    // A good with no stock is never taken.
    assert_eq!(
        rent_payment_units(&[1000, 4000], &[0, 5], 20_000, 8000).unwrap(),
        [0, 2]
    );
}

#[test]
fn a_due_of_7_against_two_goods_worth_5_pays_one_unit_forgives_2_and_does_not_flag_the_pop() {
    let rules = rent_rules();
    // Value 7 due: n = 1 and V = 140 give ⌊140 / 20⌋ = 7 on a 28-day month at 5 an oat unit.
    let tenant = Tenant::new("labourer", "a", 1)
        .with_stock(&[("oats", 1), ("ale", 1)])
        .job(0, 0, 1);
    let mut place = place_of(
        &rules,
        &[("demesne", 1)],
        vec![tenant],
        &[("oats", 5000), ("ale", 5000)],
    );
    pay_rent(&rules, &mut place, 0, 28);
    assert_eq!(
        paid_and_short(&place.pops[0]),
        (5000, 2000),
        "paid 5, short 2 (the residue)"
    );
    assert!(!place.pops[0].short_on_rent, "residue alone does not flag");
    let oats = good(&rules, "oats");
    let ale = good(&rules, "ale");
    assert_eq!(
        (place.pops[0].stock[oats], place.pops[0].stock[ale]),
        (0, 1),
        "one unit, in rules order"
    );
}

#[test]
fn a_pop_that_cannot_pay_pays_what_it_has_is_flagged_and_housed_last_until_a_clean_month() {
    let rules = {
        let mut rules = rent_rules();
        rules
            .housing_milli_per_unit
            .insert("demesne".to_owned(), 200);
        rules
    };
    let prices = [("oats", 2000)];
    // One spare place; both labourers have one person. V = 60, so one person owes 3 value units.
    let poor = Tenant::new("labourer", "a", 1).with_stock(&[("oats", 1)]);
    let rich = Tenant::new("labourer", "b", 1).with_stock(&[("oats", 10)]);
    let mut place = place_of(&rules, &[("demesne", 1)], vec![poor, rich], &prices);
    let fill = housing_fill(&rules, &place, 5).unwrap();
    assert_eq!(
        fill.housed,
        [[1], [0]],
        "a tie in the award goes to the first pop"
    );

    // Month 1: the first pays everything it has (a unit, 2) against 3 due, and is flagged.
    pay_rent(&rules, &mut place, 5, 30);
    assert_eq!(paid_and_short(&place.pops[0]), (2000, 1000));
    assert!(place.pops[0].short_on_rent);
    assert!(!place.pops[1].short_on_rent);
    // The demesne has no paid worker here, so its store holds nothing: the debited unit went on by the
    // alms route (labourers first), after the debit, and came back to the only labourer in line.
    assert_eq!(
        total_stored_goods(&rules, &place).unwrap()[good(&rules, "oats")],
        11
    );

    // The same month's live housing still applies last month's priority: the result waits for the 1st.
    assert_eq!(housing_fill(&rules, &place, 5).unwrap().housed, [[1], [0]]);

    // Month 2: on the 1st the result takes effect. The flagged pop is housed last; the other gets
    // the place and pays. The first, in makeshift shelter, owes nothing, so its flag clears.
    first_of_month(&mut place);
    let fill = housing_fill(&rules, &place, 5).unwrap();
    assert_eq!(fill.housed, [[0], [1]]);
    pay_rent(&rules, &mut place, 5, 30);
    assert!(
        !place.pops[0].short_on_rent,
        "a month without a shortfall clears the flag"
    );
    assert!(place.pops[1].counters.current.rent_paid_milli > 0);
    assert!(!place.pops[1].short_on_rent);

    // Month 3: no flag is left, and the first pop is first in the tie again.
    assert_eq!(
        housing_fill(&rules, &place, 5).unwrap().housed,
        [[0], [1]],
        "still month 2's priority"
    );
    first_of_month(&mut place);
    let fill = housing_fill(&rules, &place, 5).unwrap();
    assert_eq!(fill.housed, [[1], [0]]);
}

#[test]
fn the_rent_counters_roll_with_the_existing_counters_on_the_first_and_are_saved() {
    let rules = rent_rules();
    let tenant = Tenant::new("labourer", "a", 2)
        .with_stock(&[("oats", 1)])
        .job(0, 0, 2);
    let mut place = place_of(&rules, &[("demesne", 1)], vec![tenant], &[("oats", 1300)]);
    place.buildings[0].method_levels[0] = 1;
    place.buildings[0].level_records = vec![tests::level(0, 0, Some("pasture"), 13)].into();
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

// ---------------------------------------------------------------- determinism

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
fn a_two_month_run_with_rent_is_the_same_twice_and_a_save_load_in_the_middle_changes_nothing() {
    let rules = rules();
    let data = start_data(Some(house("ulaid", 40, 2)), 20, 1, 3);
    let (mut start_state, _) = start(&rules, &data, pasture(60, 600)).unwrap();
    for place in &mut start_state.places {
        tests::prepare_test_people(place);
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

// ---------------------------------------------------------------- exact rent arithmetic

#[test]
fn a_product_wider_than_128_bits_is_divided_exactly() {
    let top = u128::MAX;
    for (a, b, c, expected) in [
        (
            1_u128 << 100,
            1_u128 << 100,
            1_u128 << 100,
            Some(1_u128 << 100),
        ),
        (top, top, top, Some(top)),
        (
            (1 << 127) + 5,
            3,
            7,
            Some(72_917_650_054_486_813_599_294_558_735_378_902_457),
        ),
        (
            (1 << 127) + 12_345,
            (1 << 126) + 999,
            (1 << 127) + 1,
            Some(85_070_591_730_234_615_865_843_651_857_942_060_035),
        ),
        (
            3_458_764_513_820_540_928_000,
            1 << 60,
            3_458_764_513_820_540_928_000 * 2,
            Some(1 << 59),
        ),
        // The quotient does not fit, or the divisor is zero.
        (top, top - 1, top - 2, None),
        (
            3 * 10_u128.pow(38),
            7 * 10_u128.pow(37),
            5 * 10_u128.pow(30),
            None,
        ),
        (1, 1, 0, None),
        // A product that fits takes the plain path.
        (10, 7, 3, Some(23)),
    ] {
        assert_eq!(mul_div_floor(a, b, c), expected, "{a} * {b} / {c}");
    }
}

#[test]
fn a_proportional_share_of_a_huge_store_is_exact_and_does_not_panic() {
    // 2^60 units each of two goods at 1 and 2: the store is worth 3 × 2^60 × 1000 and half is due.
    // The product of the due and the units does not fit 128 bits, the shares are exactly 2^59 each.
    let units = 1_u64 << 60;
    let store = u128::from(units) * 1000 + u128::from(units) * 2000;
    assert_eq!(
        rent_payment_units(&[1000, 2000], &[units, units], store, store / 2).unwrap(),
        [units / 2, units / 2]
    );
}

#[test]
fn a_rent_counter_past_u64_is_a_named_error_never_a_silent_cap() {
    let rules = rent_rules();
    // 2^56 paying heads with a 39-unit monthly basket and an empty store owe 140512308373959475000
    // thousandths: more than a counter can hold.
    let tenant = Tenant::new("labourer", "a", 1);
    let mut place = place_of(&rules, &[("demesne", 1)], vec![tenant], &[("oats", 1300)]);
    let fill = HousingFill {
        housed: vec![vec![1 << 56]],
        ..HousingFill::default()
    };
    let mut ledger =
        PlaceProductionLedger::new("fixture", rules.goods.len(), rules.herd_species.len());
    ledger.stock_after = total_stored_goods(&rules, &place).unwrap();
    let error = collect_monthly_rent(&rules, &mut place, &fill, 30, &mut ledger).unwrap_err();
    assert_eq!(
        (error.entry.as_str(), error.problem.as_str()),
        ("counters.rent", "rent counter exceeds u64")
    );
}

#[test]
fn ck894_rent_takes_no_grain_that_the_tenants_need_to_the_harvest() {
    let mut rules = rent_rules();
    let [oats, eels] = ["oats", "eels"].map(|id| good(&rules, id));
    for diet in rules.diet_profiles.values_mut() {
        *diet = BTreeMap::from([("eels".to_owned(), 1000)]);
    }
    rules.goods[eels].spoil_ppm = 0;
    rules.goods[oats].spoil_ppm = 1_000;
    // The farm keeps grain badly, so its tenants eat what is there first.
    let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    farm.unwrap().spoil_pm.default_pm = 2_000;
    let labourers = Tenant::new("labourer", "a", 10).job(0, 0, 10);
    let nobles = Tenant::new("noble", "b", 12).job(0, 1, 0);
    let mut place = place_of(
        &rules,
        &[("demesne", 1), ("farm", 1)],
        vec![labourers, nobles],
        &[("oats", 1_000), ("eels", 1_000)],
    );
    swap_tests::small(&mut place, 10);
    swap_tests::own(&mut place, 1, 0, 1);
    // Ten days to the end of the harvest month, and a bushel for each.
    let date = fixtures::noon(768, 9, 21);
    place.now = ck_sim::GameTime::from_date(date).unwrap();
    let burn = food_energy::household_burn(&rules, &place, 0)
        .unwrap()
        .total;
    food_plan::tests::mark(&mut rules.goods[oats]);
    rules.goods[oats].unmilled_kcal = burn / 2;
    // An eel is a day in full. The two that go for the rent have to be kept in grain instead.
    rules.goods[eels].kcal = burn;
    let rules = rules.clone();
    let fill = HousingFill {
        housed: vec![vec![1_000_000, 0], vec![0, 0]],
        ..HousingFill::default()
    };
    let none = contracts::PlaceEstateLocks::default();
    let hold = contracts::EstateHold {
        pop: place.pops[1].id,
        place: place.id.clone(),
        buildings: BTreeMap::from([(
            1,
            BTreeMap::from([(contracts::Resource::Good(u32::try_from(oats).unwrap()), 12)]),
        )]),
        ..Default::default()
    };
    // Its own store, its farm, its ready food, whether an estate holds what is in the farm, and what the rent leaves it of the store.
    for (store, barn, ready, estate, left) in [
        (14, 0, 0, false, 10),
        (14, 0, 2, false, 10),
        (14, 12, 0, false, 0),
        (14, 12, 0, true, 10),
    ] {
        let mut place = place.clone();
        place.pops[0].stock[oats] = store;
        place.pops[0].stock[eels] = ready;
        place.buildings[1].stock[oats] = barn;
        let mut locks = none.clone();
        if estate {
            let mut book = contracts::ContractBook::default();
            book.estates.insert(70, hold.clone());
            locks = contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
        }
        let mut ledger =
            PlaceProductionLedger::new("fixture", rules.goods.len(), rules.herd_species.len());
        ledger.stock_after = total_stored_goods(&rules, &place).unwrap();
        collect_monthly_rent_traced(&rules, &mut place, &fill, 30, &locks, &mut ledger).unwrap();
        let case = (store, barn, ready, estate);
        assert_eq!(place.pops[0].stock[eels], 0, "{case:?}");
        assert!(place.pops[0].short_on_rent, "{case:?}");
        assert_eq!(place.pops[0].stock[oats], left, "{case:?}");
        let kept = food_plan::kept_at(&rules, &place, 0, &locks).unwrap();
        let in_store = kept.at(food_plan::GrainPlace::Store, oats);
        assert_eq!(in_store, left, "{case:?}");
    }
}
