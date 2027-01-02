//! Nothing leaves a stock with several owners that one of them would miss when it is divided again (CK-895).

use crate::fixtures::food_homes::waits;
use crate::trade;
use ck_economy_consumption::fixtures::food_homes::{Case, farm_of, needs};

#[test]
fn ck895_sales_and_loads_leave_the_other_owner_its_grain_at_the_next_division() {
    for shares in [[1, 1], [3, 1], [1, 3]] {
        for bushels in [7, 12, 13, 25, 60] {
            let (case, farm) = farm_of(shares, bushels);
            let (rules, oats) = (&case.rules, case.oats);
            let before = needs(&case, farm);
            let prices = case.place.prices_milli.clone();
            let food = ck_economy_consumption::internal::testing::PlaceFood::now(
                rules,
                &case.place,
                &prices,
                None,
            )
            .unwrap();
            // What both may sell may go at once.
            let sold: u64 = (0..2).map(|pop| food.spare(farm, pop, oats)).sum();
            let mut after = Case {
                rules: rules.clone(),
                place: case.place.clone(),
                ..case
            };
            after.place.buildings[farm].stock[oats] -= sold;
            assert_eq!(needs(&after, farm), before, "{shares:?} {bushels} {sold}");
            // A job of the first home loads no more than its part of that, and the next one finds nothing that the other owner needs.
            let mut loaded = Case {
                rules: rules.clone(),
                place: case.place.clone(),
                ..case
            };
            for _ in 0..2 {
                waits(rules, &mut loaded.place, oats, 100);
                trade::take_waiting(rules, &mut loaded.place, &prices).unwrap();
                assert_eq!(needs(&loaded, farm), before, "{shares:?} {bushels}");
            }
            let taken: u64 = loaded
                .place
                .trade
                .jobs
                .iter()
                .map(|job| job.stock[oats])
                .sum();
            assert_eq!(bushels - taken, loaded.place.buildings[farm].stock[oats]);
            assert!(taken >= food.spare(farm, 0, oats));
        }
    }
}
