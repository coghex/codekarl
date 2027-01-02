//! What is counted of the food that homes ate and lost in a day.

use crate::core_errors::DataError;
use crate::rules_data::{Rules, missing_data};
use std::collections::BTreeMap;

/// A person's intake and burn at one noon for a fed group (CK-538 rule 14): the group's burn over its people, and that
/// burn times the kcal eaten over the household's burn, each rounded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellEnergy {
    /// Food eaten per person.
    pub intake: i64,
    /// Physiological burn per person.
    pub burn: i64,
}

/// The separate physical supply and opened-kcal accounts for one actual supper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackMeal {
    /// Whole food units held by the party before eating.
    pub supply_opening: Vec<u64>,
    /// Whole food units opened at this meal.
    pub supply_opened: Vec<u64>,
    /// Whole food units remaining after eating.
    pub supply_closing: Vec<u64>,
    /// Opened kcal held before eating.
    pub pantry_opening: Vec<u64>,
    /// Actual kcal consumed by good.
    pub eaten_kcal: Vec<u128>,
    /// Opened kcal remaining after eating.
    pub pantry_closing: Vec<u64>,
    /// Actual meal energy across all goods.
    pub total_kcal: u128,
}

/// Adds an amount to the entry of a good.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn add_daily_good(
    values: &mut [u64],
    index: usize,
    amount: u64,
    entry: &str,
) -> Result<(), DataError> {
    let value = values
        .get_mut(index)
        .ok_or_else(|| missing_data(entry.to_owned(), "ledger index is missing"))?;
    *value = value
        .checked_add(amount)
        .ok_or_else(|| missing_data(entry.to_owned(), "daily goods total overflow"))?;
    Ok(())
}

/// Per-person meal energy by place, population slot and sex/stage cell.
pub type CellEnergyLedger = BTreeMap<(String, usize), Vec<Option<CellEnergy>>>;

/// One supplier's physical whole-unit openings and opened-kcal conservation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PantryMeal {
    /// Opened kcal present before this eating operation.
    pub opening_kcal: Vec<u64>,
    /// Whole units actually opened into the pantry.
    pub opened_units: Vec<u64>,
    /// Kcal eaten out of that pantry, by good.
    pub eaten_kcal: Vec<u128>,
    /// Opened kcal left for the next meal.
    pub closing_kcal: Vec<u64>,
}

/// Opened food transferred from returning packs between noon and supper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PantryInterval {
    /// Household pantry kcal after the last noon transaction.
    pub opening_kcal: Vec<u128>,
    /// Opened kcal actually received from returning expeditions, and from people who moved in.
    pub returned_kcal: Vec<u128>,
    /// Household pantry kcal at the start of supper: the two above, less what left with people who moved to another place.
    pub closing_kcal: Vec<u128>,
}

/// Daily goods and benefit accounting, in rules order and hundredths of person-days.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DailyConsumptionLedger {
    /// Goods actually used by culture and good, in thousandths of a good unit.
    pub culture_used: BTreeMap<(String, usize), u128>,
    /// Goods physically held at the start of drawing.
    pub stock_before: Vec<u64>,
    /// Units produced by emergency butchering, including units that did not fit.
    pub butchered: Vec<u64>,
    /// Units that homes made from their meals, including units that did not fit (CK-875).
    pub made: Vec<u64>,
    /// Units that came out of vehicles that homes took apart (CK-882).
    pub taken_apart: Vec<u64>,
    /// Whole units opened into their benefit and hunger balances.
    pub opened: Vec<u64>,
    /// Whole units consumed by zero-hunger ticking.
    pub ticked: Vec<u64>,
    /// Whole units lost because the pop store could not receive them.
    pub lost: Vec<u64>,
    /// Goods physically held after eating and ticking.
    pub stock_after: Vec<u64>,
    /// Herds held at the start of daily consumption, in cattle/pigs/sheep order.
    pub herds_before: Vec<u64>,
    /// Emergency slaughter in cattle/pigs/sheep order.
    pub herd_slaughter: Vec<u64>,
    /// Herds held after daily consumption, in cattle/pigs/sheep order.
    pub herds_after: Vec<u64>,
    /// Benefit value credited from opened units, by necessities/niceties/luxuries.
    pub opened_benefits_centi: [u128; 3],
    /// Benefit value credited from ticking units, by necessities/niceties/luxuries.
    pub ticked_benefits_centi: [u128; 3],
    /// Benefit value consumed for today's fulfilment, by necessities/niceties/luxuries.
    pub benefits_taken_centi: [u128; 3],
    /// Kcal removed from pop stores and pantries by eating.
    pub kcal_eaten: u128,
    /// Separate pack and pantry accounts keyed by home place and trip number.
    pub expedition_meals: BTreeMap<(String, u64), PackMeal>,
    /// Pantry transactions in supplier order, keyed by stable place and population identity.
    pub pantry_meals: BTreeMap<(String, u64), Vec<PantryMeal>>,
    /// Independently reconciled noon-to-supper opened-kcal transfers by place.
    pub pantry_intervals: BTreeMap<String, PantryInterval>,
    /// This transaction's per-person cell meals, keyed by place and population slot.
    pub cell_energy: std::sync::Arc<CellEnergyLedger>,
    /// Legacy hunger accounting retained by older isolated tests.
    #[cfg(any(test, feature = "legacy-hunger"))]
    pub hunger_eaten_centi: u128,
}

impl DailyConsumptionLedger {
    /// An empty ledger for the totals of a place.
    #[must_use]
    pub fn place_totals(rules: &Rules) -> Self {
        Self {
            butchered: vec![0; rules.goods.len()],
            made: vec![0; rules.goods.len()],
            taken_apart: vec![0; rules.goods.len()],
            opened: vec![0; rules.goods.len()],
            ticked: vec![0; rules.goods.len()],
            lost: vec![0; rules.goods.len()],
            herd_slaughter: vec![0; rules.herd_species.len()],
            ..Self::default()
        }
    }

    /// Count what came out of a vehicle that was taken apart, by good.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    pub fn count_taken_apart(&mut self, parts: &[u64]) -> Result<(), DataError> {
        for (good, &units) in parts.iter().enumerate().filter(|(_, units)| **units > 0) {
            let entry = "ledger.daily.taken_apart";
            add_daily_good(&mut self.taken_apart, good, units, entry)?;
        }
        Ok(())
    }

    /// Add a place's contributions to a speculative running ledger.
    /// A failed addition requires serial replay for the exact original error.
    pub fn merge_place(&mut self, place: Self) -> Option<()> {
        let Self {
            culture_used,
            stock_before: _,
            butchered,
            made,
            taken_apart,
            opened,
            ticked,
            lost,
            stock_after: _,
            herds_before: _,
            herd_slaughter,
            herds_after: _,
            opened_benefits_centi,
            ticked_benefits_centi,
            benefits_taken_centi,
            kcal_eaten,
            expedition_meals,
            pantry_meals,
            pantry_intervals: _,
            cell_energy,
            #[cfg(any(test, feature = "legacy-hunger"))]
            hunger_eaten_centi,
        } = place;
        for (totals, amounts) in [
            (&mut self.butchered, butchered),
            (&mut self.made, made),
            (&mut self.taken_apart, taken_apart),
            (&mut self.opened, opened),
            (&mut self.ticked, ticked),
            (&mut self.lost, lost),
            (&mut self.herd_slaughter, herd_slaughter),
        ] {
            for (index, amount) in amounts.into_iter().enumerate() {
                let total = totals.get_mut(index)?;
                *total = total.checked_add(amount)?;
            }
        }
        for (totals, amounts) in [
            (&mut self.opened_benefits_centi, opened_benefits_centi),
            (&mut self.ticked_benefits_centi, ticked_benefits_centi),
            (&mut self.benefits_taken_centi, benefits_taken_centi),
        ] {
            for (total, amount) in totals.iter_mut().zip(amounts) {
                *total = total.checked_add(amount)?;
            }
        }
        self.kcal_eaten = self.kcal_eaten.checked_add(kcal_eaten)?;
        for (key, meal) in expedition_meals {
            if self.expedition_meals.insert(key, meal).is_some() {
                return None;
            }
        }
        for (key, meals) in pantry_meals {
            if self.pantry_meals.insert(key, meals).is_some() {
                return None;
            }
        }
        #[cfg(any(test, feature = "legacy-hunger"))]
        {
            self.hunger_eaten_centi = self.hunger_eaten_centi.checked_add(hunger_eaten_centi)?;
        }
        for (key, amount) in culture_used {
            let total = self.culture_used.entry(key).or_default();
            *total = total.checked_add(amount)?;
        }
        std::sync::Arc::make_mut(&mut self.cell_energy)
            .extend(std::sync::Arc::unwrap_or_clone(cell_energy));
        Some(())
    }

    /// Validate the pantry equation from actual eating and record the separate account.
    pub fn record_pantry_meal(
        &mut self,
        rules: &Rules,
        place: &crate::economy_state::PlaceState,
        pop: usize,
        mut opening_kcal: Vec<u64>,
        opened_units: Vec<u64>,
        eaten_kcal: &[u128],
    ) -> Option<()> {
        let mut closing_kcal = place.pops.get(pop)?.consumption.pantry_kcal.clone();
        if opening_kcal.is_empty() {
            opening_kcal.resize(rules.goods.len(), 0);
        }
        if closing_kcal.is_empty() {
            closing_kcal.resize(rules.goods.len(), 0);
        }
        if [
            opening_kcal.len(),
            closing_kcal.len(),
            opened_units.len(),
            eaten_kcal.len(),
        ]
        .iter()
        .any(|&len| len != rules.goods.len())
        {
            return None;
        }
        for (index, good) in rules.goods.iter().enumerate() {
            let before = u128::from(opening_kcal[index]);
            let added = u128::from(opened_units[index]) * u128::from(good.food_value());
            if before.checked_add(added)?.checked_sub(eaten_kcal[index])?
                != u128::from(closing_kcal[index])
            {
                return None;
            }
        }
        self.pantry_meals
            .entry((place.id.clone(), place.pops[pop].id))
            .or_default()
            .push(PantryMeal {
                opening_kcal,
                opened_units,
                eaten_kcal: eaten_kcal.to_vec(),
                closing_kcal,
            });
        Some(())
    }

    /// Counts food that the people of a culture opened.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    pub fn record_culture_opening(
        &mut self,
        culture: &str,
        index: usize,
        opened: u64,
    ) -> Result<(), DataError> {
        if opened == 0 {
            return Ok(());
        }
        let total = self
            .culture_used
            .entry((culture.to_owned(), index))
            .or_default();
        *total = total
            .checked_add(u128::from(opened) * 1000)
            .ok_or_else(|| missing_data("culture_goods.used_year".into(), "use overflow"))?;
        Ok(())
    }
}
