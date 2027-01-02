//! Grain of the last resort for food, as the market itself has it after each deal (CK-895).

use ck_economy::internal::testing::kept_for_food;
use ck_economy_consumption::internal::testing::kept_at;
use ck_economy_market::internal::testing::{NoonOutcome, fill_payment};

use super::ck762_fuel_sale::merchant;
use crate::contracts::PlaceEstateLocks;
use crate::fixtures::food_homes::HOME;
use crate::fixtures::noon;
use crate::food_plan::GrainPlace;
use ck_economy_consumption::fixtures::food_homes::barter;

#[test]
fn ck895_a_caravan_takes_no_more_grain_than_it_lacks() {
    // Of two bushels the home keeps one. Both together are worth a bag to the merchant, if it lacks two of them.
    // It asks half of the day's price, and pays more for grain the more it still lacks: 150 for a bushel, and 116 or 125 if it has some.
    for (wanted, had, price, deal) in [
        (1, 0, 600_000, false),
        (2, 0, 600_000, true),
        (3, 2, 464_000, false),
        (4, 2, 500_000, true),
    ] {
        let mut case = barter(2, 2, 0, 0);
        case.place.now = ck_sim::GameTime::from_date(noon(768, 9, 30)).unwrap();
        case.place.trade.jobs.clear();
        let locks = PlaceEstateLocks::default();
        let kept = kept_at(&case.rules, &case.place, HOME, &locks).unwrap();
        assert_eq!(kept_for_food(&kept), [(GrainPlace::Store, case.oats, 1)]);
        case.place.prices_milli[case.oats] = 100_000;
        case.place.prices_milli[case.meal] = price;
        let mut visit = merchant(&case.rules);
        let (cargo, received, trip) = visit.parts_mut();
        for row in [
            cargo,
            received,
            &mut trip.cargo,
            &mut trip.sold,
            &mut trip.received,
            &mut trip.received_live,
            &mut trip.plan.wanted,
        ] {
            row.clear();
            row.resize(case.rules.goods.len(), 0);
        }
        (trip.plan.wanted[case.oats], trip.received[case.oats]) = (wanted, had);
        visit.cargo_mut()[case.meal] = 1;
        let place = case.place.clone();
        let done = NoonOutcome::of(
            &case.rules,
            vec![place],
            vec![vec![false]],
            vec![visit],
            false,
        );
        let found: Vec<_> = done
            .trace()
            .iter()
            .map(|fill| fill_payment(fill).to_vec())
            .collect();
        // The free bushel and the kept one are two rows of the same payment.
        let pays = if deal {
            vec![vec![(case.oats, 1), (case.oats, 1)]]
        } else {
            vec![]
        };
        assert_eq!(found, pays, "{wanted} {had}");
        let stock = &done.places()[0].pops[HOME].stock;
        assert_eq!(
            [case.oats, case.meal].map(|at| stock[at]),
            if deal { [0, 1] } else { [2, 0] }
        );
        let trip = done.visit(0).into_trip();
        assert_eq!(trip.received[case.oats], had + if deal { 2 } else { 0 });
    }
}
