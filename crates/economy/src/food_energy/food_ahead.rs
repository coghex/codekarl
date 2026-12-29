//! The food a household can count on by each month's end of the coming year, and the leanest of them (CK-786).

use super::{FoodHistory, nearest};
use ck_sim::Date;

#[cfg(test)]
mod tests;

/// Month ends a household looks ahead to: this month's and those of the twelve months after it.
const MONTH_ENDS: usize = 13;

/// The months a year's forecast reads: the one in progress, and all that its twelfth row looks ahead to.
const FORECAST_MONTHS: usize = 12 + MONTH_ENDS;

/// The fewest days of food that a family keeps when it pays with food for its buildings' tools (CK-833).
const LEAST_DAYS_TO_HARVEST: u64 = 183;

/// The days from `date`, itself included, to the end of the first month from this one on in which grain comes in. They are never fewer
/// than half a year and never more than the coming twelve months, which stand also where no month brings grain (CK-833).
pub(crate) fn days_to_harvest(rules: &crate::Rules, date: Date) -> Option<u64> {
    let grain = rules.seasons.get("grain");
    let mut month = CalendarDay::of(date);
    let (mut days, mut year, mut harvest) = (0, 0, None);
    for _ in 0..12 {
        let length = u64::from(month.month_days()?);
        // The first month counts from today, and every other from its first day.
        days += length + 1 - u64::from(month.day);
        year += length;
        let share = grain.and_then(|shares| shares.get(usize::from(month.month - 1)));
        if harvest.is_none() && share.is_some_and(|&share| share > 0) {
            harvest = Some(days);
        }
        month = month.next_month()?;
    }
    Some(harvest.unwrap_or(year).clamp(LEAST_DAYS_TO_HARVEST, year))
}

/// Food coming in and food paid out, in whole kcal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Flow {
    received: u128,
    paid: u128,
}

impl Flow {
    fn net(self) -> Option<i128> {
        i128::try_from(self.received)
            .ok()?
            .checked_sub(i128::try_from(self.paid).ok()?)
    }

    fn plus(self, other: Self) -> Option<Self> {
        Some(Self {
            received: self.received.checked_add(other.received)?,
            paid: self.paid.checked_add(other.paid)?,
        })
    }

    /// The part for `days` of the `all` days. What it comes to, in less out, is rounded once.
    fn share(self, days: u8, all: u8) -> Option<Self> {
        if days == all {
            return Some(self);
        }
        let part = |amount: i128| nearest(amount.checked_mul(i128::from(days))?, i128::from(all));
        let received = part(i128::try_from(self.received).ok()?)?;
        Some(Self {
            received: u128::try_from(received).ok()?,
            paid: u128::try_from(received.checked_sub(part(self.net()?)?)?).ok()?,
        })
    }
}

/// The two parts of a month's food: what comes on its first day and what comes on its other days.
#[derive(Clone, Copy, Default)]
struct MonthFlow {
    first: Flow,
    other: Flow,
}

/// What a household's two records say of the months ahead.
struct Records<'a> {
    received: &'a FoodHistory,
    paid: &'a FoodHistory,
}

impl Records<'_> {
    /// What this month's other days still bring. All of the first day's food is in: payday runs before the first meal.
    fn still_to_come(&self) -> Flow {
        Flow {
            received: u128::from(self.received.still_to_come()),
            paid: u128::from(self.paid.still_to_come()),
        }
    }

    /// The month this many months after this one. The same calendar month stands for it in every year.
    fn month(&self, after: usize) -> MonthFlow {
        let [received, paid] = [self.received, self.paid].map(|record| record.month_ahead(after));
        let flow = |part: usize| Flow {
            received: u128::from(received[part]),
            paid: u128::from(paid[part]),
        };
        MonthFlow {
            first: flow(0),
            other: flow(1),
        }
    }
}

/// A cargo on its way home, and the day it arrives where that is known.
#[derive(Clone, Copy)]
struct Cargo {
    kcal: u128,
    arrives: Option<CalendarDay>,
}

/// A calendar day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct CalendarDay {
    year: u16,
    month: u8,
    day: u8,
}

impl CalendarDay {
    fn of(date: Date) -> Self {
        Self {
            year: date.year,
            month: date.month,
            day: date.day,
        }
    }

    /// The plan reaches past the calendar at both ends, from the December before its first year and to the year after its last. The
    /// calendar repeats every 400 years.
    fn month_days(self) -> Option<u8> {
        ck_sim::days_in_month((self.year.max(1) - 1) % 400 + 1, self.month).ok()
    }

    fn next_month(self) -> Option<Self> {
        let (year, month) = if self.month == 12 {
            (self.year.checked_add(1)?, 1)
        } else {
            (self.year, self.month + 1)
        };
        Some(Self {
            year,
            month,
            day: 1,
        })
    }

    fn month_end(self) -> Option<Self> {
        Some(Self {
            day: self.month_days()?,
            ..self
        })
    }

    /// The last day of the month before.
    fn month_before(self) -> Option<Self> {
        let (year, month) = if self.month == 1 {
            (self.year.checked_sub(1)?, 12)
        } else {
            (self.year, self.month - 1)
        };
        Self {
            year,
            month,
            day: 1,
        }
        .month_end()
    }
}

/// One day a household looks ahead to, and the food that comes by its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Point {
    /// Days from today to that day, both included.
    days: u64,
    flow: Flow,
    cargo: u128,
}

impl Point {
    /// All the food that comes by then, less what is paid out.
    fn coming(&self) -> Option<i128> {
        self.flow
            .net()?
            .checked_add(i128::try_from(self.cargo).ok()?)
    }
}

/// The food coming to a household by each day it looks ahead to: the end of this month and of the twelve after it, and the day
/// before a cargo arrives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoodAhead {
    points: Vec<Point>,
}

/// The day by which a household is leanest, and the food it can count on by then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leanest {
    /// Days from today to that day, both included.
    pub days: u64,
    /// The food held and the food coming by then, less what is paid out, and never below nothing.
    pub food: u128,
    /// Food coming in by then, without cargo.
    pub received: u128,
    /// Food paid out by then.
    pub paid: u128,
    /// Food in cargo that has arrived by then or whose arrival is not known.
    pub cargo: u128,
}

impl Leanest {
    /// The household's figure at this daily burn: the food over the burn of the days to that day, in whole millionths.
    #[must_use]
    pub fn figure(&self, burn: u64) -> Option<u128> {
        super::sustainability(
            self.food,
            u128::from(burn).checked_mul(u128::from(self.days))?,
        )
    }

    /// The kcal the household asks for at this daily burn.
    #[must_use]
    pub fn requested(&self, rules: &super::FoodEnergyRules, burn: u64) -> Option<u64> {
        super::requested_intake(rules, burn, self.food, self.days)
    }
}

impl FoodAhead {
    /// What a household can count on from the place's present day. On the first of a month before its payday the last month is not
    /// over, and that morning reads as its last day.
    #[must_use]
    pub fn of(rules: &crate::Rules, place: &crate::PlaceState, pop: usize) -> Option<Self> {
        let today = place.now.date().ok()?;
        let records = records(place, pop)?;
        Self::build(
            record_day(&records, today)?,
            &records,
            0,
            records.still_to_come(),
            &cargoes(rules, place, pop, today)?,
        )
    }

    /// The points seen from `today`, a day of the month `months_on` after the records' month in progress. `still_to_come` is what
    /// the rest of that month brings.
    fn build(
        today: CalendarDay,
        records: &Records<'_>,
        months_on: usize,
        still_to_come: Flow,
        cargoes: &[Cargo],
    ) -> Option<Self> {
        let mut points = Vec::with_capacity(MONTH_ENDS + cargoes.len());
        let mut before = Flow::default();
        let mut days_before = 0_u64;
        let mut from = today;
        for after in 0..MONTH_ENDS {
            let end = from.month_end()?;
            let month = if after == 0 {
                MonthFlow {
                    first: Flow::default(),
                    other: still_to_come,
                }
            } else {
                records.month(months_on + after)
            };
            // The first of a month is never one of its other days.
            let others_from = from.day.max(2);
            let others = |to: u8| (to + 1).saturating_sub(others_from);
            // Empty, and so without any memory of its own, in a month no cargo arrives in.
            let mut last_days = cargoes
                .iter()
                .filter_map(|cargo| cargo.arrives)
                .filter(|day| (day.year, day.month) == (from.year, from.month))
                .filter(|day| day.day > from.day)
                .map(|day| day.day - 1)
                .collect::<Vec<_>>();
            last_days.sort_unstable();
            last_days.dedup();
            // Each is before the month's last day, since the cargo arrives within the month.
            for day in last_days.into_iter().chain([end.day]) {
                let by = CalendarDay { day, ..from };
                points.push(Point {
                    days: days_before + u64::from(day - from.day) + 1,
                    flow: before
                        .plus(month.first)?
                        .plus(month.other.share(others(day), others(end.day))?)?,
                    cargo: arrived(cargoes, by)?,
                });
            }
            before = before.plus(month.first)?.plus(month.other)?;
            days_before += u64::from(end.day - from.day) + 1;
            from = from.next_month()?;
        }
        Some(Self { points })
    }

    /// The day by which a household that holds this much food has the least for each day to it. Of equal days it is the nearest.
    #[must_use]
    pub fn leanest(&self, held: u128) -> Option<Leanest> {
        let held = i128::try_from(held).ok()?;
        let mut leanest: Option<Leanest> = None;
        for point in &self.points {
            let food = u128::try_from(held.checked_add(point.coming()?)?.max(0)).ok()?;
            let leaner = match &leanest {
                None => true,
                Some(least) => {
                    food.checked_mul(u128::from(least.days))?
                        < least.food.checked_mul(u128::from(point.days))?
                }
            };
            if leaner {
                leanest = Some(Leanest {
                    days: point.days,
                    food,
                    received: point.flow.received,
                    paid: point.flow.paid,
                    cargo: point.cargo,
                });
            }
        }
        leanest
    }

    /// The food a household must hold today so that this daily burn is covered by every one of its days.
    #[must_use]
    pub fn needed(&self, burn: u64) -> Option<i128> {
        let mut most = None;
        for point in &self.points {
            let needed = i128::from(burn)
                .checked_mul(i128::from(point.days))?
                .checked_sub(point.coming()?)?;
            most = most.max(Some(needed));
        }
        most
    }

    /// All the cargo that comes within the view.
    #[cfg(test)]
    pub(crate) fn cargo(&self) -> u128 {
        self.points.last().unwrap().cargo
    }

    /// One day a year on, with nothing coming but this cargo.
    #[cfg(test)]
    pub(crate) fn year(cargo: u128) -> Self {
        Self::by_day(365, cargo)
    }

    /// One day this many days on, with nothing coming but this cargo.
    #[cfg(test)]
    pub(crate) fn by_day(days: u64, cargo: u128) -> Self {
        Self {
            points: vec![Point {
                days,
                flow: Flow::default(),
                cargo,
            }],
        }
    }
}

fn records(place: &crate::PlaceState, pop: usize) -> Option<Records<'_>> {
    let consumption = &place.pops.get(pop)?.consumption;
    Some(Records {
        received: &consumption.food_history,
        paid: &consumption.food_out_history,
    })
}

/// The day the records are at. They turn to a new month at its payday, on the noon of the first. The record of a household that
/// was formed after that has not turned, and is at the first all the same.
fn record_day(records: &Records<'_>, today: Date) -> Option<CalendarDay> {
    let day = CalendarDay::of(today);
    if day.day == 1 && today.hour <= 12 && !records.received.on_first_day() {
        day.month_before()
    } else {
        Some(day)
    }
}

/// Food in cargo that has arrived by the end of a day, and in cargo with no known arrival.
fn arrived(cargoes: &[Cargo], by: CalendarDay) -> Option<u128> {
    cargoes
        .iter()
        .filter(|cargo| cargo.arrives.is_none_or(|day| day <= by))
        .try_fold(0_u128, |sum, cargo| sum.checked_add(cargo.kcal))
}

/// The food in a household's cargoes on their way home, without supplies and without outbound wants. A load without food is none of them:
/// nothing changes for the household's meals on the day it comes.
fn cargoes(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop: usize,
    today: Date,
) -> Option<Vec<Cargo>> {
    let now = ck_sim::GameTime::from_date(today).ok()?.hours();
    let mut out = Vec::new();
    for trip in &place.trade.expeditions {
        if !super::brings_food_home(trip, pop) {
            continue;
        }
        let kcal = super::cargo_kcal(rules, trip)?;
        if kcal == 0 {
            continue;
        }
        let arrives = trip
            .remaining_hours(rules)
            .and_then(|hours| u64::try_from(hours.ceil().to_integer()).ok())
            .and_then(|hours| now.checked_add(hours))
            .and_then(|hours| ck_sim::GameTime::from_hours(hours).date().ok())
            .map(CalendarDay::of);
        out.push(Cargo { kcal, arrives });
    }
    Some(out)
}

/// A household's figure for the first of each coming month, after that morning's payday and before that day's meal, in whole
/// millionths, with today's stores, today's eating and the records' months.
#[must_use]
pub(super) fn year_ahead(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop: usize,
    today: Date,
    burn: u64,
    daily_eaten: u64,
    held: u128,
) -> Option<Vec<(u16, u8, i64)>> {
    let records = records(place, pop)?;
    let cargoes = cargoes(rules, place, pop, today)?;
    first_days(
        &records,
        cargoes,
        record_day(&records, today)?,
        burn,
        daily_eaten,
        held,
    )
}

/// The months ahead as every row of a year's forecast reads them, reckoned once for all twelve.
struct MonthsAhead {
    /// Each month's first day, from the month in progress on.
    from: [CalendarDay; FORECAST_MONTHS],
    /// Its number of days.
    days: [u8; FORECAST_MONTHS],
    /// What it brings less what is paid out: on its first day, and on its other days.
    net: [[i128; 2]; FORECAST_MONTHS],
}

impl MonthsAhead {
    fn of(records: &Records<'_>, today: CalendarDay) -> Option<Self> {
        let mut out = Self {
            from: [today; FORECAST_MONTHS],
            days: [today.month_days()?; FORECAST_MONTHS],
            net: [[0; 2]; FORECAST_MONTHS],
        };
        for after in 1..FORECAST_MONTHS {
            let from = out.from[after - 1].next_month()?;
            out.from[after] = from;
            out.days[after] = from.month_days()?;
            // The same twelve months come round again.
            out.net[after] = if after > 12 {
                out.net[after - 12]
            } else {
                let month = records.month(after);
                [month.first.net()?, month.other.net()?]
            };
        }
        Some(out)
    }

    /// The food and the days of the leanest point seen from the first of the month `after`, with `held` in hand after that
    /// morning's payday and no cargo with a known arrival on its way. This is what [`FoodAhead::build`] and
    /// [`FoodAhead::leanest`] come to then, since every point is a month's end.
    fn leanest_from(&self, after: usize, held: i128) -> Option<(u128, u64)> {
        let mut food = held.checked_add(self.net[after][1])?;
        let mut days = u64::from(self.days[after]);
        let mut leanest = (food.max(0).unsigned_abs(), days);
        for month in after + 1..after + MONTH_ENDS {
            food = food
                .checked_add(self.net[month][0])?
                .checked_add(self.net[month][1])?;
            days += u64::from(self.days[month]);
            let here = food.max(0).unsigned_abs();
            if here.checked_mul(u128::from(leanest.1))? < leanest.0.checked_mul(u128::from(days))? {
                leanest = (here, days);
            }
        }
        Some(leanest)
    }
}

fn first_days(
    records: &Records<'_>,
    cargoes: Vec<Cargo>,
    today: CalendarDay,
    burn: u64,
    daily_eaten: u64,
    held: u128,
) -> Option<Vec<(u16, u8, i64)>> {
    let months = MonthsAhead::of(records, today)?;
    // The holding forecast for the end of the month before the row, from the start of its first day.
    let mut holding = i128::try_from(held).ok()?;
    let mut month_net = records.still_to_come().net()?;
    let mut on_the_way = cargoes;
    let mut out = Vec::with_capacity(12);
    for after in 1..=12 {
        let before = months.from[after - 1];
        let end = before.month_end()?;
        let (home, later): (Vec<_>, Vec<_>) = on_the_way
            .into_iter()
            .partition(|cargo| cargo.arrives.is_none_or(|day| day <= end));
        on_the_way = later;
        holding = holding
            .checked_add(month_net)?
            .checked_add(i128::try_from(arrived(&home, end)?).ok()?)?
            .checked_sub(
                i128::from(daily_eaten).checked_mul(i128::from(end.day - before.day) + 1)?,
            )?
            .max(0);
        let from = months.from[after];
        let [first, other] = months.net[after];
        month_net = first.checked_add(other)?;
        let held = holding.checked_add(first)?.max(0);
        let (food, days) = if on_the_way.is_empty() {
            months.leanest_from(after, held)?
        } else {
            // A cargo still to come has points of its own.
            let still_to_come = records.month(after).other;
            let leanest = FoodAhead::build(from, records, after, still_to_come, &on_the_way)?
                .leanest(held.unsigned_abs())?;
            (leanest.food, leanest.days)
        };
        let figure = super::sustainability(food, u128::from(burn).checked_mul(u128::from(days))?)?;
        out.push((from.year, from.month, i64::try_from(figure).ok()?));
    }
    Some(out)
}
