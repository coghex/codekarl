//! CK-789: money set aside for a food that nobody sells pays first for the inputs that the home's own work makes it from.

use super::*;
use crate::budget::second_sharing::InputPart;

const CHEESE: usize = 0;
const GRAIN: usize = 1;
const SALT: usize = 2;
const FISH: usize = 3;
const FUEL: usize = 4;

/// Units, their worth and what is paid of both.
type Paid = (u128, u128);

fn want(tier: usize, units: u128, value: u128, destination: Destination) -> Want {
    Want {
        tier,
        units,
        value,
        funded: 0,
        funded_value: 0,
        destination,
    }
}

fn food(tier: usize, value: u128, good: usize) -> Want {
    want(tier, value, value, Destination::Household(good))
}

fn input(units: u128, value: u128, good: usize) -> Want {
    want(
        2,
        units,
        value,
        Destination::BuildingInput { building: 0, good },
    )
}

fn thirds(value: u128) -> ExactRatio {
    ExactRatio::from_unsigned(value, 3)
}

/// What the second sharing gives each wish, with what is left for the looks: of each unsold food and for the later steps.
fn share(
    budget: u128,
    rows: &[Want],
    inputs: &[(usize, Vec<InputPart<'_>>)],
    unsold: &[usize],
) -> (Vec<Paid>, Vec<(usize, u128)>, u128) {
    let mut rows = rows.to_vec();
    fund(&mut rows, budget).unwrap();
    let handed = fund_again(
        &mut rows,
        budget,
        false,
        &Fewer::default(),
        inputs,
        |wish| match wish {
            Destination::Household(good)
            | Destination::Mend { good, .. }
            | Destination::BuildingInput { good, .. } => !unsold.contains(&good),
            _ => true,
        },
    )
    .unwrap();
    let paid = rows.iter().map(|row| (row.funded, row.funded_value));
    (
        paid.collect(),
        handed.redirect.into_iter().collect(),
        handed.later,
    )
}

#[test]
fn the_dairys_salt_is_paid_from_the_money_for_cheese() {
    let rows = [
        food(0, 600, CHEESE),
        food(0, 800, GRAIN),
        input(100, 100, SALT),
    ];
    let dairy = [(2, vec![(100_u128.into(), &[CHEESE][..])])];
    for (budget, cheese, grain, left) in [(1000, 428, 800, 328), (700, 300, 600, 200)] {
        let (paid, redirect, later) = share(budget, &rows, &dairy, &[CHEESE]);
        assert_eq!(paid, [(cheese, cheese), (grain, grain), (100, 100)]);
        assert_eq!((redirect, later), (vec![(CHEESE, left)], 0));
    }
    // Without the dairy, or with nobody selling salt, the grain has it all.
    for (budget, grain) in [(1000, 800), (700, 700)] {
        assert_eq!(
            share(budget, &rows[..2], &[], &[CHEESE]).0[1],
            (grain, grain)
        );
        let (paid, ..) = share(budget, &rows, &[], &[CHEESE, SALT]);
        assert_eq!(paid[1..], [(grain, grain), (0, 0)]);
    }
}

#[test]
fn an_input_takes_no_more_than_the_foods_money_and_the_rest_in_its_step() {
    let dairy = |value: u128| [(1, vec![(value.into(), &[CHEESE][..])])];
    let rows = [food(0, 300, CHEESE), input(400, 400, SALT)];
    let (paid, redirect, later) = share(500, &rows, &dairy(400), &[CHEESE]);
    assert_eq!(paid[1], (400, 400));
    assert_eq!((redirect, later), (vec![(CHEESE, 0)], 100));
    // Its other 200 share the 100 that the needs leave with another wish of the step.
    let rows = [rows[0], input(500, 500, SALT), input(200, 200, FUEL)];
    let (paid, redirect, later) = share(400, &rows, &dairy(500), &[CHEESE]);
    assert_eq!(paid[1..], [(350, 350), (50, 50)]);
    assert_eq!((redirect, later), (vec![(CHEESE, 0)], 0));
}

#[test]
fn each_food_pays_for_its_own_part() {
    let parts = vec![(100_u128.into(), &[CHEESE][..]), (300_u128.into(), &[FISH])];
    let rows = [
        food(0, 500, CHEESE),
        food(1, 200, FISH),
        input(400, 400, SALT),
    ];
    let inputs = [(2, parts)];
    // Nothing was set aside for the fish.
    let (paid, redirect, _) = share(500, &rows, &inputs, &[CHEESE, FISH]);
    assert_eq!(paid[1..], [(0, 0), (100, 100)]);
    assert_eq!(redirect, [(CHEESE, 400), (FISH, 0)]);
    // Somebody sells it: its wish shares what the cheese leaves.
    let (paid, redirect, _) = share(500, &rows, &inputs, &[CHEESE]);
    assert_eq!(paid[1..], [(200, 200), (100, 100)]);
    assert_eq!(redirect, [(CHEESE, 400)]);
}

#[test]
fn one_recipes_two_foods_pay_once_and_two_inputs_share_one_foods_money() {
    let rows = [
        food(0, 200, CHEESE),
        food(0, 150, FISH),
        input(300, 300, SALT),
    ];
    let both = [(2, vec![(300_u128.into(), &[CHEESE, FISH][..])])];
    let (paid, redirect, _) = share(350, &rows, &both, &[CHEESE, FISH]);
    assert_eq!(paid[2], (300, 300));
    assert_eq!(redirect, [(CHEESE, 0), (FISH, 50)]);

    let rows = [
        food(0, 150, FISH),
        input(100, 100, SALT),
        input(100, 100, FUEL),
    ];
    let curing = [1, 2].map(|row| (row, vec![(100_u128.into(), &[FISH][..])]));
    let (paid, ..) = share(150, &rows, &curing, &[FISH]);
    assert_eq!(paid[1..], [(100, 100), (50, 50)]);
}

#[test]
fn an_input_is_paid_in_whole_units() {
    let run = |foods: [u128; 2], spare: u128| {
        let rows = [
            food(0, foods[0], CHEESE),
            food(0, foods[1], FISH),
            input(1, 15, SALT),
        ];
        let parts = vec![(10_u128.into(), &[CHEESE][..]), (5_u128.into(), &[FISH])];
        let budget = foods[0] + foods[1] + spare;
        let (paid, redirect, later) = share(budget, &rows, &[(2, parts)], &[CHEESE, FISH]);
        (paid[2], redirect[0].1, redirect[1].1, later)
    };
    assert_eq!(run([10, 5], 0), ((1, 15), 0, 0, 0));
    // A thousandth too little buys nothing and takes nothing.
    assert_eq!(run([10, 4], 0), ((0, 0), 10, 4, 0));
    // The later steps pay what is missing, and keep what is not needed.
    assert_eq!(run([10, 0], 5), ((1, 15), 0, 0, 0));
    assert_eq!(run([10, 0], 7), ((1, 15), 0, 0, 2));
}

#[test]
fn an_odd_remainder_is_paid_in_the_order_of_the_parts() {
    let foods = [CHEESE, GRAIN, FISH].map(|good| food(0, 900, good));
    let rows = [&foods[..], &[input(1, 1000, SALT)]].concat();
    let parts = [&[CHEESE], &[GRAIN], &[FISH]].map(|food| (thirds(1000), &food[..]));
    let unsold = [CHEESE, GRAIN, FISH];
    let (paid, redirect, _) = share(2700, &rows, &[(3, parts.to_vec())], &unsold);
    assert_eq!(paid[3], (1, 1000));
    assert_eq!(redirect, [(CHEESE, 566), (GRAIN, 567), (FISH, 567)]);
    // Three parts of a sixth each for either of two foods with 500: neither pays more than it has.
    let rows = [
        food(0, 500, CHEESE),
        food(0, 500, FISH),
        input(1, 1000, SALT),
    ];
    let sixth = |food| (thirds(500), food);
    let parts = [&[CHEESE], &[CHEESE], &[CHEESE], &[FISH], &[FISH], &[FISH]];
    let parts = parts.map(|food| sixth(&food[..])).to_vec();
    let (paid, redirect, _) = share(1000, &rows, &[(2, parts)], &[CHEESE, FISH]);
    assert_eq!(paid[2], (1, 1000));
    assert_eq!(redirect, [(CHEESE, 0), (FISH, 0)]);
}

#[test]
fn only_the_need_steps_have_such_money_and_a_first_purchase_is_one() {
    let dairy = |row| [(row, vec![(100_u128.into(), &[CHEESE][..])])];
    let rows = [
        food(0, 50, CHEESE),
        food(1, 50, CHEESE),
        input(100, 100, SALT),
    ];
    let (paid, ..) = share(100, &rows, &dairy(2), &[CHEESE]);
    assert_eq!(paid[2], (100, 100));
    let comfort = [
        food(0, 100, GRAIN),
        input(100, 100, SALT),
        food(4, 100, CHEESE),
    ];
    let (paid, redirect, _) = share(100, &comfort, &dairy(1), &[CHEESE]);
    assert_eq!(paid, [(100, 100), (0, 0), (0, 0)]);
    assert!(redirect.is_empty());
    // The near need of grain and the first purchase keep their money, and the salt takes of what the cheese had after them.
    let mend = |good| Destination::Mend { good, rank: 0 };
    let first = |good| want(1, 400, 400, mend(good));
    let rows = [
        food(0, 300, GRAIN),
        first(FISH),
        food(1, 600, CHEESE),
        input(100, 100, SALT),
    ];
    let (paid, redirect, _) = share(1000, &rows, &dairy(3), &[CHEESE]);
    assert_eq!(paid, [(300, 300), (400, 400), (300, 300), (100, 100)]);
    assert_eq!(redirect, [(CHEESE, 200)]);
    let (paid, ..) = share(
        700,
        &[rows[0], first(CHEESE), rows[3]],
        &dairy(2),
        &[CHEESE],
    );
    assert_eq!(paid[2], (100, 100));
}

#[test]
fn ck872_only_the_units_a_row_can_count_on_are_paid() {
    let rows = [
        food(0, 600, CHEESE),
        input(100, 100, SALT),
        input(50, 50, FISH),
    ];
    let share = |limit: u128| {
        let mut rows = rows.to_vec();
        fund(&mut rows, 700).unwrap();
        let salt = up_to(&rows[1], limit).unwrap();
        let mut dairy = Vec::new();
        if salt.value > 0 {
            dairy.push((1, vec![(salt.value.into(), &[CHEESE][..])]));
        }
        let fewer = Fewer {
            units: BTreeMap::from([(1, limit)]),
            ..Fewer::default()
        };
        let sold = |wish| wish != Destination::Household(CHEESE);
        let handed = fund_again(&mut rows, 700, false, &fewer, &dairy, sold).unwrap();
        // The wishes stay whole for the report.
        assert_eq!((rows[1].units, rows[1].value), (100, 100));
        let paid = [rows[1].funded, rows[2].funded];
        (paid, handed.redirect[&CHEESE], handed.later)
    };
    // The money for cheese pays for 40 units of salt, and what the needs leave for the fish.
    assert_eq!(share(40), ([40, 50], 560, 50));
    assert_eq!(share(0), ([0, 50], 600, 50));
}
