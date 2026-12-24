//! Workers start a new game counting on all the food their work earned, and those who pay them counting it out (CK-717).

use super::routes::six_hops;
use super::*;
use crate::food_energy::FoodHistory;

fn histories(place: &PlaceState, p: usize) -> (&FoodHistory, &FoodHistory) {
    let consumption = &place.pops[p].consumption;
    (&consumption.food_history, &consumption.food_out_history)
}

/// A record with this much food of the year before in it.
fn with_year(kcal: u64) -> FoodHistory {
    let mut history = FoodHistory::default();
    assert!(history.add_past_year(u128::from(kcal)));
    history
}

/// Run the paydays of the year before `start` and write the records. The farm makes `made` of the payday's month.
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
    let stock = stock_rows(place).unwrap();
    payday.food.write(place).unwrap();
    assert_eq!(stock_rows(place).unwrap(), stock);
}

/// Give the second household this many workers at the farm, at the job the first has there.
fn second_worker(place: &mut PlaceState, workers: u64) {
    let job = place.buildings[0].employment[0].jobs.keys().next();
    let job = job.unwrap().clone();
    staffed(place, 0, 1, &job, workers);
}

/// Two labourer households, with one and two workers, at a farm that two peasant households own, three quarters and one quarter. 40% of
/// the make is the labourers'.
fn two_workers_and_two_payers() -> (Rules, PlaceState, usize) {
    let mut rules = shipped();
    def_mut(&mut rules, "farm").labour_share_pm = 400;
    let g = good(&rules, "oats");
    rules.goods[g].pop_limit_milli = 1_000_000_000;
    let mut place = fixture(&rules, "farm", 0, 4);
    second_worker(&mut place, 2);
    let kinds = ["labourer", "labourer", "peasant", "peasant"];
    for (pop, kind) in place.pops.iter_mut().zip(kinds) {
        pop.kind = kind.into();
    }
    place.pops[2].workers = 2400;
    place.pops[2].dependents = 600;
    place.pops[3].workers = 800;
    place.pops[3].dependents = 200;
    place.buildings[0].heir = None;
    place.buildings[0].owner_type = Some("peasant".into());
    (rules, place, g)
}

#[test]
fn a_years_pay_stands_evenly_for_each_worker_and_each_payer() {
    let (rules, mut place, g) = two_workers_and_two_payers();
    // The start's own forecast stays, and the pay is added to it.
    place.pops[2].consumption.food_history = FoodHistory::seeded(1200);
    let kcal = rules.goods[g].kcal;
    // 40 units of pay at every payday but October's, which has 80. One worker household has a third of the weight.
    let start = date(768, 10, 9, 0);
    year_of_pay(&rules, &mut place, g, start, |month| {
        if month == 10 { 200 } else { 100 }
    });
    let (first, second) = (11 * 13 + 27, 11 * 27 + 53);
    assert_eq!(first + second, 11 * 40 + 80);
    for (worker, units) in [(0, first), (1, second)] {
        let expected = (&with_year(units * kcal), &FoodHistory::default());
        assert_eq!(histories(&place, worker), expected);
    }
    for (payer, quarters) in [(2, 3), (3, 1)] {
        let year = (first + second) * kcal * quarters / 4;
        assert_eq!(*histories(&place, payer).1, with_year(year));
    }
    assert_eq!(*histories(&place, 2).0, FoodHistory::seeded(1200));
    assert_eq!(*histories(&place, 3).0, FoodHistory::default());
}

#[test]
fn pay_counts_for_the_worker_wherever_it_lands() {
    // Room for 1 of the pay of 10 at home; then also for 2 in the third household's store.
    for other in [0, 2] {
        for each in [1000, 0] {
            let mut case = six_hops([1, 0, 0, 0, 0, other]);
            case.rules.goods[case.good].kcal = each;
            let mut payday = Payday::new(&case.rules, &case.place);
            make_and_pay(&case.rules, &mut case.place, &mut payday, case.good, 10);
            assert_eq!(case.place.pops[0].stock[case.good], 1);
            assert_eq!(case.place.pops[2].stock[case.good], other);
            payday.food.write(&mut case.place).unwrap();
            let (ten, none) = (with_year(10 * each), FoodHistory::default());
            // The second household owns the farm that pays.
            assert_eq!(histories(&case.place, 0), (&ten, &none));
            assert_eq!(histories(&case.place, 1), (&none, &ten));
            assert_eq!(histories(&case.place, 2), (&none, &none));
        }
    }
}

#[test]
fn working_ones_own_farm_writes_nothing() {
    let (rules, mut place, g) = two_workers_and_two_payers();
    second_worker(&mut place, 0);
    place.buildings[0].owner_type = None;
    place.buildings[0].heir = Some(0);
    year_of_pay(&rules, &mut place, g, date(768, 10, 9, 0), |_| 100);
    assert_eq!(place.pops[0].stock[g], 1200);
    for p in 0..4 {
        assert_eq!(
            histories(&place, p),
            (&FoodHistory::default(), &FoodHistory::default())
        );
    }
}

/// 13 kcal: two in the month in progress and one in each other. The first payday in play is November's on whichever day the game started.
#[test]
fn thirteen_kcal_leave_the_record_month_by_month() {
    for start in [date(768, 10, 9, 0), date(768, 11, 1, 0)] {
        let (mut rules, mut place, g) = two_workers_and_two_payers();
        rules.goods[g].kcal = 1;
        second_worker(&mut place, 0);
        place.buildings[0].owner_type = None;
        place.buildings[0].heir = Some(3);
        // 40% of 33 units made in one month, rounded down, are the labourer's.
        year_of_pay(&rules, &mut place, g, start, |month| {
            if month == 6 { 33 } else { 0 }
        });
        let sides = [histories(&place, 0).0, histories(&place, 3).1];
        for mut food in sides.map(Clone::clone) {
            let last_year = |food: &FoodHistory| food.forecast_months()[0];
            assert_eq!(food.current_month_kcal(), 2);
            assert_eq!(food.forecast_months(), [2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]);
            assert_eq!(food.expected_kcal(), 13);
            food.advance_month();
            assert_eq!((food.expected_kcal(), last_year(&food)), (12, 1));
            for _ in 1..12 {
                food.advance_month();
            }
            assert_eq!((food.expected_kcal(), last_year(&food)), (0, 2));
        }
    }
}

#[test]
fn a_year_that_does_not_fit_writes_nothing() {
    let mut history = FoodHistory::seeded(1200);
    assert!(history.add_past_year(7));
    let before = history.clone();
    assert!(!history.add_past_year(u128::from(u64::MAX) * 12));
    assert_eq!(history, before);
}
