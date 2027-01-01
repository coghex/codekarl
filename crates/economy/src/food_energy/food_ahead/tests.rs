//! A household plans its food to the leanest month until the next harvest (CK-786).

use super::*;
use crate::Rules;
use crate::TradeOrders as _;
use crate::food_energy::{
    FoodEnergyRules, YearFood, food_target, requested_intake, sustainability,
};
use crate::food_plan::{
    Delivery, Gap, GrainPlace, GrainSource, GrainUse, HomePlan, Lot, Wear,
    runs::Run,
    tests::{OAT_MEAL, marked},
};
use ck_sim::exact_ratio::ExactRatio;

/// A day of a household's burn, in kcal.
const DAY: u64 = 1_000;

fn day(year: u16, month: u8, day: u8) -> CalendarDay {
    CalendarDay { year, month, day }
}

/// A record in this month whose year brought these days of burn, by month, on the first days and on the other days. `so_far` of the
/// month in progress have come on its other days.
fn record(month: u8, first: [u64; 12], other: [u64; 12], so_far: u64) -> FoodHistory {
    let kcal = |days: [u64; 12]| days.map(|days| days * DAY);
    let year = YearFood {
        first: kcal(first),
        other: kcal(other),
        so_far: so_far * DAY,
    };
    FoodHistory::of_year(&year, month).unwrap()
}

/// `each` in every month but this one, which has `there`.
fn months(each: u64, month: usize, there: u64) -> [u64; 12] {
    let mut months = [each; 12];
    months[month - 1] = there;
    months
}

fn plan(
    received: &FoodHistory,
    paid: &FoodHistory,
    today: CalendarDay,
    cargoes: &[Cargo],
) -> FoodAhead {
    let records = Records {
        received,
        paid,
        milled: None,
    };
    FoodAhead::build(today, &records, 0, records.still_to_come(), cargoes).unwrap()
}

/// The plan of a household that pays nothing out and has no cargo.
fn plain(received: &FoodHistory, today: CalendarDay) -> FoodAhead {
    plan(received, &FoodHistory::default(), today, &[])
}

/// The food and the days of the leanest point, in days of burn.
fn leanest(ahead: &FoodAhead, held: u64) -> (u64, u64) {
    let point = ahead.leanest(u128::from(held * DAY)).unwrap();
    let food = u64::try_from(point.food).unwrap();
    assert_eq!(food % DAY, 0);
    (food / DAY, point.days)
}

fn intake((food, days): (u64, u64)) -> u64 {
    let rules = FoodEnergyRules::default();
    requested_intake(&rules, DAY, u128::from(food * DAY), days).unwrap()
}

const MONTH_DAYS: [u64; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const NOTHING: [u64; 12] = [0; 12];

#[test]
fn with_even_food_the_last_point_is_the_leanest() {
    let paid_monthly = plain(&record(10, MONTH_DAYS, NOTHING, 0), day(768, 10, 10));
    // 22 days to the end of October, then a year.
    assert_eq!(leanest(&paid_monthly, 60), (60 + 365, 22 + 365));
    // The rest of the month exactly: one at every point, and the nearest is taken.
    assert_eq!(leanest(&paid_monthly, 22), (22, 22));
    for point in &paid_monthly.points {
        let food = 22 * i128::from(DAY) + point.coming().unwrap();
        assert_eq!(food, i128::from(point.days * DAY));
    }
}

#[test]
fn after_the_harvest_the_leanest_point_is_the_day_before_the_next_pay() {
    let harvest = record(10, months(5, 10, 300), NOTHING, 0);
    let ahead = plain(&harvest, day(768, 10, 2));
    let point = leanest(&ahead, 330);
    assert_eq!(point, (385, 364));
    assert_eq!(intake(point), 1_029);
    // Rule 7: the home keeps 309 days of the 330.
    assert_eq!(ahead.needed(DAY), Some(309 * i128::from(DAY)));
}

#[test]
fn before_the_harvest_a_home_rations_to_the_payday() {
    let mut harvest = record(7, months(5, 10, 300), NOTHING, 0);
    harvest.advance_month();
    assert!(harvest.receive(5 * DAY));
    let ahead = plain(&harvest, day(769, 8, 1));
    assert_eq!(leanest(&ahead, 40), (45, 61));
    assert_eq!(intake((45, 61)), 738);
    // The floor.
    assert_eq!(leanest(&ahead, 20), (25, 61));
    assert_eq!(intake((25, 61)), 500);
}

#[test]
fn years_of_food_feed_well_and_never_more_than_twice() {
    let ahead = plain(&FoodHistory::default(), day(768, 10, 10));
    let years = |years: u64| leanest(&ahead, years * 365);
    assert_eq!(years(3), (1_095, 387));
    // The burn and half of what is over: (1 + 1,095 / 387) / 2.
    assert_eq!(intake(years(3)), 1_915);
    assert_eq!(intake(years(5)), 2_000);
    let rules = FoodEnergyRules::default();
    assert_eq!(requested_intake(&rules, 0, 10, 10), None);
}

#[test]
fn the_month_in_progress_counts_only_what_its_other_days_still_bring() {
    // 300 on the first day, last year and this.
    let first = record(3, months(0, 3, 300), NOTHING, 0);
    assert_eq!(first.still_to_come(), 0);
    assert_eq!(first.month_ahead(12), [300 * DAY, 0]);
    // 300 on the other days last year, and 140 so far.
    let other = record(3, NOTHING, months(0, 3, 300), 140);
    assert_eq!(other.still_to_come(), 160 * DAY);
    assert_eq!(other.month_ahead(12), [0, 300 * DAY]);
    for record in [&first, &other] {
        assert_eq!(record.forecast_months()[0], 300 * DAY);
    }

    // A pay of 100 where last year's was 300.
    let mut less = FoodHistory::default();
    less.advance_month();
    assert!(less.receive(300));
    for _ in 0..12 {
        less.advance_month();
    }
    assert!(less.receive(100));
    less.begin_day(1);
    assert!(less.on_first_day());
    less.begin_day(15);
    assert!(!less.on_first_day());
    assert_eq!(less.still_to_come(), 0);
    assert_eq!(less.month_ahead(12), [100, 0]);

    // Daily milk, of which 2 to 14 March have come, and two days of food held.
    let milk = record(3, [1; 12], MONTH_DAYS.map(|days| days - 1), 13);
    let ahead = plain(&milk, day(769, 3, 15));
    let (food, days) = leanest(&ahead, 2);
    assert_eq!((food, days), (17 + 365 + 2, 17 + 365));
}

#[test]
fn food_paid_out_is_gone_by_its_point_and_no_food_is_below_nothing() {
    let received = record(10, [10; 12], NOTHING, 0);
    let paid = record(10, [40; 12], NOTHING, 0);
    let ahead = plan(&received, &paid, day(768, 10, 10), &[]);
    let point = ahead.leanest(u128::from(50 * DAY)).unwrap();
    // 50 at the end of October, 20 at the end of November and nothing at the end of December.
    assert_eq!(point.days, 22 + 30 + 31);
    let days = u128::from(DAY);
    assert_eq!((point.food, point.cargo), (0, 0));
    assert_eq!((point.received, point.paid), (20 * days, 80 * days));
}

#[test]
fn a_cargo_feeds_no_day_before_it_comes() {
    let cargo = |arrives| {
        [Cargo {
            kcal: i128::from(100 * DAY),
            arrives,
        }]
    };
    let mut paid = record(9, months(100, 10, 0), months(0, 10, 0), 0);
    paid.advance_month();
    let none = FoodHistory::default();
    let today = day(768, 10, 1);
    let due = plan(&paid, &none, today, &cargo(Some(day(768, 10, 30))));
    assert_eq!(leanest(&due, 15), (15, 29));
    // With no arrival known it counts from now, and there is no point in the month.
    let unknown = plan(&paid, &none, today, &cargo(None));
    assert_eq!(unknown.points.len(), MONTH_ENDS);
    assert_eq!(unknown.points[0].cargo, i128::from(100 * DAY));
    assert_eq!(leanest(&unknown, 15), (15 + 100 + 11 * 100, 396));

    // October's other days brought 30 last year. 28 of those days are over by the 29th; the first is none of them.
    let mut milk = record(9, months(100, 10, 0), months(0, 10, 30), 0);
    milk.advance_month();
    let due = plan(&milk, &none, today, &cargo(Some(day(768, 10, 30))));
    assert_eq!(leanest(&due, 15), (15 + 28, 29));

    // A point in a coming month has its first day whole, and 13 of its 29 other days by the 14th.
    let coming = record(10, months(0, 11, 31), months(0, 11, 203), 0);
    let due = plan(
        &coming,
        &none,
        day(768, 10, 31),
        &cargo(Some(day(768, 11, 15))),
    );
    let point = due.points.iter().find(|point| point.days == 15).unwrap();
    assert_eq!(point.flow.received, u128::from((31 + 91) * DAY));
    assert_eq!(point.cargo, 0);
    // One that comes tomorrow leaves today to itself, and one that comes on a first leaves the month before.
    let soon = plan(
        &coming,
        &none,
        day(768, 10, 10),
        &cargo(Some(day(768, 10, 11))),
    );
    assert_eq!((soon.points[0].days, soon.points[0].cargo), (1, 0));
    let first = plan(
        &coming,
        &none,
        day(768, 10, 10),
        &cargo(Some(day(768, 11, 1))),
    );
    assert_eq!(first.points.len(), MONTH_ENDS);
    assert_eq!(first.points[0].cargo, 0);
    assert_eq!(first.points[1].cargo, i128::from(100 * DAY));
}

/// A trip home with iron, or with nothing, gives a household no day to look to (CK-786).
#[test]
fn a_load_without_food_leaves_the_plan_as_it_is() {
    use crate::expedition_tests::{at, hours, the_plan, tick, two_places};
    let mut rules = crate::fixtures::herd_rules();
    let mut state = two_places(&mut rules);
    let of = |id: &str| crate::fixtures::good(&rules, id);
    let mut wanted = the_plan(&rules, 6, 60);
    wanted.wanted[of("white_fish")] = 4;
    state
        .order_trade(&rules, 0, 0, wanted, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=12 {
        tick(&rules, &mut state, at(10, hour));
    }
    // The first of October after the payday: half a day's food at home, a day's food on every other day of the month, and enough after it.
    let place = &mut state.places[0];
    place.now = ck_sim::GameTime::from_date(at(1, 13)).unwrap();
    let mut received = record(9, months(100, 10, 0), months(0, 10, 30), 0);
    received.advance_month();
    place.pops[0].consumption.food_history = received;
    place.pops[0].consumption.food_out_history = FoodHistory::default();
    let ahead = |load: Option<(&str, u64)>| {
        let mut place = state.places[0].clone();
        assert_eq!(place.trade.expeditions.len(), 1);
        let cargo = &mut place.trade.expeditions[0].cargo;
        cargo.fill(0);
        match load {
            Some((id, units)) => cargo[of(id)] = units,
            None => place.trade.expeditions.clear(),
        }
        FoodAhead::of(&rules, &place, 0).unwrap()
    };
    let figure = |ahead: &FoodAhead| {
        let point = ahead.leanest(u128::from(DAY / 2)).unwrap();
        (point.food, point.days)
    };
    let alone = ahead(None);
    assert_eq!(figure(&alone), (30_500, 31));
    assert_eq!(ahead(Some(("wrought_iron", 5))), alone);
    assert_eq!(ahead(Some(("wrought_iron", 0))), alone);
    // The same trip with fish comes on the third day, and until then the home must do with what is there.
    let fish = ahead(Some(("white_fish", 5)));
    assert_eq!(figure(&fish), (2500, 3));
}

#[test]
fn a_forecast_row_reads_as_that_days_meal_will() {
    let none = FoodHistory::default();
    // On 15 September a home that burns and eats 20 a day holds 320, so nothing on the 30th.
    let today = day(768, 9, 15);
    let row = |other: u64, cargoes: &[(i128, CalendarDay)]| {
        let mut year = YearFood {
            first: [10_000; 12],
            ..YearFood::default()
        };
        (year.first[9], year.other[9]) = (310, other);
        let mut received = FoodHistory::of_year(&year, 9).unwrap();
        let cargoes = cargoes
            .iter()
            .map(|&(kcal, day)| Cargo {
                kcal,
                arrives: Some(day),
            })
            .collect::<Vec<_>>();
        let records = Records {
            received: &received,
            paid: &none,
            milled: None,
        };
        let rows = first_days(&records, cargoes.clone(), today, 20, 20, 320).unwrap();
        assert_eq!(rows.len(), 12);
        assert_eq!((rows[0].0, rows[0].1), (768, 10));

        // The meal of 1 October, from the same holding, with that day's pay in the store and in the record.
        received.advance_month();
        assert!(received.receive(310));
        let october = day(768, 10, 1);
        let (home, on_the_way): (Vec<_>, Vec<_>) = cargoes
            .into_iter()
            .partition(|cargo| cargo.arrives.unwrap() < october);
        let held = 310 + home.iter().map(|cargo| cargo.kcal).sum::<i128>();
        let held = u128::try_from(held).unwrap();
        let point = plan(&received, &none, october, &on_the_way);
        let point = point.leanest(held).unwrap();
        let meal = sustainability(point.food, 20 * u128::from(point.days)).unwrap();
        assert_eq!(u128::try_from(rows[0].2).unwrap(), meal);
        (point.food, point.days, rows[0].2)
    };
    let large = [(1_000_000, day(768, 10, 2))];
    assert_eq!(row(0, &large), (310, 1, 15_500_000));
    // None of October's other days has come by its first evening.
    assert_eq!(row(300, &large), (310, 1, 15_500_000));
    assert_eq!(row(300, &[]), (610, 31, 983_871));
    // What came in September is in the holding, once.
    assert_eq!(row(300, &[(5, day(768, 9, 20))]), (615, 31, 991_935));
}

#[test]
fn the_store_lasts_to_the_next_food() {
    let rules = FoodEnergyRules::default();
    let target = |ahead: &FoodAhead| {
        let kcal = food_target(&rules, DAY, ahead.needed(DAY).unwrap()).unwrap();
        assert_eq!(kcal % u128::from(DAY), 0);
        kcal / u128::from(DAY)
    };
    // A year of grain paid on 1 October, and nothing else.
    let paid = record(10, months(0, 10, 365), NOTHING, 0);
    assert_eq!(target(&plain(&paid, day(768, 10, 2))), 364);
    // The first noon of a game: such a home holds its pay, and one with its own September harvest its grain.
    let start = day(768, 10, 9);
    assert_eq!(leanest(&plain(&paid, start), 357), (357, 357));
    let harvest = record(10, NOTHING, months(0, 9, 365), 0);
    assert_eq!(target(&plain(&harvest, start)), 327);
    assert_eq!(leanest(&plain(&harvest, start), 357), (357, 327));
    // Never under 60 days nor over 365.
    let monthly = record(10, [60; 12], NOTHING, 0);
    assert_eq!(target(&plain(&monthly, day(768, 10, 2))), 60);
    assert_eq!(target(&plain(&FoodHistory::default(), start)), 365);
}

#[test]
fn the_morning_of_a_first_before_its_payday_is_the_last_day_of_the_month_before() {
    let received = record(12, NOTHING, NOTHING, 0);
    let records = Records {
        received: &received,
        paid: &received,
        milled: None,
    };
    let date = |year, month, day| Date {
        year,
        month,
        day,
        hour: 6,
    };
    assert_eq!(
        record_day(&records, date(769, 1, 1)),
        Some(day(768, 12, 31))
    );
    // The calendar's first morning too: the plan runs on into its first year.
    let first = record_day(&records, date(1, 1, 1)).unwrap();
    assert_eq!(first, day(0, 12, 31));
    assert_eq!(plain(&received, first).leanest(0).unwrap().days, 1);
    assert_eq!(first.next_month(), Some(day(1, 1, 1)));
    assert_eq!(
        record_day(&records, date(768, 12, 2)),
        Some(day(768, 12, 2))
    );
    let evening = Date {
        hour: 18,
        ..date(769, 1, 1)
    };
    assert_eq!(record_day(&records, evening), Some(day(769, 1, 1)));
    let mut turned = received.clone();
    turned.advance_month();
    let records = Records {
        received: &turned,
        paid: &turned,
        milled: None,
    };
    assert_eq!(record_day(&records, date(769, 1, 1)), Some(day(769, 1, 1)));
}

#[test]
fn a_plan_runs_past_the_last_year_of_the_calendar() {
    let paid = record(1, months(0, 10, 365), months(3, 2, 90), 0);
    let january = |year| plain(&paid, day(year, 1, 9));
    assert_eq!(january(9999), january(1999));
    // The last of its thirteen month ends is that of the January after it.
    assert_eq!(january(9999).points.last().unwrap().days, 365 - 8 + 31);
    // From its last day the plan reaches the end of the next December. The year 10000 would be a leap year, as 2000 was.
    let new_years_eve = |year| plain(&paid, day(year, 12, 31));
    assert_eq!(new_years_eve(9999), new_years_eve(1999));
    assert_eq!(new_years_eve(9999).points.last().unwrap().days, 1 + 366);
    assert_eq!(new_years_eve(1998).points.last().unwrap().days, 1 + 365);
}

/// The year's forecast in its plain form: for each first of a month the whole plan of that day, with every point.
fn first_days_from_whole_plans(
    records: &Records<'_>,
    cargoes: &[Cargo],
    today: CalendarDay,
    (burn, daily_eaten): (u64, u64),
    held: u128,
) -> Vec<(u16, u8, i64)> {
    let mut from = today;
    let mut holding = i128::try_from(held).unwrap();
    let mut month = MonthFlow {
        first: Flow::default(),
        other: records.still_to_come(),
    };
    let mut on_the_way = cargoes.to_vec();
    let mut out = Vec::new();
    for after in 1..=12 {
        let end = from.month_end().unwrap();
        let (home, later): (Vec<_>, Vec<_>) = on_the_way
            .into_iter()
            .partition(|cargo| cargo.arrives.is_none_or(|day| day <= end));
        on_the_way = later;
        let coming = month.first.plus(month.other).unwrap().net().unwrap();
        let eaten = i128::from(daily_eaten) * (i128::from(end.day - from.day) + 1);
        let home = arrived(&home, end).unwrap();
        holding = (holding + coming + home - eaten).max(0);
        from = from.next_month().unwrap();
        month = records.month(after);
        let held = (holding + month.first.net().unwrap()).max(0);
        let plan = FoodAhead::build(from, records, after, month.other, &on_the_way).unwrap();
        let leanest = plan.leanest(u128::try_from(held).unwrap()).unwrap();
        let figure = i64::try_from(leanest.figure(burn).unwrap()).unwrap();
        out.push((from.year, from.month, figure));
    }
    out
}

#[test]
fn the_years_forecast_is_that_of_the_whole_plan_of_every_first_day() {
    let mut chance = ck_sim::Stream::new(7, "food_ahead.tests", ck_sim::GameTime::from_hours(0));
    let mut below = |bound: u64| chance.below(bound).unwrap();
    let (mut with_cargo, mut empty, mut fed) = (0, 0, 0);
    for case in 0..2_000 {
        let month = u8::try_from(1 + below(12)).unwrap();
        // Homes with little and with much, some of them with one harvest or one day of pay.
        let mut history = |most: u64| {
            let mut year = YearFood::default();
            for index in 0..12 {
                year.first[index] = if below(3) == 0 { below(most) } else { 0 };
                year.other[index] = if below(3) == 0 { 0 } else { below(most) };
            }
            year.so_far = below(year.other[usize::from(month) - 1] + 1);
            FoodHistory::of_year(&year, month).unwrap()
        };
        let received = history(90_000);
        let paid = history([1, 30_000, 90_000][case % 3]);
        let records = Records {
            received: &received,
            paid: &paid,
            milled: None,
        };
        // Leap years and common ones, and the calendar's first morning.
        let year = [0, 767, 768, 1_100][case % 4];
        let month = if year == 0 { 12 } else { month };
        let mut today = day(year, month, 1);
        today.day = u8::try_from(1 + below(u64::from(today.month_days().unwrap()))).unwrap();
        let cargoes = (0..[0, 0, 1, 3][case / 4 % 4])
            .map(|_| {
                let mut arrives = today;
                for _ in 0..below(4) {
                    arrives = arrives.next_month().unwrap();
                }
                arrives.day = u8::try_from(1 + below(28)).unwrap();
                Cargo {
                    kcal: i128::from(below(200_000)),
                    arrives: (below(4) > 0).then_some(arrives),
                }
            })
            .collect::<Vec<_>>();
        let burn = 1 + below(3_000);
        let eaten = below(3_000);
        let held = u128::from(below([1, 50_000, 2_000_000][case / 16 % 3]));
        let plain = first_days_from_whole_plans(&records, &cargoes, today, (burn, eaten), held);
        with_cargo += usize::from(cargoes.iter().any(|cargo| cargo.arrives.is_some()));
        empty += plain.iter().filter(|row| row.2 == 0).count();
        fed += plain.iter().filter(|row| row.2 > 1_000_000).count();
        let rows = first_days(&records, cargoes, today, burn, eaten, held).unwrap();
        assert_eq!(rows, plain, "case {case}");
    }
    // The cases hold every kind of household.
    assert!(with_cargo > 500 && empty > 1_000 && fed > 1_000);
}

// ---- Grain that must be milled (CK-894) ----

/// What the people of the examples burn in a day. Half of it is a bushel of oats.
const BURN: u64 = 81_200;
const BUSHEL: u128 = 40_600;

/// Days on end with this much food coming in on each.
fn even(days: u64, kcal: i128) -> Runs {
    Runs(vec![Run {
        days,
        first: 0,
        spread: kcal * i128::from(days),
    }])
}

/// A home with so much ready food and so many bushels of oats, which lose nothing.
fn home(rules: &Rules, ready: u64, runs: Runs, oats: u64) -> HomePlan {
    let good = crate::fixtures::good(rules, "oats");
    let lot = Lot::sure(oats, rules.goods[good].food_value(), Wear::default(), 0);
    assert_eq!(u128::from(lot.value), BUSHEL);
    HomePlan::for_test(BURN, ready, runs, good, lot)
}

/// The bushels that it keeps for its last resort, and those that are free.
fn kept(home: &HomePlan) -> (u64, u64) {
    let rows = home.grain().unwrap();
    assert_eq!(rows.len(), 1);
    (rows[0].own_food_only, rows[0].free)
}

/// Bags of oat meal from so many bushels, five of a bushel, for the meals from this day on.
fn bags(rules: &Rules, by: u32, oats: u64) -> Delivery {
    let good = crate::fixtures::good(rules, "oats");
    let source = GrainSource {
        pop: 0,
        at: GrainPlace::Store,
        good,
    };
    Delivery {
        pop: 0,
        good: crate::fixtures::good(rules, OAT_MEAL),
        bags: oats * 5,
        by,
        grain: vec![GrainUse {
            source,
            units: ExactRatio::from(oats),
        }],
    }
}

#[test]
fn ck894_a_home_keeps_a_bushel_for_each_day_without_food() {
    let rules = marked();
    let none = || even(30, 0);
    assert_eq!(kept(&home(&rules, 0, none(), 100)), (30, 70));
    // Ten whole days of ready food.
    assert_eq!(kept(&home(&rules, 812_000, none(), 100)), (20, 80));
    // It has twelve only, and the other days stay without.
    let poor = home(&rules, 0, none(), 12);
    assert_eq!(kept(&poor), (12, 0));
    assert_eq!(poor.uncovered().unwrap(), 18 * BUSHEL);
    // What comes in every day counts, but more than half on one day saves nothing for another.
    assert_eq!(kept(&home(&rules, 0, even(30, 50_000), 100)), (0, 100));
    assert_eq!(kept(&home(&rules, 0, even(30, 30_000), 100)), (8, 92));
    let mut late = none();
    late.add(20, 30 * i128::from(BURN)).unwrap();
    assert_eq!(kept(&home(&rules, 0, late, 100)), (20, 80));
}

#[test]
fn ck894_the_grain_for_the_mill_is_not_free_and_feeds_nobody_twice() {
    let rules = marked();
    let mut plan = home(&rules, 0, even(30, 0), 100);
    let order = bags(&rules, 0, 80);
    assert_eq!(plan.accept(&rules, &order).unwrap(), Some(order));
    // Its four hundred bags are forty days of food. The eighty bushels are spoken for, and only the other twenty are free.
    assert_eq!(kept(&plan), (0, 20));
    assert_eq!(plan.gaps(30).unwrap(), []);
    // A second order finds the twenty and no more, and a third nothing.
    let taken = plan.accept(&rules, &bags(&rules, 0, 50)).unwrap();
    assert_eq!(taken, Some(bags(&rules, 0, 20)));
    assert_eq!(kept(&plan), (0, 0));
    assert_eq!(plan.accept(&rules, &bags(&rules, 0, 1)).unwrap(), None);
}

#[test]
fn ck894_the_meals_before_the_first_bag_come_first() {
    let mut rules = marked();
    let meal = crate::fixtures::good(&rules, OAT_MEAL);
    rules.goods[meal].spoil_ppm = 0;
    let rules = rules.clone();
    let mut plan = home(&rules, 0, even(30, 0), 100);
    let order = bags(&rules, 5, 25);
    assert_eq!(plan.accept(&rules, &order).unwrap(), Some(order));
    // Five days before the bags, then twelve days and a half of them, and twelve days after.
    assert_eq!(kept(&plan), (17, 58));
    let gap = |from, days, kcal| Gap { from, days, kcal };
    let all = [
        gap(0, 5, BUSHEL * 10),
        gap(17, 1, BUSHEL),
        gap(18, 12, BUSHEL * 24),
    ];
    let whole = |gaps: &[Gap]| gaps.iter().map(|gap| gap.kcal).sum::<u128>();
    let gaps = plan.gaps(30).unwrap();
    assert_eq!(whole(&gaps), whole(&all));
    assert!(
        all.iter()
            .all(|gap| gaps.iter().any(|it| it.from == gap.from))
    );
    // Rows only where the days change, however long the plan is.
    let rows = [30, 365].map(|days| {
        let gaps = home(&rules, 0, even(days, 0), 100).gaps(days).unwrap();
        assert_eq!(whole(&gaps), BUSHEL * 2 * u128::from(days));
        gaps.len()
    });
    assert!(rows[0] == rows[1] && rows[0] <= 3, "{rows:?}");
    // With twenty bushels the mill gets what the five days leave.
    let mut plan = home(&rules, 0, even(30, 0), 20);
    let taken = plan.accept(&rules, &bags(&rules, 5, 25)).unwrap();
    assert_eq!(taken, Some(bags(&rules, 5, 15)));
    assert_eq!(kept(&plan), (5, 0));
    assert_eq!(plan.uncovered().unwrap(), 17 * BUSHEL);
}

#[test]
fn ck894_the_grain_lasts_to_the_end_of_the_harvest_month() {
    let mut rules = marked();
    let days = |rules: &Rules, month, day| {
        let date = Date {
            year: 768,
            month,
            day,
            hour: 12,
        };
        harvest_month_end(rules, date).unwrap().0
    };
    // The tools' half a year is no rule here.
    assert_eq!(
        [(9, 1), (9, 30), (8, 31)].map(|(m, d)| days(&rules, m, d)),
        [30, 1, 31]
    );
    assert_eq!(days(&rules, 10, 9), 357);
    // A month later in the year, the same home keeps a month more.
    let harvest = rules.seasons.get_mut("grain").unwrap();
    harvest.rotate_right(1);
    let rules = rules.clone();
    assert_eq!(
        [(9, 1), (10, 31), (11, 1)].map(|(m, d)| days(&rules, m, d)),
        [61, 1, 365]
    );
    let [early, late] = [30, 61].map(|days| kept(&home(&rules, 0, even(days, 0), 100)));
    assert_eq!((early, late), ((30, 70), (61, 39)));
}

#[test]
fn ck894_what_it_keeps_for_long_covers_its_losses_too() {
    let rules = marked();
    let oats = crate::fixtures::good(&rules, "oats");
    let rate = rules.goods[oats].spoil_ppm;
    let value = rules.goods[oats].food_value();
    let lot = Lot::sure(
        1_000,
        value,
        Wear {
            rate,
            ..Wear::default()
        },
        rate,
    );
    let plan = HomePlan::for_test(BURN, 0, even(365, 0), oats, lot);
    // Half of 365 bushels lie for the year on average. Counted noon by noon, with what each bushel takes along, eight of them are lost.
    assert_eq!(kept(&plan), (373, 627));
}
