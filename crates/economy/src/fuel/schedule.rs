//! In the year before the start the homes take of a day's wood what keeps them on schedule for their year of fuel, before the craft
//! workshops of their place take any (CK-760).

use ck_sim::Date;

use super::{
    fuel_holding, is_home_fuel,
    surplus::{Homes, Origin, SurplusDay, add_needs, days_to_cover, month_days, seasons_of},
};
use crate::{
    BuildingState, DataError, FarmlandQuality, LandCounts, PlaceState, PopState, Rules,
    fuel_credit, is_craft_workshop, missing_data, opening_output_for_records, production_season,
    supply::reserve::workshop_month,
};

/// What a place's homes and craft workshops share in the year before the start.
#[derive(Clone, Debug, Default)]
pub struct Schedule {
    /// For each good, whether it is a home fuel that a craft workshop of the place uses in a recipe.
    used: Vec<bool>,
    /// For each level that makes a home fuel in a season: the season, and the heat of its yearly output in thousandths of a load.
    credits: Vec<(Vec<u16>, u128)>,
}

/// Where a day lies in the season of a good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SeasonDay {
    /// The day the season last opened.
    pub(super) opened: Date,
    /// Days from then to the day before this one.
    pub(super) gone: u64,
    /// The part of the season's output that is due after this day, as a fraction.
    pub(super) due: (u128, u128),
}

fn fail(problem: &str) -> DataError {
    missing_data("fuel.schedule".into(), problem)
}

/// Where `date` lies in `season`. None outside the season, or if it never closes.
pub(super) fn season_day(season: &[u16], date: Date) -> Result<Option<SeasonDay>, DataError> {
    if season.len() != 12 || !(1..=12).contains(&date.month) || date.day == 0 {
        return Err(fail("invalid season or date"));
    }
    let share = |month: u8| u128::from(season[usize::from(month) - 1]);
    if share(date.month) == 0 || (1..=12).all(|month| share(month) > 0) {
        return Ok(None);
    }
    let days = u128::from(month_days(date.year, date.month)?);
    let mut gone = u64::from(date.day) - 1;
    let mut opened = Date { day: 1, ..date };
    let mut whole = share(date.month);
    loop {
        let (year, month) = match opened.month {
            1 => (opened.year.saturating_sub(1), 12),
            month => (opened.year, month - 1),
        };
        if share(month) == 0 {
            break;
        }
        whole += share(month);
        gone += month_days(year, month)?;
        (opened.year, opened.month) = (year, month);
    }
    let mut later = 0;
    let mut month = date.month % 12 + 1;
    while share(month) > 0 {
        later += share(month);
        month = month % 12 + 1;
    }
    let left = days
        .checked_sub(u128::from(date.day))
        .ok_or_else(|| fail("invalid date"))?;
    let due = (
        share(date.month) * left + later * days,
        (whole + later) * days,
    );
    Ok(Some(SeasonDay { opened, gone, due }))
}

/// What a home may still lack after a day's lot: its `year` × (`other` + (`all` − `other`) × `due`) ÷ `all`, rounded down, where `all`
/// is the year of all the homes and `other` the fuel of other seasons.
fn bound(year: u128, all: u128, other: u128, due: (u128, u128)) -> Result<u128, DataError> {
    let other = other.min(all);
    let part = other
        .checked_mul(due.1)
        .zip((all - other).checked_mul(due.0));
    part.and_then(|(other, coming)| other.checked_add(coming))
        .and_then(|part| part.checked_mul(year))
        .zip(all.checked_mul(due.1))
        .and_then(|(part, whole)| part.checked_div(whole))
        .ok_or_else(|| fail("bound overflow"))
}

/// What each home needs over the `days` from the day of `from`, in thousandths of a load.
fn needs(
    rules: &Rules,
    pops: &[PopState],
    from: &SurplusDay<'_>,
    days: u64,
) -> Result<Vec<u128>, DataError> {
    let mut needs = vec![0; pops.len()];
    for run in crate::fuel::surplus::runs_of(from, days)? {
        add_needs(rules, pops, run, &mut needs)?;
    }
    Ok(needs)
}

impl Schedule {
    /// The schedule of a place whose start is in the month `start`. Nobody moves and no level changes in the year before.
    ///
    /// # Errors
    /// Returns an error for invalid rules, levels or ground.
    pub fn new(
        rules: &Rules,
        place: &PlaceState,
        land: &LandCounts,
        start: (u16, u8),
    ) -> Result<Self, DataError> {
        let prices = rules
            .goods
            .iter()
            .map(|good| good.base_price)
            .collect::<Vec<_>>();
        let empty = vec![0; rules.goods.len()];
        let mut used = vec![false; rules.goods.len()];
        for building in &place.buildings {
            if building.abandoned || !is_craft_workshop(&building.kind) {
                continue;
            }
            let month = workshop_month(rules, building, place.supply_year, &prices, &empty)?;
            for (good, used) in used.iter_mut().enumerate() {
                *used |= is_home_fuel(&rules.goods[good]) && month.room(good)? > 0;
            }
        }
        let mut credits = Vec::new();
        if used.contains(&true) {
            let quality = FarmlandQuality::of(land)?;
            for building in place
                .buildings
                .iter()
                .filter(|building| !building.abandoned)
            {
                for made in level_fuels(rules, building, &quality, start)? {
                    let heat = fuel_credit(rules, &vec![(made.good, made.units)]);
                    credits.push((made.season.to_vec(), heat));
                }
            }
        }
        Ok(Self { used, credits })
    }

    /// Where the day lies in the season of `good`, if the homes take their part of such a lot before the workshops.
    fn place_in_season<'a>(
        &self,
        rules: &'a Rules,
        day: &SurplusDay<'_>,
        building: &BuildingState,
        good: usize,
    ) -> Result<Option<(&'a [u16], SeasonDay)>, DataError> {
        if day.origin != Origin::Raw || !self.used.get(good).copied().unwrap_or(false) {
            return Ok(None);
        }
        let Some(season) = seasons_of(rules, building, good)?
            .into_iter()
            .flatten()
            .next()
        else {
            return Ok(None);
        };
        Ok(season_day(season, day.date)?.map(|place| (season, place)))
    }

    /// Whether a lot of `good` that `building` cut on this day goes by the schedule, even if that gives the homes nothing.
    ///
    /// # Errors
    /// Returns an error when the season of the good cannot be worked out.
    pub fn applies(
        &self,
        rules: &Rules,
        day: &SurplusDay<'_>,
        building: &BuildingState,
        good: usize,
    ) -> Result<bool, DataError> {
        Ok(self.place_in_season(rules, day, building, good)?.is_some())
    }

    /// How many of a lot of `good`, which `building` cut or dug and cannot keep, each home takes before the workshops of its place: by
    /// the rounds of `day`, up to what brings the home back on schedule.
    ///
    /// # Errors
    /// Returns an error for stock that does not fit the goods, an unknown season or an overflow.
    pub fn shares(
        &self,
        rules: &Rules,
        day: &SurplusDay<'_>,
        building: &BuildingState,
        homes: Homes<'_>,
        (good, units): (usize, u64),
    ) -> Result<Vec<u64>, DataError> {
        let nothing = vec![0; homes.pops.len()];
        let Some((season, place_in_season)) = self.place_in_season(rules, day, building, good)?
        else {
            return Ok(nothing);
        };
        let span = days_to_cover(rules, building, good, day.origin, day.date)?;
        let opening = SurplusDay {
            date: place_in_season.opened,
            ..*day
        };
        let years = needs(rules, homes.pops, &opening, place_in_season.gone + span)?;
        let all = years.iter().sum::<u128>();
        if all == 0 {
            return Ok(nothing);
        }
        let other = self.other_fuel(season);
        let supply = rules.goods[good].category_supplied("fuel", 1);
        let mut allowance = needs(rules, homes.pops, day, span)?
            .into_iter()
            .zip(years)
            .zip(&homes.stocks)
            .map(|((need, year), stock)| {
                let lacks = need.saturating_sub(fuel_holding(rules, stock, 0)?);
                let above = lacks.saturating_sub(bound(year, all, other, place_in_season.due)?);
                Ok(u64::try_from(above.div_ceil(supply)).unwrap_or(u64::MAX))
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        crate::fuel::surplus::surplus_shares(
            day,
            rules,
            building,
            homes,
            (good, units),
            Some(&mut allowance),
        )
    }

    /// The yearly heat of the place's levels whose season has no month in common with `season`.
    fn other_fuel(&self, season: &[u16]) -> u128 {
        self.credits
            .iter()
            .filter(|(other, _)| {
                other
                    .iter()
                    .zip(season)
                    .all(|(other, share)| *other == 0 || *share == 0)
            })
            .map(|(_, heat)| heat)
            .sum()
    }
}

/// A home fuel that one level makes in a season: the units of its yearly output, as the start credits the level.
pub(super) struct LevelFuel<'a> {
    pub(super) good: usize,
    pub(super) season: &'a [u16],
    pub(super) units: u128,
}

/// Every home fuel that each level of `building` makes in a season.
pub(super) fn level_fuels<'a>(
    rules: &'a Rules,
    building: &BuildingState,
    quality: &FarmlandQuality,
    start: (u16, u8),
) -> Result<Vec<LevelFuel<'a>>, DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|definition| definition.id == building.kind)
        .ok_or_else(|| fail("unknown building"))?;
    let by_method = definition
        .methods
        .iter()
        .map(|method| {
            rules
                .goods
                .iter()
                .enumerate()
                .filter(|(_, good)| {
                    is_home_fuel(good) && method.annual_output.contains_key(&good.id)
                })
                .filter_map(|(index, good)| {
                    let season = rules.seasons.get(production_season(method, &good.id))?;
                    Some((index, good, season.as_slice()))
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let mut fuels = Vec::new();
    for record in &building.level_records {
        let made = by_method
            .get(record.method as usize)
            .ok_or_else(|| fail("unknown method"))?;
        if made.is_empty() {
            continue;
        }
        let one = std::slice::from_ref(record);
        let output = opening_output_for_records(rules, definition, one, None, start, quality)?;
        for &(index, good, season) in made {
            let units = u128::from(output.get(&good.id).copied().unwrap_or(0));
            fuels.push(LevelFuel {
                good: index,
                season,
                units,
            });
        }
    }
    Ok(fuels)
}

#[cfg(test)]
#[path = "schedule/tests.rs"]
mod tests;
