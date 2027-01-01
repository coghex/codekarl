//! The coming days of a home in runs of even days, and what the food that comes in leaves it lacking on them (CK-894).

use super::hold::Lack;

/// Days on end on which the same food comes in every day, after what comes on the first of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) days: u64,
    /// Net kcal that are there before the meals of the first day.
    pub(crate) first: i128,
    /// Net kcal that come in evenly over all the days.
    pub(crate) spread: i128,
}

impl Run {
    /// What has come in evenly by the end of the first `days` days.
    fn by(&self, days: u64) -> Option<i128> {
        let part = self.spread.checked_mul(i128::from(days))?;
        part.checked_div_euclid(i128::from(self.days))
    }

    /// The first `days` days and the rest.
    fn split(self, days: u64) -> Option<(Self, Self)> {
        let spread = self.by(days)?;
        let before = Self {
            days,
            first: self.first,
            spread,
        };
        let after = Self {
            days: self.days.checked_sub(days)?,
            first: 0,
            spread: self.spread.checked_sub(spread)?,
        };
        Some((before, after))
    }
}

/// The coming days of a home, in order from today.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Runs(pub(crate) Vec<Run>);

impl Runs {
    /// Leaves out what comes after the first `days` days.
    pub(crate) fn end_after(&mut self, days: u64) -> Option<()> {
        let mut left = days;
        let mut runs = Vec::with_capacity(self.0.len());
        for run in self.0.drain(..) {
            if left == 0 {
                break;
            }
            let run = if run.days > left {
                run.split(left)?.0
            } else {
                run
            };
            left -= run.days;
            runs.push(run);
        }
        self.0 = runs;
        Some(())
    }

    /// Adds food that is there before the meals of `day`. Food that comes after the last day is of no use here.
    pub(crate) fn add(&mut self, day: u64, kcal: i128) -> Option<()> {
        let mut from = 0_u64;
        for at in 0..self.0.len() {
            let run = self.0[at];
            let until = from.checked_add(run.days)?;
            if day < until {
                let run = if day == from {
                    &mut self.0[at]
                } else {
                    let (before, after) = run.split(day - from)?;
                    self.0[at] = before;
                    self.0.insert(at + 1, after);
                    &mut self.0[at + 1]
                };
                run.first = run.first.checked_add(kcal)?;
                return Some(());
            }
            from = until;
        }
        Some(())
    }

    /// What a home that burns `burn` a day lacks when it eats only what comes in, and pays out what goes out, the earliest first. What a
    /// full day leaves is carried on. Of today's meals it has already eaten `spent`.
    pub(crate) fn lacks(&self, burn: u64, spent: u64) -> Option<Vec<Lack>> {
        let mut runs = self.0.clone();
        if let Some(today) = runs.first().copied().filter(|run| run.days > 1) {
            let (today, rest) = today.split(1)?;
            runs[0] = today;
            runs.insert(1, rest);
        }
        let mut from = 0_u64;
        let mut left = 0_i128;
        let mut lacks = Vec::with_capacity(runs.len());
        let mut push = |from: u64, days: u64, kcal: i128, pays: bool| {
            if days > 0 && kcal > 0 {
                let kcal = kcal.unsigned_abs();
                lacks.push(Lack {
                    from,
                    days,
                    kcal,
                    pays,
                });
            }
        };
        for (index, run) in runs.iter().enumerate() {
            let daily = i128::from(burn.checked_sub(if index == 0 { spent } else { 0 })?);
            left = left.checked_add(run.first)?;
            push(from, 1, -left.min(0), true);
            left = left.max(0);
            // What the days need beside what comes in on them, by the end of each.
            let needs = |days: u64| {
                daily
                    .checked_mul(i128::from(days))?
                    .checked_sub(run.by(days)?)
            };
            let all = needs(run.days)?;
            if all <= left {
                left -= all;
            } else {
                let full = u64::try_from(left.checked_mul(run.days.into())? / all).ok()?;
                let first = needs(full + 1)?;
                push(from + full, 1, first - left, false);
                push(
                    from + full + 1,
                    run.days - full - 1,
                    all - first.max(left),
                    false,
                );
                left = 0;
            }
            from = from.checked_add(run.days)?;
        }
        Some(lacks)
    }
}
