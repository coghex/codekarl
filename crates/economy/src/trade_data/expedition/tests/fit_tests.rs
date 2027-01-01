//! Witness tests for first-fit carrier allocation order and search bounds.

use super::*;

/// First-fit places the items in order, each pile into the first carrier with room; whether `x_units` of the first item fit.
fn assigns(x_units: u64) -> bool {
    // Carriers' rooms are (space, weight): (3, 13), (10, 14), (2, 18); the items, by decreasing space and then weight, are `x` (2, 5),
    // two (1, 9), one (1, 5) and three (1, 1).
    let mut rooms = [
        Room {
            space_ml: 3,
            weight_g: 13,
        },
        Room {
            space_ml: 10,
            weight_g: 14,
        },
        Room {
            space_ml: 2,
            weight_g: 18,
        },
    ];
    let items = [(2_u128, 5_u128, x_units), (1, 9, 2), (1, 5, 1), (1, 1, 3)];
    items
        .iter()
        .enumerate()
        .all(|(key, (space, weight, units))| {
            first_fit(
                &mut rooms,
                &Item {
                    rank: 2,
                    space_ml: *space,
                    weight_g: *weight,
                    key,
                    units: *units,
                },
            )
            .is_some()
        })
}

#[test]
fn first_fit_can_take_three_units_and_refuse_two_so_the_search_finds_the_larger_valid_amount() {
    // The reviewer's witness: one unit fits, two do not (the heavy items split between the second and third carriers, leaving room
    // for one of the last three), and three do (both heavy items go into the third, leaving the second room for the last three).
    assert!(assigns(1));
    assert!(!assigns(2));
    assert!(assigns(3));
    assert_eq!(
        max_fitting(3, &|units| assigns(u64::try_from(units).unwrap())),
        3
    );
    // Whatever the search returns passes the test it was given, and below the largest valid amount it is never beaten.
    for most in 0..=3_u128 {
        let found = max_fitting(most, &|units| assigns(u64::try_from(units).unwrap()));
        assert!(assigns(u64::try_from(found).unwrap()));
        let best = (0..=most)
            .rev()
            .find(|units| assigns(u64::try_from(*units).unwrap()))
            .unwrap();
        assert_eq!(found, best, "most {most}");
    }
}
