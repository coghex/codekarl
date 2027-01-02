//! Tests of herd condition (CK-886).

use std::collections::BTreeMap;

use super::*;
use crate::fixtures::animal_groups::Lot;
use ck_economy::internal::herds_tests::{AnimalLot, Stand};

#[test]
fn ck886_other_deaths_take_what_their_animals_owed() {
    let mut herd = Lot::new(10, 200_000, 1_000_000);
    retire(&mut herd.conditions, 0, 12, 3, 9);
    assert_eq!(herd.condition().starving, 750_000);
    retire(&mut herd.conditions, 0, 9, 9, 0);
    assert!(herd.conditions.is_empty());
}

#[test]
fn ck886_a_carcass_gives_meat_and_tallow_by_condition_and_the_rest_whole() {
    let rules = crate::fixtures::shipped();
    let healthy = ["beef", "tallow", "hides", "bone", "wool"]
        .into_iter()
        .zip([220_000, 12_000, 1000, 100_000, 2000])
        .map(|(good, amount)| (good.to_owned(), amount))
        .collect::<BTreeMap<_, _>>();
    let at = |points| {
        carcass_milli(&rules, &healthy, points)
            .into_values()
            .collect::<Vec<_>>()
    };
    // In the order of their names: beef, bone, hides, tallow, wool.
    assert_eq!(at(FULL), [220_000, 100_000, 1000, 12_000, 2000]);
    assert_eq!(at(500_000), [165_000, 100_000, 1000, 6000, 2000]);
    assert_eq!(carcass_units(&rules, "beef", 220, 3, 500_000), Some(495));
}

#[test]
fn ck881_an_animal_fetches_half_of_its_price_at_nothing_and_all_of_it_at_full_condition() {
    let points = [1_000_000, 750_000, 500_000, 250_000, 0];
    assert_eq!(points.map(price_pm), [1000, 875, 750, 625, 500]);
    // Interpolated from every saved point, and only then rounded down.
    assert_eq!([999_999, 833_333, 501_999].map(price_pm), [999, 916, 750]);
    assert_eq!(
        points.map(|points| worth(2400, points)),
        [2400, 2100, 1800, 1500, 1200]
    );
    // Each head is rounded down for itself: four at 2.25 cost 8. None with a price is free.
    assert_eq!(4 * worth(3, 500_000), 8);
    assert_eq!((worth(1, 0), worth(0, 0)), (1, 0));
    // Two at half and a healthy one cost 6,000. Averaged with three healthy ones they would cost more.
    let of = |building, points, heads| AnimalLot {
        from: Stand::Building(building),
        points,
        heads,
    };
    let lots = [of(0, 500_000, 2), of(1, FULL, 1)];
    assert_eq!(ck_economy::internal::herds_tests::worth(&lots, 2400), 6000);
    let mut herd = Lot::new(4, FULL, 0);
    herd.group()
        .put(Lot::new(2, 500_000, 0).group().take(2).unwrap())
        .unwrap();
    assert_eq!(herd.condition().points, 833_333);
    let mut left = lots.to_vec();
    assert_eq!(
        ck_economy::internal::herds_tests::take_first(&mut left, 1),
        [of(0, 500_000, 1)]
    );
    assert_eq!(left, [of(0, 500_000, 1), of(1, FULL, 1)]);
}
