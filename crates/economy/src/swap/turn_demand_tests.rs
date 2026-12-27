//! Direct comparison with the CK-628 per-good position calculation.

use super::*;
use crate::budget::{Destination, Want};

fn accepted_position(book: &Book, pop: usize, good: usize) -> Position {
    let old = book.raw_position(pop, good);
    let Some(rows) = book.funded.as_ref().and_then(|rows| rows.get(pop)) else {
        return old;
    };
    let (supply, base) = book.fuel_data[good];
    let (clothing_supply, clothing_base) = book.clothing_data.get(good).copied().unwrap_or((0, 0));
    let mut heat = 0_u128;
    let mut value = 0_u128;
    let mut comfort_heat = 0_u128;
    let mut comfort_value = 0_u128;
    let mut clothing_units = 0_u128;
    let mut clothing_value = 0_u128;
    let mut want = 0_u128;
    for row in rows {
        match row.destination {
            Destination::Fuel if supply > 0 && book.fuel_round != 2 => {
                heat = heat.saturating_add(row.funded);
                value = value.saturating_add(row.funded_value);
            }
            Destination::ComfortFuel if supply > 0 && book.fuel_round != 1 => {
                comfort_heat = comfort_heat.saturating_add(row.funded);
                comfort_value = comfort_value.saturating_add(row.funded_value);
            }
            Destination::Clothing if clothing_supply > 0 => {
                clothing_units = clothing_units.saturating_add(row.funded);
                clothing_value = clothing_value.saturating_add(row.funded_value);
            }
            Destination::Household(g)
            | Destination::Herd { good: g, .. }
            | Destination::BuildingInput { good: g, .. }
            | Destination::Job { good: g, .. }
                if g == good =>
            {
                want = want.saturating_add(row.funded);
            }
            _ => {}
        }
    }
    Position {
        spare: old.spare,
        want: want
            .saturating_add(crate::budget::fuel_loads(heat, value, supply, base))
            .saturating_add(crate::budget::fuel_loads(
                comfort_heat,
                comfort_value,
                supply,
                base,
            ))
            .saturating_add(crate::budget::fuel_loads(
                clothing_units,
                clothing_value,
                clothing_supply,
                clothing_base,
            )),
    }
}

fn row(destination: Destination, funded: u128, funded_value: u128) -> Want {
    Want {
        destination,
        tier: 1,
        units: u128::MAX,
        value: u128::MAX,
        funded,
        funded_value,
    }
}

fn fixture(goods: usize) -> Book {
    let mut book = Book {
        fuel_round: 0,
        pops: 3,
        target: vec![vec![20; goods]; 3],
        holding: vec![vec![30, 10, 0, 60, 8, 2, 90, 10]; 3],
        hungry: vec![false; 3],
        fuel: vec![vec![None; goods]; 3],
        fuel_prices: vec![0; goods],
        funded: None,
        budgets: Vec::new(),
        fuel_data: vec![
            (0, 5),
            (3, 1),
            (8, 2),
            (6, 0),
            (0, 0),
            (1, 1),
            (0, 1),
            (0, 0),
        ],
        comfort_data: vec![
            (0, 5),
            (3, 1),
            (8, 2),
            (6, 0),
            (0, 0),
            (1, 1),
            (0, 1),
            (0, 0),
        ],
        clothing_data: vec![(0, 3), (0, 0), (2, 1), (0, 0), (5, 3), (3, 0), (0, 2)],
        fuel_target_heat: vec![0; 3],
        clothing_target_tenths: vec![0; 3],
        comfort_store: vec![vec![0; goods]; 3],
        heat_lack: vec![(0, false); 3],
        need_heat: vec![under_year::NeedHeat::default(); 3],
        fuel_bar_pm: 0,
        fuel_floor: Vec::new(),
        under_year: vec![Vec::new(); 3],
        unpaid: Vec::new(),
        live: vec![false; goods],
        communal: vec![vec![2; goods]; 3],
        lack: vec![vec![3; goods]; 3],
        stock_entered: vec![0; goods],
        stock_left: vec![0; goods],
    };
    book.fuel[0][1] = Some(Position { spare: 2, want: 8 });
    book
}

#[test]
fn turn_demand_matches_accepted_positions() {
    let goods = 8;
    let mut book = fixture(goods);
    let mixed = vec![
        row(Destination::Household(0), 7, 3000),
        row(Destination::Household(0), 9, 7000),
        row(
            Destination::Herd {
                building: 1,
                species: 2,
                good: 0,
            },
            3,
            1000,
        ),
        row(
            Destination::BuildingInput {
                building: 1,
                good: 0,
            },
            1,
            0,
        ),
        row(
            Destination::Job {
                job: 4,
                good: 1,
                species: None,
            },
            6,
            3000,
        ),
        row(Destination::Household(9), u128::MAX, u128::MAX),
        row(
            Destination::Job {
                job: 1,
                good: 7,
                species: Some(2),
            },
            u128::MAX,
            0,
        ),
        row(Destination::Household(7), 1, 0),
        row(Destination::Fuel, 31, 6000),
        row(Destination::Fuel, 11, 3000),
        row(Destination::ComfortFuel, 22, 4000),
        row(Destination::Clothing, 36, 8000),
        row(Destination::Clothing, 8, 9000),
        row(Destination::Household(1), 0, 3000),
    ];
    let mut scratch = vec![u128::MAX; goods];
    let mut assert_matches = |book: &Book, pop: usize| {
        book.fill_turn_wants(pop, &mut scratch);
        for (good, &want) in scratch.iter().enumerate() {
            let expected = accepted_position(book, pop, good);
            assert_eq!(book.position(pop, good), expected);
            assert_eq!(want, expected.want, "pop {pop}, good {good}");
            assert_eq!(book.raw_position(pop, good).spare, expected.spare);
        }
    };
    for pop in [0, 1, 2] {
        assert_matches(&book, pop);
    }
    book.funded = Some(vec![mixed, vec![]]); // The third pop has no funded row list.
    for round in 0..=2 {
        book.fuel_round = round;
        for pop in [0, 1, 2, 0] {
            assert_matches(&book, pop);
        }
    }
    let rows = &mut book.funded.as_mut().unwrap()[0];
    for destination in [
        Destination::Fuel,
        Destination::ComfortFuel,
        Destination::Clothing,
    ] {
        rows.push(row(destination, u128::MAX, u128::MAX));
        rows.push(row(destination, 9, 8000));
    }
    for round in 0..=2 {
        book.fuel_round = round;
        assert_matches(&book, 0);
    }
}
