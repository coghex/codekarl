//! Housing allocation, priority and live month-boundary view.

use super::*;

// ---------------------------------------------------------------- housing: the pop × building allocation

#[test]
fn the_people_table_conserves_both_totals_and_follows_the_tie_order() {
    // Two pops of one person and two buildings of one place: every cell ties at remainder 1, so the
    // first pop, in the order given, takes the first building.
    assert_eq!(
        allocate_people(&[1, 1], &[1, 1], &[0, 1]).unwrap(),
        [[1, 0], [0, 1]]
    );
    assert_eq!(
        allocate_people(&[1, 1], &[1, 1], &[1, 0]).unwrap(),
        [[0, 1], [1, 0]]
    );

    // Proportions first: 5 people over places of 3 and 7 give the floors, then the largest remainders.
    let table = allocate_people(&[2, 3], &[3, 2], &[0, 1]).unwrap();
    assert_eq!(
        table
            .iter()
            .map(|row| row.iter().sum::<u64>())
            .collect::<Vec<_>>(),
        [2, 3]
    );
    assert_eq!(
        (0..2)
            .map(|column| table.iter().map(|row| row[column]).sum::<u64>())
            .collect::<Vec<_>>(),
        [3, 2]
    );
    // The shares are 1.2, 0.8, 1.8 and 1.2: floors 1, 0, 1 and 1, then the two largest remainders (the
    // .8 cells) take the two units left.
    assert_eq!(table, [[1, 1], [2, 1]]);

    // An empty table and unbalanced totals.
    assert_eq!(allocate_people(&[0, 0], &[0], &[0, 1]).unwrap(), [[0], [0]]);
    assert!(allocate_people(&[2], &[1], &[0]).is_err());
}

#[test]
fn the_table_balances_for_every_small_set_of_totals_in_either_order() {
    for (a, b, c) in
        (0..=4).flat_map(|a| (0..=4).flat_map(move |b| (0..=4).map(move |c| (a, b, c))))
    {
        let rows = [a, b, c];
        let total = a + b + c;
        for first in 0..=total {
            let columns = [first, total - first];
            for order in [[0, 1, 2], [2, 0, 1], [1, 2, 0]] {
                let table = allocate_people(&rows, &columns, &order).unwrap();
                for (row, wanted) in table.iter().zip(rows) {
                    assert_eq!(row.iter().sum::<u64>(), wanted, "{rows:?} {columns:?}");
                }
                for (column, wanted) in columns.into_iter().enumerate() {
                    assert_eq!(
                        table.iter().map(|row| row[column]).sum::<u64>(),
                        wanted,
                        "{rows:?} {columns:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn ck499_housing_uses_the_saved_condition_factor() {
    let mut rules = rules_with_small_housing();
    rules.housing_milli_per_unit.insert("farm".into(), 2000);
    let mut place = place_of(
        &rules,
        &[("farm", 1)],
        vec![Tenant::new("peasant", "a", 10)],
        &[],
    );
    place.buildings[0].condition.value = 30_000;
    assert_eq!(housing_fill(&rules, &place, 0).unwrap().basic_capacity, 5);
    place.buildings[0].condition.value = 72_000;
    assert_eq!(housing_fill(&rules, &place, 0).unwrap().basic_capacity, 10);
    place.buildings[0].condition.value = 0;
    assert_eq!(housing_fill(&rules, &place, 0).unwrap().basic_capacity, 0);
}

#[test]
fn a_short_pop_is_housed_last_in_the_spare_step_behind_those_who_paid_in_full() {
    let rules = rules_with_small_housing();
    let make = |flagged: bool| {
        let unflagged = Tenant::new("labourer", "a", 1);
        let short = Tenant::new("labourer", "b", 2);
        place_of(
            &rules,
            &[("demesne", 1)],
            vec![unflagged, if flagged { short.flagged() } else { short }],
            &[],
        )
    };
    // One spare place, an unflagged pop with one unhoused person and a flagged pop with two.
    let fill = housing_fill(&rules, &make(true), 10).unwrap();
    assert_eq!(
        (fill.pops[0].basic, fill.pops[0].makeshift),
        (1, 0),
        "the unflagged person gets the place"
    );
    assert_eq!((fill.pops[1].basic, fill.pops[1].makeshift), (0, 2));
    // Without the flag the plain award gives it to the pop with the larger remainder, the second.
    let plain = housing_fill(&rules, &make(false), 10).unwrap();
    assert_eq!(
        (plain.pops[0].basic, plain.pops[1].basic),
        (0, 1),
        "today's award alone"
    );
    assert_eq!(plain.housed[1], [1]);
}

#[test]
fn with_spare_places_for_everyone_the_flag_changes_nothing() {
    let rules = rules();
    let tenants = |flagged| {
        vec![
            Tenant::new("labourer", "a", 3),
            if flagged {
                Tenant::new("labourer", "b", 4).flagged()
            } else {
                Tenant::new("labourer", "b", 4)
            },
        ]
    };
    let one = housing_fill(
        &rules,
        &place_of(&rules, &[("demesne", 1)], tenants(true), &[]),
        0,
    )
    .unwrap();
    let two = housing_fill(
        &rules,
        &place_of(&rules, &[("demesne", 1)], tenants(false), &[]),
        0,
    )
    .unwrap();
    assert_eq!(one, two);
    assert_eq!(one.housed, [[3], [4]]);
}

#[test]
fn two_pops_two_buildings_each_with_one_spare_place_only_the_demesne_tenant_pays() {
    let rules = rules_with_small_housing();
    let prices = [("oats", 2000), ("barley", 1000)];
    let place =
        |tenants: Vec<Tenant>| place_of(&rules, &[("demesne", 1), ("farm", 1)], tenants, &prices);
    let labourer = || Tenant::new("labourer", "a", 1).with_stock(&[("oats", 10)]);
    let peasant = || Tenant::new("peasant", "b", 1).with_stock(&[("barley", 10)]);

    let fill = housing_fill(&rules, &place(vec![labourer(), peasant()]), 0).unwrap();
    assert_eq!(
        fill.housed,
        [[1, 0], [0, 1]],
        "the first pop takes the first building on the tie"
    );
    assert_eq!(fill.building_occupants, [1, 1]);
    assert_eq!(
        fill.pops.iter().map(|pop| pop.basic).collect::<Vec<_>>(),
        [1, 1]
    );

    // Flagged pops come after the others in the tie order: the peasant, unflagged, takes the demesne.
    let flagged_first = place(vec![labourer().flagged(), peasant()]);
    let fill = housing_fill(&rules, &flagged_first, 0).unwrap();
    assert_eq!(fill.housed, [[0, 1], [1, 0]]);

    // Rent: only the person in the demesne pays; the farm's tenant pays nothing.
    let mut place = place(vec![labourer(), peasant()]);
    let fill = housing_fill(&rules, &place, 0).unwrap();
    let mut ledger =
        PlaceProductionLedger::new("fixture", rules.goods.len(), rules.herd_species.len());
    ledger.stock_after = total_stored_goods(&rules, &place).unwrap();
    collect_monthly_rent(&rules, &mut place, &fill, 30, &mut ledger).unwrap();
    assert_eq!(
        paid_and_short(&place.pops[0]),
        (2000, 1000),
        "3 due, one unit of oats at 2"
    );
    assert_eq!(place.pops[1].counters.current, MonthlyCounters::default());
    assert_eq!(place.pops[1].stock[good(&rules, "barley")], 10);
}

// ---------------------------------------------------------------- the live view and the month boundary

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
    place.buildings[0].level_records = vec![tests::level(0, 0, Some("pasture"), 13)].into();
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
    tests::prepare_test_people(&mut state.places[0]);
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
