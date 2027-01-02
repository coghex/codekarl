//! What the recipes of a building still lack for a month of work, their packaging included (CK-782).

use super::planning::{keeping, opened_goods};
use super::reserve::{is_container, month_and_containers};
use super::walk::walk;
use super::{
    Assignment, BigInt, DataError, ExactRatio, Input, Purpose, Rules, group, missing_data,
};

/// Thirty days of full work by all the standing levels of a building: one gap for each input, whatever goods may fill it.
///
/// A fuel that no home burns for its heat fills no gap for fuel.
#[derive(Clone, Debug, Default)]
pub struct RecipeMonth(Vec<Gap>);

#[derive(Clone, Debug)]
struct Gap {
    members: Vec<Member>,
    /// What the month lacks, and what the year's plan lacks, in the input's own units.
    month: ExactRatio,
    year: ExactRatio,
    /// A day's use, and what the plan has of the members that do not keep for a year.
    daily: ExactRatio,
    perishable: ExactRatio,
}

#[derive(Clone, Debug)]
struct Member {
    good: usize,
    /// What a unit contributes.
    supply: ExactRatio,
    rate: u32,
    perishable: bool,
}

impl RecipeMonth {
    /// The month of `building`, set against the whole units of `stock`, and the year's plan for all it holds.
    ///
    /// # Errors
    /// Returns an error for invalid rules, records, prices or dimensions.
    pub fn new(
        rules: &Rules,
        building: &crate::BuildingState,
        year: u16,
        prices: &[u64],
        stock: &[u64],
    ) -> Result<Self, DataError> {
        let opened = opened_goods(rules, building)?;
        let (recipes, upkeep) = walk(rules, building, year, prices, &building.stock, opened)?;
        let (packed, plan): (Vec<_>, Vec<_>) = recipes
            .into_iter()
            .partition(|(purpose, _)| is_container(&purpose.input));
        let containers = upkeep
            .into_iter()
            .filter(|(purpose, _)| is_container(&purpose.input));

        let mut stock = stock.to_vec();
        for (good, units) in stock.iter_mut().enumerate() {
            let only_fuel = |(purpose, _): &(Purpose, Assignment)| match &purpose.input {
                Input::Good(index) => *index != good,
                Input::Class { id, .. } => {
                    id == "fuel" || rules.goods[good].category_supplied(id, 1) == 0
                }
                Input::BuildingClass(_) => true,
            };
            if !heats_homes_or_no_fuel(rules, good) && plan.iter().all(only_fuel) {
                *units = 0;
            }
        }
        let (month, (packaging, given)) =
            month_and_containers(rules, building, year, prices, &stock)?;
        if month.len() != plan.len() {
            return Err(missing_data(
                "supply.month".into(),
                "the month does not match the year",
            ));
        }
        let mut gaps = Vec::new();
        for ((purpose, given), (yearly, planned)) in month.into_iter().zip(plan) {
            if given.shortfall > ExactRatio::ZERO {
                let lack = given.shortfall;
                gaps.push(Gap::new(
                    rules,
                    building,
                    prices,
                    &purpose,
                    lack,
                    &[(yearly, planned)],
                )?);
            }
        }
        if given.shortfall > ExactRatio::ZERO {
            let yearly = packed.into_iter().chain(containers).collect::<Vec<_>>();
            let lack = given.shortfall;
            gaps.push(Gap::new(
                rules, building, prices, &packaging, lack, &yearly,
            )?);
        }
        Ok(Self(gaps))
    }

    /// The most units of `good` that the gaps still take, each its own.
    ///
    /// # Errors
    /// Returns an error for an unknown good.
    #[inline]
    pub fn room(&self, good: usize) -> Result<u64, DataError> {
        self.0.iter().try_fold(0_u64, |sum, gap| {
            sum.checked_add(gap.room(good)?)
                .ok_or_else(|| missing_data("supply.month".into(), "room overflow"))
        })
    }

    /// Counts `units` of `good` that arrived, each whole unit for one gap.
    ///
    /// # Errors
    /// Returns an error for an unknown good.
    pub fn fill(&mut self, good: usize, mut units: u64) -> Result<(), DataError> {
        for gap in &mut self.0 {
            let used = units.min(gap.room(good)?);
            gap.fill(good, used);
            units -= used;
        }
        Ok(())
    }
}

/// Whether a good is no fuel at all, or one the homes burn for heat.
fn heats_homes_or_no_fuel(rules: &Rules, good: usize) -> bool {
    let good = &rules.goods[good];
    good.category_supplied("fuel", 1) == 0 || crate::rules_data::is_home_fuel(good)
}

impl Gap {
    fn new(
        rules: &Rules,
        building: &crate::BuildingState,
        prices: &[u64],
        purpose: &Purpose,
        month: ExactRatio,
        yearly: &[(Purpose, Assignment)],
    ) -> Result<Self, DataError> {
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(|| missing_data("supply.month".into(), "unknown building"))?;
        let for_heat = matches!(&purpose.input, Input::Class { id, .. } if id == "fuel");
        let mut members = Vec::new();
        for (good, supply) in group::members(rules, prices, &purpose.input)? {
            if for_heat && !heats_homes_or_no_fuel(rules, good) {
                continue;
            }
            let (rate, perishable) = keeping(rules, definition, building, good)?;
            members.push(Member {
                good,
                supply,
                rate,
                perishable,
            });
        }
        let mut gap = Self {
            members,
            month,
            year: ExactRatio::ZERO,
            daily: ExactRatio::ZERO,
            perishable: ExactRatio::ZERO,
        };
        for (purpose, given) in yearly {
            gap.year += &given.shortfall;
            gap.daily += purpose
                .daily_use
                .clone()
                .unwrap_or_else(|| &purpose.target / BigInt::from(365));
            for member in gap.members.iter().filter(|member| member.perishable) {
                let mut held = &given.pantry[member.good] + BigInt::from(given.stock[member.good]);
                if let Some(backed) = purpose.backed.get(&member.good) {
                    held += backed;
                }
                gap.perishable += held * &member.supply;
            }
        }
        Ok(gap)
    }

    fn room(&self, good: usize) -> Result<u64, DataError> {
        let Some(member) = self.members.iter().find(|member| member.good == good) else {
            return Ok(0);
        };
        let lack = self.month.clone().min(self.year.clone());
        crate::spoilage::member_allowance(
            &lack,
            &self.daily,
            &self.perishable,
            &member.supply,
            member.rate,
        )
        .ok_or_else(|| missing_data("supply.month".into(), "invalid allowance"))
    }

    fn fill(&mut self, good: usize, units: u64) {
        let Some(member) = self.members.iter().find(|member| member.good == good) else {
            return;
        };
        let amount = &member.supply * BigInt::from(units);
        self.month = (&self.month - &amount).max(ExactRatio::ZERO);
        self.year = (&self.year - &amount).max(ExactRatio::ZERO);
        if member.perishable {
            self.perishable += amount;
        }
    }
}

#[cfg(test)]
mod tests;
