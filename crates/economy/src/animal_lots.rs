//! Animals in the order in which they leave, each with where it stands and its condition (CK-881).
//!
//! The draw makes this list. An offer, a price, the test of a payment and the animals that leave all read it, so that no animal is priced
//! in the place of another.

use crate::herd_condition::{FULL, HerdTransfer, price_pm, worth_at};
use crate::{DataError, PlaceState, missing_data};

/// Where animals stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stand {
    /// At no building and in no job of the place: in the hold of a caravan, or only a number. No household can give these.
    Apart,
    /// In the job of this number.
    Job(u64),
    /// At the building of this index.
    Building(usize),
}

/// Animals of one species that stand together, or units of another good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnimalLot {
    /// Where they stand.
    pub from: Stand,
    /// Their condition, in millionths.
    pub points: u32,
    /// How many there are.
    pub heads: u64,
}

impl AnimalLot {
    /// Only a number: units of a good that is no animal, or animals of which nothing else is known. They count as healthy.
    #[must_use]
    pub const fn counted(heads: u64) -> Self {
        Self {
            from: Stand::Apart,
            points: FULL,
            heads,
        }
    }

    /// What one of them fetches, in thousandths of the price of a healthy animal.
    #[must_use]
    #[inline]
    pub fn pm(&self) -> u16 {
        price_pm(self.points)
    }

    /// Whether these stood in the same place and the same condition when the other was noted.
    #[must_use]
    #[inline]
    pub fn is_as(&self, other: &Self) -> bool {
        self.from == other.from && self.points == other.points
    }
}

/// How many animals there are.
#[must_use]
#[inline]
pub fn heads(lots: &[AnimalLot]) -> u128 {
    lots.iter().map(|lot| u128::from(lot.heads)).sum()
}

/// What they are worth, from the price of a healthy animal.
pub(crate) fn worth(lots: &[AnimalLot], price: u128) -> u128 {
    lots.iter().fold(0, |sum, lot| {
        let each = worth_at(price, lot.pm());
        sum.saturating_add(each.saturating_mul(lot.heads.into()))
    })
}

/// The first `most` heads, or all if there are fewer.
#[must_use]
#[inline]
pub fn first(mut lots: Vec<AnimalLot>, most: u128) -> Vec<AnimalLot> {
    take_first(&mut lots, most)
}

/// Takes the first `most` heads away, or as many as there are, and gives them back.
pub fn take_first(lots: &mut Vec<AnimalLot>, mut most: u128) -> Vec<AnimalLot> {
    let mut taken = Vec::new();
    lots.retain_mut(|lot| {
        let part = u64::try_from(most).unwrap_or(u64::MAX).min(lot.heads);
        if part > 0 {
            taken.push(AnimalLot {
                heads: part,
                ..*lot
            });
        }
        most -= u128::from(part);
        lot.heads -= part;
        lot.heads > 0
    });
    taken
}

/// Takes `gone` out of the lots where they stood, as far as there are so many.
pub fn remove(lots: &mut Vec<AnimalLot>, gone: &[AnimalLot]) {
    for gone in gone {
        if let Some(lot) = lots.iter_mut().find(|lot| lot.is_as(gone)) {
            lot.heads = lot.heads.saturating_sub(gone.heads);
        }
    }
    lots.retain(|lot| lot.heads > 0);
}

/// The first `own` animals of a species that a household's given-up jobs hold, those of the oldest job first. Any past what the jobs hold
/// are only a number.
pub fn of_given_up_jobs(
    place: &PlaceState,
    (pop, species): (usize, usize),
    own: u128,
) -> Vec<AnimalLot> {
    let held = place.trade.jobs.iter().filter_map(|job| {
        let heads = job.animals.get(species).copied().unwrap_or(0);
        (heads > 0 && job.given_up.is_some() && job.pop as usize == pop).then(|| AnimalLot {
            from: Stand::Job(job.number),
            points: job.conditions.points(species),
            heads,
        })
    });
    let mut lots = first(held.collect(), own);
    let missing = own - heads(&lots);
    if missing > 0 {
        let missing = u64::try_from(missing).unwrap_or(u64::MAX);
        lots.push(AnimalLot::counted(missing));
    }
    lots
}

/// Animals of one species on their way, in the order in which they left, those of each source still apart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arrivals(Vec<(Stand, HerdTransfer)>);

impl Arrivals {
    /// Animals that come from one source.
    #[must_use]
    pub fn of(from: Stand, animals: HerdTransfer) -> Self {
        let mut arrivals = Self::default();
        arrivals.push(from, animals);
        arrivals
    }

    /// Adds animals that stood at `from`, if there are any.
    pub fn push(&mut self, from: Stand, animals: HerdTransfer) {
        if animals.heads > 0 {
            self.0.push((from, animals));
        }
    }

    /// More animals leave after these.
    pub fn extend(&mut self, others: Self) {
        self.0.extend(others.0);
    }

    /// Whether no animal is left.
    #[must_use]
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// How many animals there are.
    ///
    /// # Errors
    /// Returns an error when the count overflows.
    pub fn heads(&self) -> Result<u64, DataError> {
        let sum = self
            .0
            .iter()
            .try_fold(0_u64, |sum, part| sum.checked_add(part.1.heads));
        sum.ok_or_else(|| missing_data("herds.transfer".into(), "animals on the way overflow"))
    }

    /// What they are, source by source.
    #[must_use]
    pub fn lots(&self) -> Vec<AnimalLot> {
        let lot = |&(from, animals): &(Stand, HerdTransfer)| AnimalLot {
            from,
            points: animals.condition(),
            heads: animals.heads,
        };
        self.0.iter().map(lot).collect()
    }

    /// The next `heads` of them, which go to one destination and are joined for it.
    ///
    /// # Errors
    /// Returns an error when there are not so many, or a sum overflows.
    pub fn take(&mut self, mut heads: u64) -> Result<HerdTransfer, DataError> {
        let mut taken = HerdTransfer::default();
        for (_, part) in &mut self.0 {
            if heads == 0 {
                break;
            }
            let here = part.split(part.heads.min(heads))?;
            heads -= here.heads;
            taken.join(here)?;
        }
        self.0.retain(|(_, part)| part.heads > 0);
        if heads > 0 {
            return Err(missing_data(
                "herds.transfer".into(),
                "fewer animals arrive than were sent",
            ));
        }
        Ok(taken)
    }

    /// All that are left, joined.
    ///
    /// # Errors
    /// Returns an error when a sum overflows.
    pub fn rest(&mut self) -> Result<HerdTransfer, DataError> {
        self.take(self.heads()?)
    }
}

#[cfg(test)]
#[path = "animal_lots_tests.rs"]
mod tests;
