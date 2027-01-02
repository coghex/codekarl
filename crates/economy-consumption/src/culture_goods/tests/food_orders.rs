//! Joint food orders, allocation and exact arithmetic tests.

use super::*;

#[test]
fn remaining_room_breaks_ties_in_good_order_and_batches_one_unmet_good() {
    let row = FoodRow {
        target_kcal: 500,
        held_kcal: 0,
        unit_kcal: 100,
        share_ppm: 0,
        trial: false,
    };
    assert_eq!(joint_food_orders(300, &[row, row]), Some(vec![2, 1]));
    let large = FoodRow {
        target_kcal: 1_000_000_000,
        unit_kcal: 1,
        ..row
    };
    assert_eq!(
        joint_food_orders(1_000_000_000, &[large]),
        Some(vec![1_000_000_000])
    );
    assert_eq!(
        joint_food_orders(1_000_000_001, &[large, large]),
        Some(vec![500_000_001, 500_000_000])
    );
}

#[test]
fn batched_remaining_food_matches_one_unit_at_a_time() {
    for a in 1..=4_u64 {
        for b in 1..=4_u64 {
            for x in 0..=8_u128 {
                for y in 0..=8_u128 {
                    for room in 0..=16_u128 {
                        let row = |target_kcal, unit_kcal| FoodRow {
                            target_kcal,
                            held_kcal: 0,
                            unit_kcal,
                            share_ppm: 0,
                            trial: false,
                        };
                        let rows = [row(x, a), row(y, b)];
                        let mut expected = vec![0_u128; 2];
                        let mut left = room;
                        loop {
                            let next = (0..2)
                                .filter(|&i| u128::from(rows[i].unit_kcal) <= left)
                                .filter_map(|i| {
                                    let unmet = rows[i].target_kcal.saturating_sub(
                                        expected[i] * u128::from(rows[i].unit_kcal),
                                    );
                                    (unmet > 0).then_some((i, unmet))
                                })
                                .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)));
                            let Some((i, _)) = next else {
                                break;
                            };
                            expected[i] += 1;
                            left -= u128::from(rows[i].unit_kcal);
                        }
                        assert_eq!(joint_food_orders(room, &rows), Some(expected));
                    }
                }
            }
        }
    }
}

#[test]
fn trial_unit_fits_inside_room_before_known_food() {
    let a = FoodRow {
        target_kcal: 960,
        held_kcal: 0,
        unit_kcal: 100,
        share_ppm: 1_000_000,
        trial: false,
    };
    let b = FoodRow {
        target_kcal: 40,
        held_kcal: 0,
        unit_kcal: 100,
        share_ppm: 0,
        trial: true,
    };
    assert_eq!(joint_food_orders(1000, &[a, b]), Some(vec![9, 1]));
    let held = FoodRow {
        held_kcal: 300,
        ..a
    };
    assert_eq!(joint_food_orders(700, &[held, b]), Some(vec![6, 1]));
    assert_eq!(joint_food_orders(50, &[a, b]), Some(vec![0, 0]));
}

#[test]
fn all_known_food_retains_the_existing_per_good_ceiling() {
    let a = FoodRow {
        target_kcal: 600,
        held_kcal: 0,
        unit_kcal: 500,
        share_ppm: 600_000,
        trial: false,
    };
    let b = FoodRow {
        target_kcal: 400,
        held_kcal: 0,
        unit_kcal: 200,
        share_ppm: 400_000,
        trial: false,
    };
    assert_eq!(food_orders(1000, &[a, b]), Some(vec![2, 2]));
}
