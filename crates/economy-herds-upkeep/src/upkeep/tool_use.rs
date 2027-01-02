//! Which levels of a building use tools in a day or a month (CK-778).

use super::{BuildingState, BuildingType, DataError, ExactRatio, JobPool, Rules, wears_tools};

/// The levels that use tools while the building's staffing stays as it is, in record order.
#[derive(Clone, Debug, Default)]
pub struct ToolUse {
    /// The working levels whose work wears tools, also where the wear of a day or a month rounds to nothing.
    pub working: Vec<bool>,
    /// The working levels that cut carcasses or salt meat and wear tools (CK-783). Empty if there are none.
    pub cutters: Vec<bool>,
    /// The months in which a working level shears, a bit for each.
    shearing: u16,
}

impl ToolUse {
    /// The building's levels at this staffing, without its cutters. A level works while somebody is at one of its jobs.
    #[must_use]
    pub fn of(
        rules: &Rules,
        definition: &BuildingType,
        building: &BuildingState,
        pools: &[JobPool],
        staffed: &[ExactRatio],
    ) -> Self {
        let mut uses = Self::default();
        if definition.methods.is_empty() {
            return uses;
        }
        let staffed = |job: &crate::ProductionJob| {
            let mut crews = pools.iter().zip(staffed);
            crews.any(|(pool, days)| pool.job.id == job.id && *days > ExactRatio::ZERO)
        };
        for record in &building.level_records {
            let method = definition
                .methods
                .get(record.method as usize)
                .filter(|_| !record.paused)
                .filter(|method| {
                    let mut jobs = method.jobs.iter();
                    jobs.any(|job| record.places_of(job.places) > 0 && staffed(job))
                });
            uses.working
                .push(method.is_some_and(|method| wears_tools(method, record)));
            for recipe in method.iter().flat_map(|method| &method.recipes) {
                let crate::RecipeInput::Shear(animal) = &recipe.input else {
                    continue;
                };
                let species = rules
                    .herd_species
                    .iter()
                    .find(|item| item.animal == *animal);
                for month in species.iter().flat_map(|item| &item.shearing_months) {
                    uses.shearing |= 1 << month;
                }
            }
        }
        uses
    }

    /// The building's levels at this staffing in a forecast, with its cutters.
    ///
    /// # Errors
    /// Rejects staffing that does not fit the building.
    pub fn forecast(
        rules: &Rules,
        definition: &BuildingType,
        building: &BuildingState,
        pools: &[JobPool],
        staffed: &[ExactRatio],
    ) -> Result<Self, DataError> {
        Ok(Self {
            cutters: crate::ledger_ops::cutters(definition, building, pools, staffed)?,
            ..Self::of(rules, definition, building, pools, staffed)
        })
    }

    /// Whether a working level shears in this month. The wool is clipped at its end, so no day's output shows it, and the building
    /// uses its iron first.
    #[inline]
    #[must_use]
    pub const fn shears_in(&self, month: u8) -> bool {
        self.shearing & (1 << month) != 0
    }
}
