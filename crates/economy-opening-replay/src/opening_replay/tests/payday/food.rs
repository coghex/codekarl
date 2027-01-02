//! Workers start a new game counting on all the food their work earned, and those who pay them counting it out (CK-717).

use super::routes::six_hops;
use super::*;
use crate::food_energy::{FoodHistory, YearFood};

fn histories(place: &PlaceState, p: usize) -> (&FoodHistory, &FoodHistory) {
    let consumption = &place.pops[p].consumption;
    (&consumption.food_history, &consumption.food_out_history)
}

/// The record, at the end of a year whose last month is this one, of food that came on the first days of these months.
fn on_first_days(last: u8, kcal: impl Fn(u8) -> u64) -> FoodHistory {
    let mut year = YearFood::default();
    for (first, month) in year.first.iter_mut().zip(1..) {
        *first = kcal(month);
    }
    FoodHistory::of_year(&year, last).unwrap()
}

/// The record of food paid at the payday the other tests pay on, 1 January, in a year that ends on 8 October.
pub(super) fn january(kcal: u64) -> FoodHistory {
    on_first_days(10, |month| if month == 1 { kcal } else { 0 })
}

/// Write the paydays into the records of a place whose buildings made no food of their own.
pub(super) fn write_pay(rules: &Rules, place: &mut PlaceState, food: &FoodPay) {
    let made = FoodMade::new(rules, place, date(769, 10, 8, 0)).unwrap();
    food.write(place, &made).unwrap();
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
    let mut lots = MonthMake::new(rules, place).unwrap();
    let window = calendar::window(start).unwrap();
    let days = FoodMade::new(rules, place, *window.last().unwrap()).unwrap();
    for day in window {
        if day.day == 1 {
            add_make(&mut lots, 0, g, made(day.month));
            place.buildings[0].stock[g] += made(day.month);
            pay_on(rules, place, &mut payday, &mut lots, day);
        }
    }
    let stock = stock_rows(place).unwrap();
    lots.part.pay.write(place, &days).unwrap();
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
fn a_years_pay_stands_in_its_months_for_each_worker_and_each_payer() {
    let (rules, mut place, g) = two_workers_and_two_payers();
    // The start's own forecast stays. The farm's food was made on no day here, so each month has a twelfth, by its days.
    place.pops[2].consumption.food_history = FoodHistory::seeded(1200);
    let kcal = rules.goods[g].kcal;
    // 40 units of pay at every payday but October's, which has 80. One worker household has a third of the weight.
    let start = date(768, 10, 9, 0);
    year_of_pay(&rules, &mut place, g, start, |month| {
        if month == 10 { 200 } else { 100 }
    });
    // The parts of a unit a home is not paid are carried to its next payday, so its months differ by one.
    let year = |food: &FoodHistory| food.forecast_months().iter().sum::<u64>();
    let mut paid = [0; 12];
    for (worker, units) in [(0, 520 / 3), (1, 520 - 520 / 3)] {
        let (food, given) = histories(&place, worker);
        assert_eq!((year(food), given), (units * kcal, &FoodHistory::default()));
        // October comes first: this year's pay is in the month in progress, and is the pay of "October last year" too.
        let months = food.forecast_months();
        assert_eq!(food.current_month_kcal(), months[0]);
        assert_eq!(
            *food,
            on_first_days(10, |month| months[usize::from((month + 2) % 12)])
        );
        for (sum, month) in paid.iter_mut().zip(months) {
            *sum += month;
        }
    }
    assert_eq!(paid[0], 80 * kcal);
    assert!(paid[1..].iter().all(|&month| month == 40 * kcal));
    for (payer, quarters) in [(2, 3), (3, 1)] {
        let given = on_first_days(10, |month| {
            (if month == 10 { 80 } else { 40 }) * kcal * quarters / 4
        });
        assert_eq!(*histories(&place, payer).1, given);
    }
    let own = histories(&place, 2).0;
    assert_eq!(own.forecast_months(), [100; 12]);
    // Three of October's 100 are the first's, and 7 of the 30 days after it were over before the 9th.
    assert_eq!(own.current_month_kcal(), 3 + 23);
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
            let mut make = made_and_kept(&case.rules, &case.place, &[(0, case.good, 10)]);
            case.place.buildings[0].stock[case.good] += 10;
            pay(&case.rules, &mut case.place, &mut payday, &mut make);
            assert_eq!(case.place.pops[0].stock[case.good], 1);
            assert_eq!(case.place.pops[2].stock[case.good], other);
            write_pay(&case.rules, &mut case.place, &make.part.pay);
            let (ten, none) = (january(10 * each), FoodHistory::default());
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

/// A place that pays at one payday only has all of that pay on the first of its month, wherever the start lies.
#[test]
fn one_payday_stands_on_the_first_of_its_month() {
    for (start, last, in_progress) in [
        (date(768, 10, 9, 0), 10, 13),
        (date(768, 11, 1, 0), 10, 13),
        (date(768, 9, 9, 0), 9, 0),
    ] {
        let (mut rules, mut place, g) = two_workers_and_two_payers();
        rules.goods[g].kcal = 1;
        second_worker(&mut place, 0);
        place.buildings[0].owner_type = None;
        place.buildings[0].heir = Some(3);
        // 40% of 33 units made in one month, rounded down, are the labourer's.
        year_of_pay(&rules, &mut place, g, start, |month| {
            if month == 10 { 33 } else { 0 }
        });
        let october = on_first_days(last, |month| if month == 10 { 13 } else { 0 });
        for food in [histories(&place, 0).0, histories(&place, 3).1] {
            assert_eq!(*food, october);
            assert_eq!(food.current_month_kcal(), in_progress);
            assert_eq!(food.forecast_months().iter().sum::<u64>(), 13);
        }
    }
}

/// A farm of the first household's, and the food it made on the days of the year before 9 October.
fn farm_year(made: impl Fn(Date) -> u64) -> [FoodHistory; 2] {
    let rules = shipped();
    let g = good(&rules, "oats");
    let mut place = fixture(&rules, "farm", 0, 2);
    place.buildings[0].heir = Some(0);
    let window = calendar::window(date(768, 10, 9, 0)).unwrap();
    let mut days = FoodMade::new(&rules, &place, *window.last().unwrap()).unwrap();
    for day in window {
        let mut units = vec![vec![0; rules.goods.len()]; place.buildings.len()];
        units[0][g] = made(day);
        days.day(day, &units).unwrap();
    }
    place.pops[0].consumption.food_history = FoodHistory::seeded(YEAR);
    let part = MonthMake::new(&rules, &place).unwrap().part;
    part.pay.write(&mut place, &days).unwrap();
    [0, 1].map(|p| histories(&place, p).0.clone())
}

/// The yearly forecast of `farm_year`: 1,000 kcal for each day of a year.
const YEAR: u64 = 365_000;

#[test]
fn own_make_stands_on_the_days_it_was_made() {
    // All in September, and none on its first day.
    let year = |first: [u64; 12], other: [u64; 12], so_far| YearFood {
        first,
        other,
        so_far,
    };
    let [owner, other] = farm_year(|day| u64::from(day.month == 9 && day.day > 1) * 7);
    let mut september = [0; 12];
    september[8] = YEAR;
    let harvest = FoodHistory::of_year(&year([0; 12], september, 0), 10).unwrap();
    assert_eq!(owner, harvest);
    assert_eq!(other, FoodHistory::default());

    // The same each day: a day's part on each first. 768 is a leap year, so the year before 9 October has 366 days, and the kcal
    // that do not divide go to the largest remainders.
    let [milk, _] = farm_year(|_| 3);
    let months = milk.forecast_months();
    assert_eq!(months.iter().sum::<u64>(), YEAR);
    let near = |kcal: u64, days: u64| kcal.abs_diff(days * YEAR / 366) <= 2;
    // From October on; February has 29 days.
    let days = [31, 30, 31, 31, 29, 31, 30, 31, 30, 31, 31, 30];
    assert!(
        months
            .iter()
            .zip(days)
            .all(|(&kcal, days)| near(kcal, days))
    );
    // The month in progress holds the first and the 2nd to the 8th, and the rest of October is still to come.
    assert!(near(milk.current_month_kcal(), 8));
    let first = |after: usize| {
        ck_economy::internal::replay_testing::food_history::month_ahead(&milk, after)[0]
    };
    assert!((0..12).all(|after| near(first(after), 1)));
    assert!(near(
        ck_economy::internal::replay_testing::food_history::still_to_come(&milk),
        23
    ));
}

#[test]
fn a_year_that_does_not_fit_is_refused() {
    let (rules, place, _) = two_workers_and_two_payers();
    let mut food = MonthMake::new(&rules, &place).unwrap().part.pay;
    assert!(food.earned(0, u64::MAX, 2).is_err());
    food.earned(0, u64::MAX, 1).unwrap();
    assert!(food.earned(0, 1, 1).is_err());
}
