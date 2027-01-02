//! What a full store offers again.

use crate::fixtures::farm_plans::{FarmOf, place_of};
use crate::fixtures::{good_at, shipped};
use crate::forecast::allocations::Allocations;
use crate::live_caps::receive_building;
use ck_economy::fractions::Fraction;
use ck_economy::internal::hiring::staffed_production::definition;

const YEAR: u16 = 769;

#[test]
fn what_the_store_has_no_room_for_is_offered_again() {
    let rules = shipped();
    let salt = good_at(&rules, "sea_salt");
    let mut place = place_of(
        &rules,
        &[FarmOf {
            levels: &[("fish_curing", 1)],
            units: 1,
            stock: &[],
        }],
    );
    let farm = &mut place.buildings[0];
    let def = definition(&rules, farm).unwrap();
    let mut spare = vec![Fraction::integer(0); rules.goods.len()];
    spare[salt] = Fraction::integer(2500);
    let prices = vec![7; rules.goods.len()];
    let mut allocations = Allocations::new(&rules, def, farm, &spare, YEAR, &prices).unwrap();
    let mut received = Vec::new();
    for month in 1..=12 {
        // The store empties as it salts; in January it is full of other things.
        farm.stock.fill(0);
        if month == 1 {
            for good in (0..rules.goods.len()).filter(|good| *good != salt) {
                receive_building(&rules, farm, good, 10_000_000).unwrap();
            }
        }
        allocations.offer(&rules, farm, month).unwrap();
        received.push(farm.stock[salt]);
    }
    assert_eq!(received[0], 0);
    assert!(received.iter().all(|units| *units < 2500 / 4));
    // February alone uses 28 days of the 3,041 pounds a year, 233 of them.
    assert!(received[1] > 233);
    assert_eq!(received.iter().sum::<u64>(), 2500);
}
