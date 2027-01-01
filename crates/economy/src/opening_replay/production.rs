//! Exact output accrual and daily recipe work by building and method.

use super::{
    add, calendar, error,
    herd::{HerdMethod, HerdState, work_budgets},
};
use crate::{
    BuildingState, BuildingType, DataError, Date, LandCounts, LevelRecord, Method, PlaceState,
    PlaceWaters, Rules,
    common_grazing::Year,
    manure::{self, Drying},
    stored_feed::{Eater, Home},
};
use ck_sim::exact_ratio::ExactRatio;

/// What the levels of one place make, day by day.
pub struct Production {
    /// The part of a unit that each method has begun of each good, by building.
    pub carry: Vec<Vec<Vec<ExactRatio>>>,
    pub(super) work: Vec<Vec<ExactRatio>>,
    /// The share of its work that digging leaves each building today (CK-681).
    pub(super) work_left: Vec<ExactRatio>,
    pub(super) herds: Vec<HerdState>,
    /// What each building's herds may find on common ground, by month (CK-880).
    common: Year,
    /// What each building's herds have out of the stores today, by species in days of one head (CK-887).
    stored: Vec<Vec<(usize, ExactRatio)>>,
    /// Manure drying at each building, handed over to play at the end (CK-739).
    drying: Vec<Drying>,
    /// What each building's herds give in a year where digging takes no work; staffing and levels stand all year.
    undug_manure: Vec<Option<u64>>,
    first_day: Date,
    waters: PlaceWaters,
}

impl Production {
    /// The levels of a place before its year.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn new(rules: &Rules, place: &PlaceState, first_day: Date) -> Result<Self, DataError> {
        if place.waters.oily_share_pm > 1000 || !(50..=2000).contains(&place.waters.abundance_pm) {
            return Err(error(&format!(
                "place {}: invalid water conditions",
                place.id
            )));
        }
        Ok(Self {
            carry: place
                .buildings
                .iter()
                .map(|b| vec![vec![ExactRatio::ZERO; rules.goods.len()]; b.method_levels.len()])
                .collect(),
            work: place
                .buildings
                .iter()
                .map(|b| vec![ExactRatio::ZERO; b.method_levels.len()])
                .collect(),
            work_left: vec![ExactRatio::ONE; place.buildings.len()],
            herds: place
                .buildings
                .iter()
                .map(|b| HerdState::new(rules, b, first_day))
                .collect::<Result<_, _>>()?,
            common: Year::new(),
            stored: vec![Vec::new(); place.buildings.len()],
            drying: vec![Drying::default(); place.buildings.len()],
            undug_manure: vec![None; place.buildings.len()],
            first_day,
            waters: place.waters.clone(),
        })
    }

    /// Let the herds graze their part of the common ground.
    pub(super) fn graze_common(&mut self, year: &Year) {
        self.common.clone_from(year);
    }

    /// The herds that today's grass does not feed.
    pub(super) fn hungry(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        month: u8,
    ) -> Result<Vec<Eater>, DataError> {
        let mut eaters = Vec::new();
        for (index, (building, herd)) in place.buildings.iter().zip(&mut self.herds).enumerate() {
            if building.abandoned {
                continue;
            }
            let common = common_of(&self.common, month, index);
            for (species, heads, grazed) in herd.hungry(rules, building, common, month)? {
                eaters.push(Eater {
                    home: Home::Building(index),
                    species,
                    heads,
                    grazed,
                });
            }
        }
        Ok(eaters)
    }

    /// Let the herds eat this out of the stores today.
    pub(super) fn serve(&mut self, meals: Vec<(Home, usize, ExactRatio)>) {
        for (home, species, days) in meals {
            if let Home::Building(index) = home {
                self.stored[index].push((species, days));
            }
        }
    }

    pub(super) fn advance_month(&mut self, rules: &Rules, day: Date) -> Result<(), DataError> {
        if day.day == 1 && day != self.first_day {
            let month = if day.month == 1 { 12 } else { day.month - 1 };
            for herd in &mut self.herds {
                herd.close_month(rules, month)?;
            }
        }
        Ok(())
    }

    /// What one building makes in a day, by good.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn day(
        &mut self,
        rules: &Rules,
        building: &BuildingState,
        land: &LandCounts,
        index: usize,
        date: Date,
    ) -> Result<Vec<u64>, DataError> {
        let mut output = self.day_without_manure(rules, building, land, index, date)?;
        if let Some(good) = manure::good(rules) {
            let yearly = self.yearly_manure(rules, building, index)?;
            let gathered = manure::day_parts(yearly, calendar::year_days(date.year))?;
            add(&mut output[good], self.drying[index].advance(gathered)?)?;
        }
        Ok(output)
    }

    /// The year's manure at the care that today's work gives, in thousandths of a bundle.
    fn yearly_manure(
        &mut self,
        rules: &Rules,
        building: &BuildingState,
        index: usize,
    ) -> Result<u64, DataError> {
        if !manure::may_gather(rules, building) {
            return Ok(0);
        }
        let share = &self.work_left[index];
        let dug = *share != ExactRatio::ONE;
        if !dug && let Some(yearly) = self.undug_manure[index] {
            return Ok(yearly);
        }
        let def = rules
            .buildings
            .iter()
            .find(|def| def.id == building.kind)
            .ok_or_else(|| error("unknown building definition"))?;
        let pools = crate::building_job_pools(def, building)?;
        let away = vec![0; building.employment.len()];
        let staffed = crate::pool_staffing(&pools, &building.employment, &away, 1)?
            .into_iter()
            .map(|days| ExactRatio::from(days) * share)
            .collect::<Vec<_>>();
        let manager_pm = crate::manager_factor(def, building, &away, 1)?;
        // The animals that are left by now, where hunger took some.
        let heads = self.herds[index].heads();
        let fewer = heads
            .iter()
            .enumerate()
            .any(|(species, heads)| building.herds.get(species).copied().unwrap_or(0) != *heads)
            .then(|| BuildingState {
                herds: heads.to_vec(),
                ..building.clone()
            });
        let building = fewer.as_ref().unwrap_or(building);
        let yearly = manure::yearly_milli(rules, def, building, &pools, &staffed, 1, manager_pm)?;
        if !dug {
            self.undug_manure[index] = Some(yearly);
        }
        Ok(yearly)
    }

    /// The manure still drying goes on drying in play, and the herds go on as the year left them (CK-886). The opening's counts
    /// stand. A herd of which the year left none begins healthy, and the lines returned name it.
    pub(super) fn hand_over(self, rules: &Rules, place: &mut PlaceState) -> Vec<String> {
        let mut starved = Vec::new();
        let buildings = place.buildings.iter_mut().enumerate();
        for ((index, building), (drying, herd)) in
            buildings.zip(self.drying.into_iter().zip(self.herds))
        {
            building.recipe_state.drying = drying;
            for (species, &heads) in building.herds.iter().enumerate() {
                if heads == 0 {
                    continue;
                }
                if herd.heads()[species] == 0 {
                    starved.push(format!(
                        "{}: the {} of {} {index} starved in the year before; they begin healthy",
                        place.id, rules.herd_species[species].animal, building.kind
                    ));
                    building.recipe_state.conditions.begin(species);
                    continue;
                }
                let mut condition = herd.conditions.of(species);
                condition.starved = 0;
                // Their last day was the one before the start, whatever its hour.
                condition.new_here = true;
                building.recipe_state.conditions.set(species, condition);
            }
        }
        starved
    }

    fn day_without_manure(
        &mut self,
        rules: &Rules,
        building: &BuildingState,
        land: &LandCounts,
        index: usize,
        date: Date,
    ) -> Result<Vec<u64>, DataError> {
        let mut output = vec![0; rules.goods.len()];
        self.work[index].fill(ExactRatio::ZERO);
        if building.abandoned {
            return Ok(output);
        }
        self.herds[index].begin_day(rules, date);
        let common = common_of(&self.common, date.month, index);
        let stored = std::mem::take(&mut self.stored[index]);
        if self.herds[index].feed(rules, building, common, &stored, date)? {
            self.undug_manure[index] = None;
        }
        if building.level_records.is_empty() {
            return Ok(output);
        }
        let def = rules
            .buildings
            .iter()
            .find(|def| def.id == building.kind)
            .ok_or_else(|| error("unknown building definition"))?;
        let working = crate::working_method_levels(building)?;
        let pools = crate::building_job_pools(def, building)?;
        let away = vec![0; building.employment.len()];
        let staffed = crate::pool_staffing(&pools, &building.employment, &away, 1)?;
        let manager_pm = crate::manager_factor(def, building, &away, 1)?;
        let manager = ratio(manager_pm, 1000);
        self.work[index] = work_budgets(def, building, &pools, &staffed, manager_pm)?;
        let share = &self.work_left[index];
        let dug = *share != ExactRatio::ONE;
        if dug {
            for work in &mut self.work[index] {
                *work = &*work * share;
            }
        }
        for (mi, method) in def.methods.iter().enumerate() {
            if working[mi] == 0 {
                continue;
            }
            let records = building
                .level_records
                .iter()
                .filter(|r| !r.paused && r.method as usize == mi)
                .collect::<Vec<_>>();
            let factors = MethodFactors {
                rules,
                def,
                method,
                date,
                manager: &manager,
                pools: &pools,
                staffed: &staffed,
                waters: &self.waters,
            };
            let mut total = factors.outputs(land, &records)?;
            if dug {
                for accrued in &mut total {
                    *accrued = &*accrued * share;
                }
            }
            if !method.recipes.is_empty() {
                let context = HerdMethod {
                    rules,
                    method,
                    culture: building.recipe_state.culture.as_deref(),
                    date,
                };
                self.herds[index].run(&context, mi, &mut self.work[index][mi], &mut total)?;
            }
            for (g, accrued) in total.into_iter().enumerate() {
                let carry = &mut self.carry[index][mi][g];
                *carry += accrued;
                let units = u64::try_from(carry.floor().to_integer())
                    .map_err(|_| error("historical output exceeds u64"))?;
                *carry -= ExactRatio::from(units);
                add(&mut output[g], units)?;
            }
        }
        Ok(output)
    }
}

/// What each species of a building's herds may find on common ground in a month.
fn common_of(year: &Year, month: u8, building: usize) -> &[ExactRatio] {
    let herds = year.get(usize::from(month) - 1);
    let common = herds.and_then(|herds| herds.get(building));
    common.map_or(&[][..], Vec::as_slice)
}

/// The days of work that a building's present hands bring to each of its methods in a day.
pub(super) fn days_of_work(
    def: &BuildingType,
    building: &BuildingState,
) -> Result<Vec<ExactRatio>, DataError> {
    if building.abandoned || building.level_records.is_empty() {
        return Ok(vec![ExactRatio::ZERO; def.methods.len()]);
    }
    let pools = crate::building_job_pools(def, building)?;
    let away = vec![0; building.employment.len()];
    let staffed = crate::pool_staffing(&pools, &building.employment, &away, 1)?;
    let manager_pm = crate::manager_factor(def, building, &away, 1)?;
    work_budgets(def, building, &pools, &staffed, manager_pm)
}

struct MethodFactors<'a> {
    rules: &'a Rules,
    def: &'a BuildingType,
    method: &'a Method,
    date: Date,
    manager: &'a ExactRatio,
    pools: &'a [crate::JobPool],
    staffed: &'a [u64],
    waters: &'a PlaceWaters,
}

impl MethodFactors<'_> {
    fn outputs(
        &self,
        land: &LandCounts,
        records: &[&LevelRecord],
    ) -> Result<Vec<ExactRatio>, DataError> {
        let (quality, reference) = if self.method.resource == "usable_land" {
            if self.rules.fertility_reference_pm == 0 {
                return Err(error("zero reference fertility"));
            }
            (
                Some(crate::FarmlandQuality::of(land)?),
                u64::from(self.rules.fertility_reference_pm),
            )
        } else {
            (None, 1)
        };
        let mut raw = vec![ExactRatio::ZERO; self.rules.goods.len()];
        for (g, good) in self.rules.goods.iter().enumerate() {
            if crate::trade_data::expedition::species_of(self.rules, g).is_some() {
                continue;
            }
            if let Some(&base) = self.method.annual_output.get(&good.id) {
                // Each level brings its suitability times the quality of its own ground and its carrying factor.
                let suit: u128 = records
                    .iter()
                    .map(|r| {
                        u128::from(crate::method_suitability_pm(
                            self.rules,
                            self.def,
                            self.method,
                            &good.id,
                            r.ground.as_deref(),
                        )) * quality
                            .as_ref()
                            .map_or(1, |quality| u128::from(quality.on(r.ground.as_deref())))
                            * u128::from(r.ore_factor_pm)
                    })
                    .sum();
                let (numerator, denominator) =
                    crate::water::annual_mean(&self.method.id, &good.id, base, self.waters);
                raw[g] = ExactRatio::from_unsigned(numerator, denominator)
                    * ExactRatio::from_unsigned(suit, 1_000_000 * u128::from(reference))
                    * self.daily(&good.id)?;
            }
        }
        let mut total = raw.clone();
        for (g, good) in self.rules.goods.iter().enumerate() {
            if crate::trade_data::expedition::species_of(self.rules, g).is_some() {
                continue;
            }
            if let Some(&base) = self.method.byproducts.get(&good.id) {
                total[g] += ExactRatio::from(base)
                    * ExactRatio::from_unsigned(
                        records.iter().map(|r| u128::from(r.ore_factor_pm)).sum(),
                        1000,
                    )
                    * self.daily(&good.id)?;
            }
        }
        for wb in &self.method.weight_byproducts {
            let g = good_index(self.rules, &wb.good)?;
            if crate::trade_data::expedition::species_of(self.rules, g).is_some() {
                continue;
            }
            let weight = self.rules.goods[g].weight_g;
            if weight == 0 {
                return Err(error("zero weight byproduct weight"));
            }
            for source in &wb.from {
                let src = good_index(self.rules, source)?;
                total[g] += &raw[src]
                    * ExactRatio::from_unsigned(
                        u128::from(self.rules.goods[src].weight_g) * u128::from(wb.ratio_pm),
                        u128::from(weight) * 1000,
                    );
            }
        }
        Ok(total)
    }

    fn daily(&self, good: &str) -> Result<ExactRatio, DataError> {
        let (filled, cap) =
            crate::good_staffing(self.method, good, self.pools, self.staffed, 1, 1000)?;
        if cap == 0 {
            return Ok(ExactRatio::ZERO);
        }
        Ok(ratio(filled, cap) * self.manager * season(self.rules, self.method, good, self.date))
    }
}

pub(super) fn season(rules: &Rules, method: &Method, good: &str, date: Date) -> ExactRatio {
    let key = crate::production_season(method, good);
    if let Some(shares) = rules.seasons.get(key) {
        ratio(
            u64::from(shares[usize::from(date.month - 1)]),
            1000 * u64::from(calendar::month_days(date.year, date.month)),
        )
    } else {
        ratio(1, calendar::year_days(date.year))
    }
}

fn good_index(rules: &Rules, id: &str) -> Result<usize, DataError> {
    rules
        .goods
        .iter()
        .position(|g| g.id == id)
        .ok_or_else(|| error("unknown byproduct good"))
}

fn ratio(n: u64, d: u64) -> ExactRatio {
    ExactRatio::from_unsigned(n.into(), d.into())
}
