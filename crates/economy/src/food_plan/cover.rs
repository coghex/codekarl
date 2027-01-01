//! What a home can count on of its food by day (CK-894).
//!
//! Of each good there is one amount: all that has come to the home, less what it has paid and eaten. Its losses are not taken off this gross
//! amount but counted beside it, and what can be eaten is the one less the other. The stores are not followed, so it is a lower bound.
//!
//! - A store loses a unit when the losses of its noons have added up to one. Moving and opening food takes those losses along, and eating it
//!   takes some of them away. So all that is ever lost is no more than the losses that were begun, and at each noon the highest rate on the
//!   gross amount. What was paid or eaten before a noon loses nothing at it.
//! - Food of others that lies with the home's own loses too, and all of that may fall on the home's. Where nothing more is laid in, in a
//!   building or an account, that is never more than what the home has there.
//! - On a day all that comes is laid in before anything is eaten. Only when the gross amount is exactly nothing are its losses over. A store
//!   in which food of others stays keeps what it has begun to lose.
//!
//! A larger payment may look better than a smaller one here. So each amount that is to be given is tried as it is.

use super::hold::Lack;
use crate::spoilage::SCALE;

/// Food of one good that lies in one place, or that comes to a home at one time. Losses are in millionths of a kcal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Part {
    pub(crate) kcal: u128,
    /// The losses that the place has begun. They may take food from the first noon on.
    pub(crate) begun: u128,
    /// The most that it loses at a noon, in millionths.
    pub(crate) rate: u32,
    /// The kcal that lie with it and are not for the home.
    pub(crate) beside: u128,
    /// The first day whose meals can use it, counted from today as 0.
    pub(crate) from: u64,
    /// Whether a noon comes before the meals of that day.
    pub(crate) early: bool,
    /// Whether nothing more is laid in there. All that it loses is then no more than what the home has there.
    pub(crate) closed: bool,
}

/// All the food of one good that a home has or gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Food {
    pub(crate) good: usize,
    /// The kcal of a unit.
    pub(crate) unit: u64,
    /// What the good loses a day at home, in millionths.
    pub(crate) rate: u32,
    /// Its parts by the day on which they come.
    pub(crate) parts: Vec<Part>,
}

impl Food {
    /// What is there today, in kcal.
    fn today(&self) -> Option<u128> {
        let parts = self.parts.iter().filter(|part| part.from == 0);
        parts.map(|part| part.kcal).try_fold(0, u128::checked_add)
    }
}

/// What the food of others in one place costs the home, with what the place had begun to lose.
#[derive(Clone, Copy, Debug)]
struct Beside {
    lost: u128,
    /// What comes to it at each noon.
    daily: u128,
    /// It is never more than this.
    most: Option<u128>,
    /// Whether food of others stays there when the home has none left.
    stays: bool,
}

impl Beside {
    fn of(part: &Part) -> Option<Self> {
        let lies = part.kcal.checked_add(part.beside)?;
        // A unit that leaves takes its part of the losses along, which is more than a unit where more has been begun than lies there.
        let over = part.begun.saturating_sub(lies.checked_mul(SCALE)?);
        let most = part.kcal.checked_mul(SCALE)?.checked_add(over)?;
        Some(Self {
            lost: part.begun,
            daily: part.beside.checked_mul(part.rate.into())?,
            most: part.closed.then_some(most),
            stays: !part.closed && part.beside > 0,
        })
    }

    fn counts(&self) -> u128 {
        self.most.map_or(self.lost, |most| most.min(self.lost))
    }

    /// The noons to come at each of which all of `daily` counts. None where no more counts at all.
    fn even(&self) -> Option<u128> {
        let most = self.most.filter(|_| self.daily > 0)?;
        let left = most.checked_sub(self.lost).filter(|&left| left > 0)?;
        Some(left / self.daily)
    }

    /// What it counts at each of the even noons.
    fn each(&self) -> u128 {
        let full = self.most.is_some_and(|most| self.lost >= most);
        if full { 0 } else { self.daily }
    }
}

/// One good while it is eaten.
struct Table<'a> {
    food: &'a Food,
    /// How many of its parts have come.
    come: usize,
    /// The day up to which the noons have passed.
    day: u64,
    /// All that has come, less what was paid and eaten.
    gross: u128,
    /// The highest rate of what has come, in millionths.
    rate: u128,
    /// What the gross amount has lost at the noons.
    lost: u128,
    beside: Vec<Beside>,
    /// Those that came after the last noon. What they have begun to lose does not count yet.
    fresh: Vec<Beside>,
}

impl<'a> Table<'a> {
    /// The food of today, less what is given away of it at once. None if that is more than what is there.
    fn new(food: &'a Food, taken: u128) -> Option<Self> {
        let mut table = Self {
            food,
            come: 0,
            day: 0,
            gross: 0,
            rate: 0,
            lost: 0,
            beside: Vec::new(),
            fresh: Vec::new(),
        };
        table.lay_in()?;
        table.gross = table.gross.checked_sub(taken)?;
        // The noon of today may still be to come.
        if food.parts.first().is_some_and(|part| part.early) {
            table.noons(1)?;
        }
        Some(table)
    }

    /// Lays in all that comes today.
    fn lay_in(&mut self) -> Option<()> {
        while let Some(part) = self.food.parts.get(self.come) {
            if part.from > self.day {
                break;
            }
            self.gross = self.gross.checked_add(part.kcal)?;
            self.rate = self.rate.max(part.rate.max(self.food.rate).into());
            if part.begun > 0 || part.beside > 0 {
                self.fresh.push(Beside::of(part)?);
            }
            self.come += 1;
        }
        Some(())
    }

    /// Ends all losses of food that is gone, before a noon.
    fn end(&mut self) {
        let unit = u128::from(self.food.unit) * SCALE;
        self.beside.append(&mut self.fresh);
        self.beside.retain(|it| it.stays);
        for it in &mut self.beside {
            // After a noon less than a unit is begun. It may take what comes from the next noon on.
            it.lost = if it.daily > 0 {
                unit
            } else {
                it.lost.min(unit)
            };
        }
        self.fresh.append(&mut self.beside);
        self.lost = 0;
        self.rate = 0;
    }

    /// Lets so many noons pass over what is there, with nothing eaten between them.
    fn noons(&mut self, noons: u64) -> Option<()> {
        if noons == 0 {
            return Some(());
        }
        if self.gross == 0 {
            self.end();
            return Some(());
        }
        let noons = u128::from(noons);
        self.beside.append(&mut self.fresh);
        let daily = self.gross.checked_mul(self.rate)?;
        self.lost = self.lost.checked_add(daily.checked_mul(noons)?)?;
        for it in &mut self.beside {
            it.lost = it.lost.checked_add(it.daily.checked_mul(noons)?)?;
        }
        Some(())
    }

    /// All the losses that count by now.
    fn losses(&self) -> Option<u128> {
        let mut beside = self.beside.iter().map(Beside::counts);
        beside.try_fold(self.lost, u128::checked_add)
    }

    /// What can be eaten now, in whole kcal. The losses are rounded up, once.
    fn left(&self) -> Option<u128> {
        Some(self.gross.saturating_sub(self.losses()?.div_ceil(SCALE)))
    }

    fn comes(&self) -> u64 {
        let part = self.food.parts.get(self.come);
        part.map_or(u64::MAX, |part| part.from)
    }

    /// Goes on to the meals of a day.
    fn until(&mut self, day: u64) -> Option<()> {
        while self.day < day {
            let next = self.comes().min(day);
            self.noons(next - self.day)?;
            self.day = next;
            self.lay_in()?;
        }
        Some(())
    }

    /// The days from this one on, at most `most`, on which the same happens every noon.
    fn even_days(&self, most: u64) -> u64 {
        if !self.fresh.is_empty() {
            return 1;
        }
        let noons = self.beside.iter().filter_map(Beside::even).min();
        let noons = noons.map_or(u64::MAX, |noons| u64::try_from(noons).unwrap_or(u64::MAX));
        noons
            .saturating_add(1)
            .min(self.comes() - self.day)
            .min(most)
    }

    /// Feeds as many as it can in full of the `days` even days from now on, each with its part of the lack. It goes on to the last of them.
    fn feed_even(&mut self, lack: &Lack, done: u64, days: u64) -> Option<u64> {
        let had = lack.by(done)?;
        let losses = self.losses()?;
        let mut each = self.beside.iter().map(Beside::each);
        let each = each.try_fold(0, u128::checked_add)?;
        // What is lost by the meals of the day after so many noons, when the days before it are fed in full.
        let lost_after = |noons: u64| {
            let eaten = eaten_before_noons(lack, done, noons)?;
            let gross = self.gross.checked_mul(noons.into())?.checked_sub(eaten)?;
            let more = each.checked_mul(noons.into())?;
            gross.checked_mul(self.rate)?.checked_add(more)
        };
        let fed = |days: u64| {
            let eaten = lack.by(done + days)? - had;
            let Some(stays) = self.gross.checked_sub(eaten) else {
                return Some(false);
            };
            let lost = losses.checked_add(lost_after(days - 1)?)?;
            Some(stays >= lost.div_ceil(SCALE))
        };
        // If a day is fed, all before it are: more is eaten and lost on each.
        let (mut least, mut most) = (0_u64, days);
        while least < most {
            let tried = most - (most - least) / 2;
            if fed(tried)? {
                least = tried;
            } else {
                most = tried - 1;
            }
        }
        if least > 0 {
            let noons = u128::from(least - 1);
            let eaten = eaten_before_noons(lack, done, least - 1)?;
            let gross = self.gross.checked_mul(noons)?.checked_sub(eaten)?;
            self.lost = self.lost.checked_add(gross.checked_mul(self.rate)?)?;
            for it in &mut self.beside {
                it.lost = it.lost.checked_add(it.daily.checked_mul(noons)?)?;
            }
            self.gross = self.gross.checked_sub(lack.by(done + least)? - had)?;
            self.day += least - 1;
        }
        Some(least)
    }

    /// Eats for one lack, and gives what it leaves of it.
    fn feed(&mut self, lack: &Lack, left: &mut Vec<Lack>) -> Option<()> {
        let mut push = |done: u64, days: u64, kcal: u128| {
            if kcal > 0 {
                left.push(Lack {
                    from: lack.from + done,
                    days,
                    kcal,
                    ..*lack
                });
            }
        };
        let mut done = 0_u64;
        while done < lack.days {
            self.until(lack.from + done)?;
            let days = self.even_days(lack.days - done);
            let fed = self.feed_even(lack, done, days)?;
            done += fed;
            if fed == days {
                continue;
            }
            // A day that is not fed in full takes all there is. Nothing can be eaten after it until something comes.
            self.until(lack.from + done)?;
            let wanted = lack.by(done + 1)? - lack.by(done)?;
            let given = wanted.min(self.left()?);
            self.gross -= given;
            if given > 0 {
                push(done, 1, wanted - given);
                done += 1;
            }
            let until = self.comes().saturating_sub(lack.from).min(lack.days);
            push(done, until - done, lack.by(until)? - lack.by(done)?);
            done = until;
        }
        Some(())
    }

    fn feed_all(&mut self, lacks: &[Lack]) -> Option<Vec<Lack>> {
        let mut left = Vec::new();
        for lack in lacks {
            self.feed(lack, &mut left)?;
        }
        Some(left)
    }

    /// What may be lost by the end of a day of all that has come, in whole kcal.
    fn lost(&mut self, day: u64) -> Option<u128> {
        self.until(day)?;
        Some(self.gross - self.left()?)
    }
}

/// What has been eaten before each of the next `noons` noons, added up, when each day from `done` on gets its part of the lack.
fn eaten_before_noons(lack: &Lack, done: u64, noons: u64) -> Option<u128> {
    // The sums of the first 1, 2, ... days from `done` on.
    let first = lack.kcal.checked_mul(u128::from(done) + 1)?;
    let sums = floor_sum(noons.into(), lack.days.into(), lack.kcal, first)?;
    sums.checked_sub(lack.by(done)?.checked_mul(noons.into())?)
}

/// The sum of `(first + step * i) / by`, each rounded down, for `i` from 0 to `count - 1`.
fn floor_sum(mut count: u128, mut by: u128, mut step: u128, mut first: u128) -> Option<u128> {
    let mut sum = 0_u128;
    // The whole steps are added at once. What is left is counted along the other axis in the next round.
    while count > 0 {
        let pairs = count.checked_mul(count - 1)? / 2;
        sum = sum
            .checked_add(pairs.checked_mul(step / by)?)?
            .checked_add(count.checked_mul(first / by)?)?;
        step %= by;
        first %= by;
        let top = step.checked_mul(count)?.checked_add(first)?;
        if top < by {
            break;
        }
        count = top / by;
        first = top % by;
        std::mem::swap(&mut by, &mut step);
    }
    Some(sum)
}

/// Food in the order in which it is eaten in every reckoning: what loses fastest first, and of equal goods the first in the rules.
pub(crate) fn in_order(foods: &mut [Food]) {
    foods.sort_by_key(|food| (std::cmp::Reverse(food.rate), food.good));
    for food in foods {
        food.parts.sort_by_key(|part| part.from);
    }
}

/// The kcal of a good in a list of units by good.
fn kcal_of(food: &Food, taken: &[(usize, u64)]) -> Option<u128> {
    let mut units = taken.iter().filter(|row| row.0 == food.good);
    let units = units.try_fold(0_u128, |sum, row| sum.checked_add(row.1.into()))?;
    units.checked_mul(food.unit.into())
}

/// Whether all of these units by good are there today.
pub(crate) fn has(foods: &[Food], taken: &[(usize, u64)]) -> Option<bool> {
    for &(good, units) in taken {
        if units > 0 && !foods.iter().any(|food| food.good == good) {
            return Some(false);
        }
    }
    for food in foods {
        if kcal_of(food, taken)? > food.today()? {
            return Some(false);
        }
    }
    Some(true)
}

/// What these foods leave lacking, when `taken` is given away of them at once: units by good. None if they are not all there.
pub(crate) fn eat(
    foods: &[Food],
    taken: &[(usize, u64)],
    mut lacks: Vec<Lack>,
) -> Option<Vec<Lack>> {
    for food in foods {
        let mut table = Table::new(food, kcal_of(food, taken)?)?;
        lacks = table.feed_all(&lacks)?;
    }
    Some(lacks)
}

/// What may be lost of these foods by the end of each of the `days`, which go up, when they are eaten for the lacks: in kcal.
pub(crate) fn lost(foods: &[Food], mut lacks: Vec<Lack>, days: &[u64]) -> Option<Vec<u128>> {
    let mut lost = vec![0_u128; days.len()];
    for food in foods {
        let mut table = Table::new(food, 0)?;
        let mut left = Vec::new();
        let mut rest = lacks;
        for (&day, lost) in days.iter().zip(&mut lost) {
            let (mut now, mut later) = (Vec::new(), Vec::new());
            for lack in rest {
                let [before, after] =
                    lack.split(day.saturating_add(1).saturating_sub(lack.from))?;
                now.extend(before);
                later.extend(after);
            }
            left.extend(table.feed_all(&now)?);
            *lost = lost.checked_add(table.lost(day)?)?;
            rest = later;
        }
        left.extend(table.feed_all(&rest)?);
        lacks = left;
    }
    Some(lost)
}

#[cfg(test)]
#[path = "cover_tests.rs"]
mod tests;
