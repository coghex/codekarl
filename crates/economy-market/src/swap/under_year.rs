//! The fuel a home holds for need against its year, and what it sells below that year to homes with less (CK-762).

use super::Book;
use crate::budget::{Destination, Want};
use crate::{DataError, PlaceState, Rules, fuel, missing_data};

/// The heat a home holds for need, less what it has set aside for comfort, and the need of its year.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) struct NeedHeat {
    pub(super) held: u128,
    pub(super) year: u128,
}

/// The part of a wish that the budget does not pay for: its units, and their worth where the wish is for a class of goods.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct Unpaid {
    units: u128,
    value: u128,
}

fn overflow() -> DataError {
    missing_data("fuel.bar".into(), "fuel share overflow")
}

impl Book {
    /// Adds this place's homes to the sums of heat held and heat needed, each home holding no more than its year.
    pub(crate) fn add_need_heat(&self, sums: &mut (u128, u128)) -> Result<(), DataError> {
        for heat in &self.need_heat {
            sums.0 = sums
                .0
                .checked_add(heat.held.min(heat.year))
                .ok_or_else(overflow)?;
            sums.1 = sums.1.checked_add(heat.year).ok_or_else(overflow)?;
        }
        Ok(())
    }

    /// Fixes for the noon down to what the homes of this place sell fuel to homes with less: all to one share of their year, in
    /// thousandths, and each to its own floor, in thousandths of a load.
    pub(crate) fn set_fuel_bar(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        (bar_pm, floors): (u128, Vec<u128>),
        locks: Option<&crate::contracts::PlaceEstateLocks>,
    ) -> Result<(), DataError> {
        self.fuel_bar_pm = bar_pm;
        self.fuel_floor = floors;
        for pop in 0..place.pops.len() {
            let unlocked = super::unlocked_stock(place, pop, locks)?;
            let stock = unlocked.as_deref().unwrap_or(&place.pops[pop].stock);
            self.refresh_under_year(rules, place, pop, stock, locks)?;
        }
        Ok(())
    }

    pub(crate) fn fuel_bar_pm(&self) -> u128 {
        self.fuel_bar_pm
    }

    /// Finds the units of each fuel that a home holds above the bar and its floor and not above its year, in the order in which its spare is found.
    pub(super) fn refresh_under_year(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        pop: usize,
        stock: &[u64],
        locks: Option<&crate::contracts::PlaceEstateLocks>,
    ) -> Result<(), DataError> {
        self.under_year[pop].clear();
        let heat = self.need_heat[pop];
        let keep = heat
            .year
            .checked_mul(self.fuel_bar_pm)
            .ok_or_else(overflow)?
            .div_ceil(1000)
            .max(self.fuel_floor.get(pop).copied().unwrap_or(0));
        if self.fuel_bar_pm == 0 || heat.held <= keep {
            return Ok(());
        }
        let consumption = &place.pops[pop].consumption;
        let above = fuel::fuel_spare(
            rules,
            stock,
            consumption.hearth_milli,
            keep.checked_add(u128::from(consumption.comfort_milli))
                .ok_or_else(overflow)?,
            &self.fuel_prices,
        )?;
        let mut units = Vec::with_capacity(above.len());
        for (good, above) in above.into_iter().enumerate() {
            let mut above = u128::from(above);
            if above > 0 && self.comfort_store[pop][good] > 0 {
                // It is a comfort too, and the comfort's store stays.
                let held = super::comfort_held(place, pop, good, stock, locks)?;
                above = above.min(held.saturating_sub(self.target[pop][good]));
            }
            let spare = self.fuel[pop][good].map_or(0, |position| position.spare);
            units.push(above.saturating_sub(spare));
        }
        self.under_year[pop] = units;
        Ok(())
    }

    /// Units of a good that a home holds below its year and above the bar of its place, none of them part of its spare.
    pub(crate) fn under_year(&self, pop: usize, good: usize) -> u128 {
        self.under_year[pop].get(good).copied().unwrap_or(0)
    }

    /// Whether some home of this place holds a smaller share of its year than `bar_pm`.
    pub(crate) fn any_under(&self, bar_pm: u128) -> bool {
        self.need_heat
            .iter()
            .any(|heat| heat.held.saturating_mul(1000) < heat.year.saturating_mul(bar_pm))
    }

    /// Whole units of a fuel that a home's own fire can take without coming above `bar_pm` of its year, and that its order of fuel
    /// for need pays for.
    pub(crate) fn need_units(&self, pop: usize, good: usize, bar_pm: u128) -> u128 {
        let supply = self.fuel_data[good].0;
        let heat = self.need_heat[pop];
        let room = (heat.year.saturating_mul(bar_pm) / 1000).saturating_sub(heat.held);
        if supply == 0 || room < supply {
            return 0;
        }
        let mut order = super::FundedAmount::default();
        let rows = self.funded.as_ref().and_then(|rows| rows.get(pop));
        for row in rows.into_iter().flatten() {
            if row.destination == Destination::Fuel {
                order.add(row);
            }
        }
        order.loads(self.fuel_data[good]).min(room / supply)
    }

    /// Remembers what the budgets leave of the wishes of every home for itself: goods, clothing and extra fires. Its order of fuel for
    /// need, its buildings, its herds and its jobs have only what is paid. The wishes must have their money for the noon.
    pub(crate) fn note_unpaid(&mut self) {
        if self.fuel_bar_pm == 0 {
            return;
        }
        let of = |row: &Want| {
            let units = row.units.saturating_sub(row.funded);
            match row.destination {
                Destination::Household(_) | Destination::Mend { .. } => Unpaid { units, value: 0 },
                Destination::Clothing | Destination::ComfortFuel => Unpaid {
                    units,
                    value: row.value.saturating_sub(row.funded_value),
                },
                Destination::Fuel
                | Destination::Herd { .. }
                | Destination::BuildingInput { .. }
                | Destination::Job { .. } => Unpaid::default(),
            }
        };
        let homes = self.funded.iter().flatten();
        self.unpaid = homes.map(|rows| rows.iter().map(of).collect()).collect();
    }

    /// A home's wishes with those for itself whole, as it reads them when it sells fuel from under its year.
    pub(crate) fn whole_wishes(&self, pop: usize) -> Vec<Want> {
        let rows = self.funded.as_ref().and_then(|rows| rows.get(pop));
        let mut rows = rows.cloned().unwrap_or_default();
        for (row, unpaid) in rows
            .iter_mut()
            .zip(self.unpaid.get(pop).into_iter().flatten())
        {
            row.funded += unpaid.units;
            row.funded_value += unpaid.value;
        }
        rows
    }

    /// The units of a good that a home wants by such whole wishes.
    pub(crate) fn whole_want(&self, wishes: &[Want], good: usize) -> u128 {
        self.want_in(wishes, good)
    }

    /// Splits what is left of a home's whole wishes after a payment into what its budget still pays for and what it does not. Of each
    /// wish the paid part is filled first.
    pub(crate) fn split_wishes(&self, pop: usize, mut left: Vec<Want>) -> (Vec<Want>, Vec<Unpaid>) {
        let mut unpaid = self.unpaid.get(pop).cloned().unwrap_or_default();
        for (row, unpaid) in left.iter_mut().zip(&mut unpaid) {
            unpaid.units = unpaid.units.min(row.funded);
            unpaid.value = unpaid.value.min(row.funded_value);
            row.funded -= unpaid.units;
            row.funded_value -= unpaid.value;
        }
        (left, unpaid)
    }

    pub(crate) fn set_unpaid(&mut self, pop: usize, unpaid: Vec<Unpaid>) {
        if let Some(kept) = self.unpaid.get_mut(pop) {
            *kept = unpaid;
        }
    }
}
