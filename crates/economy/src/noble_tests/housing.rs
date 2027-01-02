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

// ---------------------------------------------------------------- the live view and the month boundary
