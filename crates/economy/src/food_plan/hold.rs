//! What lots of unmilled grain give by day, and how much of them a home has to keep for its last resort (CK-894).
//!
//! A lot loses whole units as its losses add up, at noon before the meals of the day, exactly as the stock itself does. The days are not
//! gone through one by one: a lot is followed from one opening or lost unit to the next.

use crate::spoilage;
pub(crate) use crate::state_records::food::Hold;
pub(crate) use crate::state_records::food::Lack;
pub(crate) use crate::state_records::food::Lot;
pub(crate) use crate::state_records::food::Wear;

/// All the kcal of these lacks.
pub(crate) fn sum(lacks: &[Lack]) -> Option<u128> {
    lacks
        .iter()
        .try_fold(0_u128, |sum, lack| sum.checked_add(lack.kcal))
}

/// Food that lies and loses.
#[derive(Clone, Copy, Debug)]
struct Stock {
    units: u64,
    wear: Wear,
}

impl Stock {
    /// Whether no noon takes anything of it.
    const fn is_still(&self) -> bool {
        self.units == 0 || (self.wear.rate == 0 && self.wear.lost < spoilage::SCALE)
    }

    /// Lets so many noons pass over it.
    fn wait(&mut self, mut noons: u64) -> Option<()> {
        let Wear { lost, rate, beside } = &mut self.wear;
        while noons > 0 && self.units > 0 {
            let lies = self.units.checked_add(*beside)?;
            let daily = u128::from(lies).checked_mul((*rate).into())?;
            if daily == 0 && *lost < spoilage::SCALE {
                break;
            }
            // The noons on which the losses only add up. The next one takes a whole unit or more.
            let quiet = spoilage::SCALE
                .saturating_sub(*lost)
                .saturating_sub(1)
                .checked_div(daily)
                .unwrap_or(0);
            let quiet = u64::try_from(quiet).unwrap_or(u64::MAX).min(noons);
            *lost = lost.checked_add(daily.checked_mul(quiet.into())?)?;
            noons -= quiet;
            if noons > 0 {
                let (gone, rest) = spoilage::daily_loss(lies, *lost, *rate)?;
                self.units = self.units.saturating_sub(gone);
                *lost = rest;
                noons -= 1;
            }
        }
        Some(())
    }

    /// Takes units out, and gives the part of the losses that they take along.
    fn take(&mut self, units: u64) -> Option<u128> {
        let lies = self.units.checked_add(self.wear.beside)?;
        let gone = spoilage::moved_remainder(lies, self.wear.lost, units)?;
        self.wear.lost -= gone;
        self.units -= units;
        Some(gone)
    }
}

/// A lot as it is eaten: its whole units, and what is left of those that have been opened, in kcal.
struct Shelf {
    value: u64,
    whole: Stock,
    open: Stock,
    /// The noons that have passed, the one of today counted as the first.
    noons: u64,
}

impl Shelf {
    /// Lets the noons pass up to the meals of a day.
    fn until(&mut self, day: u64) -> Option<()> {
        let passed = day.checked_add(1)?;
        let noons = passed.checked_sub(self.noons)?;
        if noons == 0 {
            return Some(());
        }
        self.whole.wait(noons)?;
        self.open.wait(noons)?;
        self.noons = passed;
        Some(())
    }

    /// Eats so many kcal as far as they go. Units are opened for what is not open yet, and what is left of them stays open with its age.
    fn eat(&mut self, wanted: u128) -> Option<u128> {
        let lacks = wanted.saturating_sub(self.open.units.into());
        let units = lacks
            .div_ceil(self.value.into())
            .min(self.whole.units.into());
        let units = u64::try_from(units).ok()?;
        if units > 0 {
            let age = self.whole.take(units)?.checked_mul(self.value.into())?;
            let open = &mut self.open;
            open.units = units.checked_mul(self.value)?.checked_add(open.units)?;
            let most = (u128::from(open.units) + 1).checked_mul(spoilage::SCALE)?;
            open.wear.lost = open.wear.lost.checked_add(age)?.min(most);
        }
        let given = wanted.min(self.open.units.into());
        self.open.take(u64::try_from(given).ok()?)?;
        Some(given)
    }
}

/// What units of a lot give.
pub(crate) struct Fed {
    /// What is still lacking then, the earliest first.
    pub(crate) lacks: Vec<Lack>,
}

/// What it gives to the lacks, the earliest first, if it loses as much as it can. Each unit is opened on the day on which it is needed,
/// and what is left of it goes to the next days.
pub(crate) fn feed(lot: &Lot, lacks: &[Lack]) -> Option<Fed> {
    let mut wear = lot.wear;
    if lot.first {
        let lies = u128::from(lot.units) + u128::from(wear.beside);
        let most = (lies + 1).checked_mul(spoilage::SCALE)?;
        wear.lost = wear.lost.checked_add(spoilage::SCALE - 1)?.min(most);
    }
    feed_with(lot, wear, lacks)
}

/// The same if it loses as little as it can.
fn feed_at_best(lot: &Lot, lacks: &[Lack]) -> Option<Fed> {
    feed_with(lot, lot.least, lacks)
}

fn feed_with(lot: &Lot, wear: Wear, lacks: &[Lack]) -> Option<Fed> {
    let mut stand = Shelf {
        value: lot.value,
        whole: Stock {
            units: lot.units,
            wear,
        },
        open: Stock {
            units: 0,
            wear: Wear {
                rate: lot.open_rate,
                ..Wear::default()
            },
        },
        noons: lot.from + u64::from(!lot.early),
    };
    let mut left = Vec::new();
    let mut rows = lacks.iter();
    for lack in rows.by_ref() {
        // The days before the lot is there.
        let [before, lack] = lack.split(lot.from.saturating_sub(lack.from))?;
        left.extend(before);
        let Some(lack) = lack else { continue };
        let mut done = 0_u64;
        while done < lack.days {
            let mut had = lack.by(done)?;
            stand.until(lack.from + done)?;
            let next = if stand.open.is_still() {
                // The first day by which more is lacking than what is open gives.
                let more = had.checked_add(stand.open.units.into())?.checked_add(1)?;
                let next = more.checked_mul(lack.days.into())?.div_ceil(lack.kcal);
                let next = u64::try_from(next).unwrap_or(u64::MAX).min(lack.days);
                // The days before it are eaten before anything fresh is opened.
                had += stand.eat(lack.by(next - 1)? - had)?;
                next
            } else {
                // What is open loses every noon.
                done + 1
            };
            stand.until(lack.from + next - 1)?;
            let wanted = lack.by(next)? - had;
            let given = stand.eat(wanted)?;
            if given < wanted {
                left.push(Lack {
                    from: lack.from + next - 1,
                    days: 1,
                    kcal: wanted - given,
                    ..lack
                });
                left.extend(lack.split(next)?[1]);
                left.extend(rows);
                return Some(Fed { lacks: left });
            }
            done = next;
        }
    }
    Some(Fed { lacks: left })
}

/// The fewest of its units that are sure to give the lacks as much as all of them may, and what is lacking then. Where no number of them
/// is sure to, it is all.
fn keep(lot: &Lot, lacks: &[Lack]) -> Option<(u64, Fed)> {
    let all = sum(lacks)?;
    let least = sum(&feed_at_best(lot, lacks)?.lacks)?;
    let value = u128::from(lot.value);
    let mut short = all - least;
    let mut kept = 0_u64;
    // What is added for the losses loses a little itself. It is never too much, so the first number that is enough is the fewest.
    while short > 0 {
        let more = u64::try_from(short.div_ceil(value)).unwrap_or(u64::MAX);
        kept = kept.saturating_add(more);
        if kept >= lot.units {
            return Some((lot.units, feed(lot, lacks)?));
        }
        let fed = feed(&lot.left(kept)?, lacks)?;
        short = sum(&fed.lacks)?.saturating_sub(least);
        if short == 0 {
            return Some((kept, fed));
        }
    }
    Some((0, feed(&lot.left(0)?, lacks)?))
}

/// The order in which lots are eaten: the one that loses fastest first, and of equal ones the first in the list.
fn by_loss(lots: &[Lot]) -> Vec<&Lot> {
    let mut order: Vec<&Lot> = lots
        .iter()
        .filter(|lot| lot.units > 0 && lot.value > 0)
        .collect();
    order.sort_by_key(|lot| std::cmp::Reverse(lot.least.rate));
    order
}

/// The whole units that a home keeps of each of its `lots` for what it lacks.
pub(crate) fn hold(lots: &[Lot], mut lacks: Vec<Lack>) -> Option<Hold> {
    let mut order: Vec<_> = lots.iter().enumerate().collect();
    order.sort_by_key(|(_, lot)| std::cmp::Reverse(lot.least.rate));
    let mut units = vec![0; lots.len()];
    for (at, lot) in order {
        if lacks.is_empty() {
            break;
        }
        if lot.units == 0 || lot.value == 0 {
            continue;
        }
        let (kept, fed) = keep(lot, &lacks)?;
        units[at] = kept;
        lacks = fed.lacks;
    }
    Some(Hold { units, lacks })
}

/// What the lots leave lacking when all of each can be eaten.
pub(crate) fn eat(lots: &[Lot], mut lacks: Vec<Lack>) -> Option<Vec<Lack>> {
    for lot in by_loss(lots) {
        if lacks.is_empty() {
            break;
        }
        lacks = feed(lot, &lacks)?.lacks;
    }
    Some(lacks)
}

/// The same if the lots lose as little as they can.
pub(crate) fn eat_at_best(lots: &[Lot], mut lacks: Vec<Lack>) -> Option<Vec<Lack>> {
    for lot in by_loss(lots) {
        if lacks.is_empty() {
            break;
        }
        lacks = feed_at_best(lot, &lacks)?.lacks;
    }
    Some(lacks)
}

/// The part of the lacks that falls on the first `days` days.
pub(crate) fn first_days(lacks: &[Lack], days: u64) -> Option<Vec<Lack>> {
    let mut first = Vec::with_capacity(lacks.len());
    for lack in lacks {
        first.extend(
            lack.split(days.saturating_sub(lack.from))?
                .into_iter()
                .next()?,
        );
    }
    Some(first)
}

/// The meals that these lacks leave out, at most the whole burn of a day.
pub(crate) fn meals(lacks: Vec<Lack>, burn: u64) -> Option<Vec<Lack>> {
    let meals = lacks.into_iter().filter(|lack| !lack.pays).map(|lack| {
        let all = u128::from(burn).checked_mul(lack.days.into())?;
        Some(Lack {
            kcal: lack.kcal.min(all),
            ..lack
        })
    });
    meals.collect()
}

/// What these missing meals lack to half of what the home burns.
pub(crate) fn to_half(meals: &[Lack], burn: u64) -> Option<Vec<Lack>> {
    let mut lacks = Vec::with_capacity(meals.len());
    for lack in meals {
        // The other half of the burn may be missing.
        let spared = u128::from(burn - burn / 2).checked_mul(lack.days.into())?;
        let kcal = lack.kcal.saturating_sub(spared);
        if kcal > 0 {
            lacks.push(Lack { kcal, ..*lack });
        }
    }
    Some(lacks)
}

#[cfg(test)]
#[path = "hold_tests.rs"]
mod tests;
