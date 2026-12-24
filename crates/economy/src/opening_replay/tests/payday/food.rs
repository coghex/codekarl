//! Workers start a new game counting on the food of their pay, and those who pay them counting it out (CK-685).

use super::routes::six_hops;
use super::*;
use crate::food_energy::FoodHistory;

fn histories(place: &PlaceState, p: usize) -> (&FoodHistory, &FoodHistory) {
    let consumption = &place.pops[p].consumption;
    (&consumption.food_history, &consumption.food_out_history)
}

/// Run the paydays of the year before `start`. The farm makes `made` of the payday's month and keeps it all.
fn year_of_pay(
    rules: &Rules,
    place: &mut PlaceState,
    g: usize,
    start: Date,
    made: impl Fn(u8) -> u64,
) {
    let mut payday = Payday::new(rules, place);
    for day in calendar::window(start).unwrap() {
        if day.day == 1 {
            make_and_pay(rules, place, &mut payday, g, made(day.month));
        }
    }
    payday.food.write(place).unwrap();
}

/// A labourer at a farm that two peasant households own, three quarters and one quarter (shares are whole thousandths). 40% of the make is the labourer's.
fn worker_and_two_payers() -> (Rules, PlaceState, usize) {
    let mut rules = shipped();
    def_mut(&mut rules, "farm").labour_share_pm = 400;
    let g = good(&rules, "oats");
    rules.goods[g].pop_limit_milli = 1_000_000_000;
    let mut place = fixture(&rules, "farm", 0, 3);
    for (pop, kind) in place
        .pops
        .iter_mut()
        .zip(["labourer", "peasant", "peasant"])
    {
        pop.kind = kind.into();
    }
    place.pops[1].workers = 2400;
    place.pops[1].dependents = 600;
    place.pops[2].workers = 800;
    place.pops[2].dependents = 200;
    place.buildings[0].heir = None;
    place.buildings[0].owner_type = Some("peasant".into());
    (rules, place, g)
}

#[test]
fn pay_stands_under_its_month_for_the_worker_and_for_both_payers() {
    let (rules, mut place, g) = worker_and_two_payers();
    // The start's own forecast stays, and the pay is added to it.
    place.pops[1].consumption.food_history = FoodHistory::seeded(1200);
    let kcal = rules.goods[g].kcal;
    year_of_pay(&rules, &mut place, g, date(768, 10, 9, 0), |month| {
        150 * u64::from(month)
    });
    // From October, the month in progress, to September; 60 units for each month's number.
    let pay = [10_u64, 11, 12, 1, 2, 3, 4, 5, 6, 7, 8, 9].map(|month| 60 * month * kcal);
    let (received, paid) = histories(&place, 0);
    assert_eq!(received.forecast_months(), pay);
    assert_eq!(received.current_month_kcal(), pay[0]);
    assert_eq!(received.expected_kcal(), u128::from(78 * 60 * kcal));
    assert_eq!(*paid, FoodHistory::default());
    for (payer, quarters) in [(1, 3), (2, 1)] {
        let (_, paid) = histories(&place, payer);
        assert_eq!(paid.forecast_months(), pay.map(|food| food * quarters / 4));
        assert_eq!(paid.current_month_kcal(), pay[0] * quarters / 4);
    }
    assert_eq!(*histories(&place, 1).0, FoodHistory::seeded(1200));
    assert_eq!(*histories(&place, 2).0, FoodHistory::default());
}

#[test]
fn pay_counts_where_it_lands() {
    // Room for the pay of 10 in the worker's own store and account, a building of the second household, and the third's store.
    for (own, account, church, other, expected) in
        [(1, 9, 0, 0, [10, 0, 0]), (1, 4, 1, 2, [5, 1, 2])]
    {
        for each in [1000, 0] {
            let mut case = six_hops([own, account, 0, 0, church, other]);
            case.rules.goods[case.good].kcal = each;
            let mut payday = Payday::new(&case.rules, &case.place);
            let ledger = make_and_pay(&case.rules, &mut case.place, &mut payday, case.good, 10);
            assert_eq!(
                ledger.overflow_loss[case.good],
                10 - expected.iter().sum::<u64>()
            );
            payday.food.write(&mut case.place).unwrap();
            for (p, units) in expected.into_iter().enumerate() {
                let (received, paid) = histories(&case.place, p);
                assert_eq!(received.current_month_kcal(), units * each, "household {p}");
                // The second household owns the farm that pays: all 10 count, the lost ones too.
                assert_eq!(paid.current_month_kcal(), u64::from(p == 1) * 10 * each);
            }
        }
    }
}

#[test]
fn working_ones_own_farm_writes_nothing() {
    let (rules, mut place, g) = worker_and_two_payers();
    place.buildings[0].owner_type = None;
    place.buildings[0].heir = Some(0);
    year_of_pay(&rules, &mut place, g, date(768, 10, 9, 0), |_| 100);
    assert_eq!(place.pops[0].stock[g], 1200);
    for p in 0..3 {
        assert_eq!(
            histories(&place, p),
            (&FoodHistory::default(), &FoodHistory::default())
        );
    }
}

#[test]
fn the_months_line_up_with_the_last_payday_made() {
    for start in [date(768, 10, 9, 0), date(768, 11, 1, 0)] {
        let (rules, mut place, g) = worker_and_two_payers();
        let kcal = rules.goods[g].kcal;
        year_of_pay(&rules, &mut place, g, start, |month| match month {
            10 => 500,
            11 => 1000,
            12 => 1500,
            _ => 0,
        });
        let mut food = histories(&place, 0).0.clone();
        let months = |food: &FoodHistory| food.forecast_months()[..3].to_vec();
        assert_eq!(months(&food), [200, 400, 600].map(|units| units * kcal));
        assert_eq!(food.expected_kcal(), u128::from(1200 * kcal));
        // The first payday in play is November's, on whichever day the game started. It clears its own month only.
        food.advance_month();
        assert_eq!(months(&food), [400 * kcal, 600 * kcal, 0]);
        assert_eq!(food.expected_kcal(), u128::from(800 * kcal));
    }
}
