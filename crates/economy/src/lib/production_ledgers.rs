//! Production ledgers.

use super::{BTreeMap, DataError, daily_ledger, food_energy, missing_data};

/// Per-system conservation results. These values are returned to the caller and are not saved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProductionLedger {
    /// Whole units produced, in rules good order.
    pub produced: Vec<u64>,
    /// Whole stock units opened into recipe input pantries.
    pub recipe_inputs_opened: Vec<u64>,
    /// Whole units used up by the boats of levels across the water, on the 1st (CK-741).
    pub boat_wear: Vec<u64>,
    /// Whole units opened as feed for animals, in rules good order (CK-887).
    pub feed_opened: Vec<u64>,
    /// Whole units lost after every permitted receipt path was full, in rules good order.
    pub lost: Vec<u64>,
    /// Whole measured stock units lost to spoilage.
    pub spoiled: Vec<u64>,
    /// Herd births, deaths and slaughter by cattle, pigs and sheep order.
    pub herd_births: Vec<u64>,
    /// Herd deaths, by cattle, pigs and sheep order.
    pub herd_deaths: Vec<u64>,
    /// Animals of the herds that starved, in the same order. They are not among the deaths.
    pub herd_starved: Vec<u64>,
    /// Animals held for jobs that starved, in the same order. The counts of the herds have never had them.
    pub held_starved: Vec<u64>,
    /// Herds slaughtered, by cattle, pigs and sheep order.
    pub herd_slaughter: Vec<u64>,
    /// Animals that arrived as founders of a herd, by cattle, pigs and sheep order. They are not births.
    pub herd_arrivals: Vec<u64>,
    /// Whole goods held when the pass began, in good order.
    pub stock_before: Vec<u64>,
    /// Whole goods held after the pass, in good order.
    pub stock_after: Vec<u64>,
    /// Closing stock at the end of production, before other daily phases.
    pub production_stock_after: Vec<u64>,
    /// Net change outside production, rent and fees, by good.
    pub intervening_stock_change: Vec<i128>,
    /// Net change in measured stock due to rent and fees, by good.
    pub settlement_stock_change: Vec<i128>,
    /// Whole wage units held for a later payday, in good order.
    pub unpaid_wages: Vec<u64>,
    /// Prior completed meal intake in per-mille, by place and population order; empty for monthly-only calls.
    pub intake_pm: Vec<Vec<u16>>,
    /// Goods and benefit accounting for the daily drawing/eating phase, when run.
    pub daily_consumption: Option<DailyConsumptionLedger>,
    /// Evening household and pack accounts, returned by whole-day convenience calls.
    pub supper_consumption: Option<DailyConsumptionLedger>,
    /// Each place's movements from noon to supper, at supper and in the evening's keeping work, in that order.
    pub supper_segments: Vec<daily_ledger::Segment>,
    /// People recruited into each place and pop during this month's demography phase.
    pub movement_by_pop: Vec<Vec<u64>>,
    /// Herd counts when the pass began, by cattle, pigs and sheep.
    pub herds_before: Vec<u64>,
    /// Herd counts after the pass, by cattle, pigs and sheep.
    pub herds_after: Vec<u64>,
    /// Per-place results in scenario order.
    pub places: Vec<PlaceProductionLedger>,
}

/// Per-person meal energy by place, population slot and sex/stage cell.
pub type CellEnergyLedger = BTreeMap<(String, usize), Vec<Option<food_energy::CellEnergy>>>;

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
    pub expedition_meals: BTreeMap<(String, u64), crate::food_expedition::PackMeal>,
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
    pub fn place_totals(rules: &super::Rules) -> Self {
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
    pub(super) fn count_taken_apart(&mut self, parts: &[u64]) -> Result<(), DataError> {
        for (good, &units) in parts.iter().enumerate().filter(|(_, units)| **units > 0) {
            let entry = "ledger.daily.taken_apart";
            super::add_daily_good(&mut self.taken_apart, good, units, entry)?;
        }
        Ok(())
    }

    /// Add a place's contributions to a speculative running ledger.
    /// A failed addition requires serial replay for the exact original error.
    pub(super) fn merge_place(&mut self, place: Self) -> Option<()> {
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
    pub(crate) fn record_pantry_meal(
        &mut self,
        rules: &super::Rules,
        place: &super::PlaceState,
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

    pub(super) fn record_culture_opening(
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

/// Production and losses for one place in a monthly economy pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaceProductionLedger {
    /// Stable place id.
    pub place_id: String,
    /// Daily phase boundaries and named stock movements, when run by the daily driver.
    pub daily: Option<daily_ledger::Day>,
    /// Goods allocated to the closing payday's building wage claims.
    pub payday_wages: Vec<u64>,
    /// Goods paid out against keeper wages and debts.
    pub payday_keeper_paid: Vec<u64>,
    /// Keeper wage and debt goods routed into this place, before overflow loss.
    pub payday_keeper_routed: Vec<u64>,
    /// Whole units produced, in rules good order.
    pub produced: Vec<u64>,
    /// Whole stock units opened into recipe input pantries.
    pub recipe_inputs_opened: Vec<u64>,
    /// Whole units used up by the boats of levels across the water, on the 1st (CK-741).
    pub boat_wear: Vec<u64>,
    /// Whole units opened as feed for animals, in rules good order (CK-887).
    pub feed_opened: Vec<u64>,
    /// Whole units lost after every receipt path was full, in rules good order.
    pub lost: Vec<u64>,
    /// Whole measured stock units lost to spoilage.
    pub spoiled: Vec<u64>,
    /// Herd births by cattle, pigs and sheep order.
    pub herd_births: Vec<u64>,
    /// Herd deaths by cattle, pigs and sheep order.
    pub herd_deaths: Vec<u64>,
    /// Animals of the herds that starved, in the same order. They are not among the deaths.
    pub herd_starved: Vec<u64>,
    /// Animals held for jobs that starved, in the same order. The counts of the herds have never had them.
    pub held_starved: Vec<u64>,
    /// Herd slaughter by cattle, pigs and sheep order.
    pub herd_slaughter: Vec<u64>,
    /// Animals that arrived as founders of a herd, by cattle, pigs and sheep order. They are not births.
    pub herd_arrivals: Vec<u64>,
    /// Whole goods held when the pass began, in good order.
    pub stock_before: Vec<u64>,
    /// Whole goods held after the pass, in good order.
    pub stock_after: Vec<u64>,
    /// Closing stock at the end of production, before other daily phases.
    pub production_stock_after: Vec<u64>,
    /// Net change outside production, rent and fees, by good.
    pub intervening_stock_change: Vec<i128>,
    /// Net change in measured stock due to rent and fees, by good.
    pub settlement_stock_change: Vec<i128>,
    /// Whole wage units held for a later payday, in good order.
    pub unpaid_wages: Vec<u64>,
    /// Herd counts when the pass began, by cattle, pigs and sheep.
    pub herds_before: Vec<u64>,
    /// Herd counts after the pass, by cattle, pigs and sheep.
    pub herds_after: Vec<u64>,
}

impl ProductionLedger {
    /// An empty ledger for this many goods and species.
    #[must_use]
    pub fn new(good_count: usize, species_count: usize) -> Self {
        Self {
            produced: vec![0; good_count],
            recipe_inputs_opened: vec![0; good_count],
            boat_wear: vec![0; good_count],
            feed_opened: vec![0; good_count],
            lost: vec![0; good_count],
            spoiled: vec![0; good_count],
            herd_births: vec![0; species_count],
            herd_deaths: vec![0; species_count],
            herd_starved: vec![0; species_count],
            held_starved: vec![0; species_count],
            herd_slaughter: vec![0; species_count],
            herd_arrivals: vec![0; species_count],
            stock_before: vec![0; good_count],
            stock_after: vec![0; good_count],
            production_stock_after: vec![0; good_count],
            intervening_stock_change: vec![0; good_count],
            settlement_stock_change: vec![0; good_count],
            unpaid_wages: vec![0; good_count],
            intake_pm: Vec::new(),
            daily_consumption: None,
            supper_consumption: None,
            supper_segments: Vec::new(),
            movement_by_pop: Vec::new(),
            herds_before: vec![0; species_count],
            herds_after: vec![0; species_count],
            places: Vec::new(),
        }
    }
}

impl PlaceProductionLedger {
    /// Books units dug to order at noon as made here, so that they are no unexplained change of stock since the morning.
    ///
    /// # Errors
    /// Returns an error if a total overflows.
    pub fn add_dug(&mut self, dug: &[u64]) -> Result<(), DataError> {
        for totals in [&mut self.produced, &mut self.stock_after] {
            for (total, units) in totals.iter_mut().zip(dug) {
                *total = total
                    .checked_add(*units)
                    .ok_or_else(|| missing_data("ledger.produced".into(), "production overflow"))?;
            }
        }
        Ok(())
    }

    /// An empty ledger of a place for this many goods and species.
    #[must_use]
    pub fn new(place_id: &str, good_count: usize, species_count: usize) -> Self {
        Self {
            place_id: place_id.to_owned(),
            daily: None,
            payday_wages: vec![0; good_count],
            payday_keeper_paid: vec![0; good_count],
            payday_keeper_routed: vec![0; good_count],
            produced: vec![0; good_count],
            recipe_inputs_opened: vec![0; good_count],
            boat_wear: vec![0; good_count],
            feed_opened: vec![0; good_count],
            lost: vec![0; good_count],
            spoiled: vec![0; good_count],
            herd_births: vec![0; species_count],
            herd_deaths: vec![0; species_count],
            herd_starved: vec![0; species_count],
            held_starved: vec![0; species_count],
            herd_slaughter: vec![0; species_count],
            herd_arrivals: vec![0; species_count],
            stock_before: vec![0; good_count],
            stock_after: vec![0; good_count],
            production_stock_after: vec![0; good_count],
            intervening_stock_change: vec![0; good_count],
            settlement_stock_change: vec![0; good_count],
            unpaid_wages: vec![0; good_count],
            herds_before: vec![0; species_count],
            herds_after: vec![0; species_count],
        }
    }
}

impl PlaceProductionLedger {
    /// Count units that were opened as feed before the stock of this pass was counted.
    #[must_use]
    pub fn add_feed(&mut self, opened: &[u64]) -> Option<()> {
        for totals in [&mut self.stock_before, &mut self.feed_opened] {
            for (total, units) in totals.iter_mut().zip(opened) {
                *total = total.checked_add(*units)?;
            }
        }
        Some(())
    }
}
