//! Production ledgers.

use super::{DataError, daily_ledger, missing_data};
pub use crate::state_records::ledgers::CellEnergyLedger;
pub use crate::state_records::ledgers::DailyConsumptionLedger;
pub use crate::state_records::ledgers::PantryInterval;
pub use crate::state_records::ledgers::PantryMeal;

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
