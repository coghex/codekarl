//! Ore, clay and stone dug by the day, only to order, by the buildings that work the land (CK-680).
//!
//! Worker-days are counted in whole millionths throughout.

use ck_sim::exact_ratio::ExactRatio;

use crate::{
    Canonical, CanonicalError, DataError, LandCounts, PlaceState, Reader, Rules, missing_data,
};

#[cfg(test)]
mod tests;

const DAY: u64 = 1_000_000;

/// A good dug by the day, with the figures its method gives for it. Rules hold them in the order of goods.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DugGood {
    /// Index of the good.
    pub good: usize,
    /// The ground it is dug from, a key of [`LandCounts::material_pm`].
    pub material: String,
    /// Units one worker digs in a day.
    pub rate: u64,
    /// Units one level of the method would make in a year.
    pub annual_output: u64,
    /// Cells of ground that level would use.
    pub cells_per_level: u32,
}

/// What a building may still dig, and the days it owes for what it dug.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Digging {
    /// Worker-days it may spend on digging.
    pub allowance: u64,
    /// Producers' worker-days of this morning.
    pub morning: u64,
    /// Worker-days dug that no morning has taken off its work yet.
    pub owed: u64,
}

/// Units of one good dug from a place's own ground in one year.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DugGround {
    /// The year of the count.
    pub year: u16,
    /// Units dug in it.
    pub units: u64,
}

/// The goods dug by the day, as the methods that name them give their figures, in the order of goods.
///
/// # Errors
/// Refuses a named good without output or season, a method without exactly one job with places or without cells, a rate that is not a
/// whole number above zero, and a good named twice.
pub(crate) fn dug_goods(rules: &Rules, file: &str) -> Result<Vec<DugGood>, DataError> {
    let mut all = Vec::<DugGood>::new();
    for building in &rules.buildings {
        for method in &building.methods {
            let Some(id) = &method.dug_by_the_day else {
                continue;
            };
            let refuse = |problem: &str| DataError {
                file: file.to_owned(),
                entry: format!(
                    "buildings.{}.methods.{}.dug_by_the_day",
                    building.id, method.id
                ),
                problem: problem.to_owned(),
            };
            let good = rules
                .goods
                .iter()
                .position(|item| &item.id == id)
                .ok_or_else(|| refuse("must name a known good"))?;
            let annual_output = method.annual_output.get(id).copied().unwrap_or(0);
            if annual_output == 0 || !rules.seasons.contains_key(id) {
                return Err(refuse(
                    "must name a good of its annual output with a season",
                ));
            }
            let [job] = method.jobs.as_slice() else {
                return Err(refuse("needs a method with one job"));
            };
            let year = u64::from(job.places) * 365;
            if year == 0 || annual_output % year != 0 {
                return Err(refuse("needs a whole number of units a worker-day"));
            }
            let cells_per_level = method.cells_per_level.unwrap_or(0);
            if cells_per_level == 0 {
                return Err(refuse("needs a method with cells per level"));
            }
            if all.iter().any(|dug| dug.good == good) {
                return Err(refuse("is named by another method"));
            }
            all.push(DugGood {
                good,
                material: method.resource.clone(),
                rate: annual_output / year,
                annual_output,
                cells_per_level,
            });
        }
    }
    all.sort_by_key(|dug| dug.good);
    Ok(all)
}

impl Digging {
    /// Begins a real morning: on the first of a month less than a whole day carries over, then the allowance grows by its share.
    pub fn start_morning(&mut self, morning: u64, limit_pm: u64, first_of_month: bool) {
        if first_of_month {
            self.allowance = self.allowance.min(DAY - 1);
        }
        let share = u128::from(morning) * u128::from(limit_pm) / 1000;
        self.allowance = self
            .allowance
            .saturating_add(u64::try_from(share).unwrap_or(u64::MAX));
        self.morning = morning;
    }

    /// Takes the days owed, in whole millionths, from what the `producers`' pools have left after repairs, each giving the same share.
    /// What they cannot give stays owed. Returns whether anything was taken.
    #[must_use]
    pub fn repay(&mut self, producers: &[usize], left: &mut [ExactRatio]) -> bool {
        let day = ExactRatio::from(u128::from(DAY));
        let total = producers
            .iter()
            .map(|&pool| &left[pool])
            .sum::<ExactRatio>();
        let whole = (&total * &day).floor().to_integer();
        let taken = u64::try_from(whole).unwrap_or(u64::MAX).min(self.owed);
        if taken == 0 {
            return false;
        }
        let kept = ExactRatio::from(1) - ExactRatio::from(u128::from(taken)) / (total * day);
        for &pool in producers {
            left[pool] = &left[pool] * &kept;
        }
        self.owed -= taken;
        true
    }
}

impl DugGround {
    /// Units dug in `year`; the count of another year reads as nothing.
    pub(crate) fn used(self, year: u16) -> u64 {
        if self.year == year { self.units } else { 0 }
    }
}

/// Units of the dug good at `index` of the rules' list that were dug at a place in `year`.
#[must_use]
pub fn dug_in_year(ground: &[DugGround], index: usize, year: u16) -> u64 {
    ground.get(index).map_or(0, |count| count.used(year))
}

/// Adds units dug in `year` to a place's count, which is empty until something is dug there.
///
/// # Errors
/// Returns an error when the units overflow.
pub fn add_dug(
    rules: &Rules,
    ground: &mut Vec<DugGround>,
    index: usize,
    year: u16,
    units: u64,
) -> Result<(), DataError> {
    ground.resize(rules.dug_goods.len(), DugGround::default());
    let total = ground[index]
        .used(year)
        .checked_add(units)
        .ok_or_else(|| missing_data("digging.ground".into(), "units overflow"))?;
    ground[index] = DugGround { year, units: total };
    Ok(())
}

/// Worker-days that `units` of one good cost one building in one day, rounded up. A further pick costs the difference.
///
/// # Errors
/// Returns an error when the days overflow.
pub fn charge(units: u64, rate: u64) -> Result<u64, DataError> {
    let days = (u128::from(units) * u128::from(DAY)).div_ceil(u128::from(rate));
    u64::try_from(days).map_err(|_| missing_data("digging.charge".into(), "days overflow"))
}

/// The most units one pick may be: what is asked, what the ground still allows, and what fits both in the allowance and in the days
/// still open, after `dug_today` units of the good by the same building.
///
/// # Errors
/// Returns an error when the days overflow.
pub fn most_units(
    rate: u64,
    dug_today: u64,
    asked: u64,
    ground_left: u64,
    allowance: u64,
    days_left: u64,
) -> Result<u64, DataError> {
    let paid = u128::from(charge(dug_today, rate)?) + u128::from(allowance.min(days_left));
    let total = paid * u128::from(rate) / u128::from(DAY);
    let further = u64::try_from(total)
        .unwrap_or(u64::MAX)
        .saturating_sub(dug_today);
    Ok(asked.min(ground_left).min(further))
}

/// Units of a good a place may dig from its own ground in one year.
#[must_use]
pub fn ground_limit(dug: &DugGood, land: &LandCounts) -> u64 {
    let ground = land.material_pm.get(&dug.material).copied().unwrap_or(0);
    let units = u128::from(dug.annual_output) * u128::from(ground)
        / (u128::from(dug.cells_per_level) * 1000);
    u64::try_from(units).unwrap_or(u64::MAX)
}

/// Whether a dug good's season is open in `month`, 1 to 12.
#[must_use]
pub fn month_open(rules: &Rules, good: usize, month: u8) -> bool {
    rules
        .seasons
        .get(&rules.goods[good].id)
        .and_then(|months| months.get(usize::from(month).checked_sub(1)?))
        .is_some_and(|share| *share > 0)
}

/// Whether two buildings of a place have the same owners in the same shares. Buildings nobody owns have none in common.
///
/// # Errors
/// Returns an error when the owners of a building cannot be read.
pub fn same_owners(place: &PlaceState, a: usize, b: usize) -> Result<bool, DataError> {
    let (a, _) = crate::owner_shares_readonly(place, a)?;
    let (b, _) = crate::owner_shares_readonly(place, b)?;
    let sum = |shares: &[u64]| shares.iter().copied().map(u128::from).sum::<u128>();
    let (all_a, all_b) = (sum(&a), sum(&b));
    Ok(all_a > 0
        && all_b > 0
        && a.iter()
            .zip(&b)
            .all(|(&a, &b)| u128::from(a) * all_b == u128::from(b) * all_a))
}

impl Canonical for Digging {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.allowance.encode(out)?;
        self.morning.encode(out)?;
        self.owed.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            allowance: u64::decode(input)?,
            morning: u64::decode(input)?,
            owed: u64::decode(input)?,
        })
    }
}

impl Canonical for DugGround {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.year.encode(out)?;
        self.units.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            year: u16::decode(input)?,
            units: u64::decode(input)?,
        })
    }
}
