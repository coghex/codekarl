//! What the start cuts beyond a place's own land: lumber camps by need, and turf on free bog (CK-735).
//!
//! The need that counts is one year's fuel of the people the start counts when it places levels, less what the levels
//! placed so far are credited with. It is never the target that a raise has lifted.

use std::collections::BTreeSet;

use super::opening_level_selection::{direct_output, opening_level};
use super::{
    BuildingAssignment, BuildingType, DataError, LandCounts, LevelOutput, Method, PopState, Rules,
    StartDemand, derive_level_sums, land_claims, missing_data, opening_output_for_records,
    seasonal_accounts,
};
use crate::ore_claims::free_ground::{CutGround, WHOLE_CELL_PM, plan_cuts};
use crate::ore_claims::{OutsideCell, SavedOreClaim};

/// The cells of one level that cuts wood or turf, and what it makes of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CutLevel {
    /// Whole cells of the place's own ground.
    pub(super) own_cells: u64,
    /// The claim its record keeps: none for a level wholly on own ground.
    pub(super) claim: Option<SavedOreClaim>,
    /// The part of a level's yield it makes, in thousandths.
    pub(super) factor_pm: u16,
}

/// The forest and bog that nobody holds when a place's turn comes, the nearest first. A look ahead works on a copy.
#[derive(Clone, Debug, Default)]
pub(super) struct FreeGround {
    forest: Vec<OutsideCell>,
    bog: Vec<OutsideCell>,
    /// The fuel that camps by need could give the place, as reckoned before its buildings are filled.
    pub(super) wood_in_reach: u128,
}

/// A yearly amount at a level's factor.
pub(super) fn carried(units: u128, factor_pm: u16) -> u128 {
    units.saturating_mul(u128::from(factor_pm)) / 1000
}

impl FreeGround {
    /// The free ground in a place's reach, without the cells that places before it hold.
    pub(super) fn of(rules: &Rules, land: &LandCounts, held: &BTreeSet<u32>) -> Self {
        let Some(place) = land.ore_reach.as_ref() else {
            return Self::default();
        };
        let cells = |ground, reach: Option<_>| {
            let mut cells = reach.map_or_else(Vec::new, |reach| place.free_cells(ground, reach));
            cells.retain(|cell| u32::try_from(cell.index).is_ok_and(|cell| !held.contains(&cell)));
            cells
        };
        Self {
            forest: cells(CutGround::Forest, rules.outside_ground.forest),
            bog: cells(CutGround::Bog, rules.outside_ground.bog),
            wood_in_reach: 0,
        }
    }

    /// The kinds of free ground left in reach.
    pub(super) fn left(&self) -> Vec<&'static str> {
        [("forest", &self.forest), ("bog", &self.bog)]
            .into_iter()
            .filter(|(_, cells)| !cells.is_empty())
            .map(|(name, _)| name)
            .collect()
    }

    /// The cells of one more level of `method`: the place's own as far as its budget holds, then the nearest free ones.
    pub(super) fn level(
        &self,
        rules: &Rules,
        method: &Method,
        budget: &land_claims::LandBudget,
    ) -> Option<CutLevel> {
        let need = u64::from(method.cells_per_level?);
        let cells = match CutGround::named(&method.resource)? {
            CutGround::Forest => &self.forest,
            CutGround::Bog => &self.bog,
        };
        let own_fits = |own| {
            budget
                .terrains
                .get(&method.resource)
                .is_some_and(|claim| claim.can_extract(own))
        };
        let claim = plan_cuts(need, 1, own_fits, cells.iter().copied()).pop()?;
        let own_cells = claim.local_pm / u64::from(WHOLE_CELL_PM);
        if claim.cells.is_empty() {
            return Some(CutLevel {
                own_cells,
                claim: None,
                factor_pm: 1000,
            });
        }
        let (_, reach) = rules.outside_ground.reach_of(method)?;
        Some(CutLevel {
            own_cells,
            claim: Some(claim.saved()?),
            factor_pm: claim.factor_pm(reach.half_m),
        })
    }

    /// Nobody else can have these cells any more.
    pub(super) fn hold(&mut self, claim: &SavedOreClaim) {
        for cells in [&mut self.forest, &mut self.bog] {
            cells.retain(|cell| {
                u32::try_from(cell.index).is_ok_and(|cell| !claim.cells.contains(&cell))
            });
        }
    }

    fn take(
        &mut self,
        method: &Method,
        level: &CutLevel,
        budget: &mut land_claims::LandBudget,
    ) -> Result<(), DataError> {
        if level.own_cells > 0 {
            budget.claim_extraction(&method.resource, level.own_cells)?;
        }
        if let Some(claim) = &level.claim {
            self.hold(claim);
        }
        Ok(())
    }
}

/// Whether water lies between a place and the land it cuts on, and so its own forest too: it gets no camp by need until
/// its people have boats (CK-740).
pub(super) fn across_the_water(land: &LandCounts) -> bool {
    land.ore_reach
        .as_ref()
        .is_some_and(|place| place.piece.is_none())
}

/// Who would own a camp by need: the place's peasants, or without any its clergy, or else its nobles. None where
/// nobody owns it or nobody could fell, with no peasant and no labourer of working age.
pub(super) fn camp_owner(pops: &[PopState], nobles: u64) -> Option<&'static str> {
    let any = |kind: &str| {
        pops.iter()
            .any(|pop| pop.kind == kind && pop.workers + pop.dependents > 0)
    };
    let fells = pops
        .iter()
        .any(|pop| ["peasant", "labourer"].contains(&pop.kind.as_str()) && pop.workers > 0);
    if !fells {
        None
    } else if any("peasant") {
        Some("peasant")
    } else if any("clergy") {
        Some("religious")
    } else {
        (nobles > 0).then_some("noble")
    }
}

/// A place's levels of woodcutting by need.
pub(super) struct CampsByNeed<'a> {
    pub(super) rules: &'a Rules,
    pub(super) quality_pm: &'a crate::FarmlandQuality,
    pub(super) calendar: (u16, u8),
}

impl CampsByNeed<'_> {
    fn camp(&self) -> Result<(&BuildingType, &Method), DataError> {
        self.rules
            .buildings
            .iter()
            .find(|item| item.id == "lumber_camp")
            .and_then(|camp| Some((camp, camp.methods.first()?)))
            .ok_or_else(|| missing_data("buildings.lumber_camp".into(), "definition is missing"))
    }

    /// What the start credits one level with: its yearly output at its factor.
    fn output(&self, factor_pm: u16) -> Result<LevelOutput, DataError> {
        let (camp, method) = self.camp()?;
        let mut output = direct_output(
            self.rules,
            camp,
            method,
            Some(&method.resource),
            self.quality_pm,
        )?;
        for (_, units) in &mut output {
            *units = carried(*units, factor_pm);
        }
        Ok(output)
    }

    /// The fuel of the levels that could make their claims now, one after another, up to `lacking`. It claims nothing.
    pub(super) fn wood_in_reach(
        &self,
        free: &FreeGround,
        budget: &land_claims::LandBudget,
        lacking: u128,
    ) -> Result<u128, DataError> {
        if lacking == 0 {
            return Ok(0);
        }
        let (_, method) = self.camp()?;
        let (mut free, mut budget) = (free.clone(), budget.clone());
        let mut wood = 0_u128;
        while wood < lacking {
            let Some(level) = free.level(self.rules, method, &budget) else {
                break;
            };
            free.take(method, &level, &mut budget)?;
            let credit = StartDemand::fuel_credit(self.rules, &self.output(level.factor_pm)?);
            if credit == 0 {
                break;
            }
            wood = wood.saturating_add(credit);
        }
        Ok(wood)
    }

    /// Add levels to the place's `camp`, or to a new one, one at a time until the year's fuel is met or no full claim
    /// can be made. None when no level was placed and there was no camp.
    pub(super) fn place(
        &self,
        camp: Option<BuildingAssignment>,
        free: &mut FreeGround,
        budget: &mut land_claims::LandBudget,
        demand: &mut StartDemand,
    ) -> Result<Option<BuildingAssignment>, DataError> {
        if demand.fuel_lacking() == 0 {
            return Ok(camp);
        }
        let (definition, method) = self.camp()?;
        let overflow = || missing_data("buildings.lumber_camp".into(), "level count overflow");
        let mut assignment = camp;
        while demand.fuel_lacking() > 0 {
            let Some(level) = free.level(self.rules, method, budget) else {
                break;
            };
            let output = self.output(level.factor_pm)?;
            if StartDemand::fuel_credit(self.rules, &output) == 0 {
                break;
            }
            free.take(method, &level, budget)?;
            demand.provide(self.rules, &output);
            let camp = assignment.get_or_insert_with(|| BuildingAssignment {
                method_levels: vec![0; definition.methods.len()],
                level_records: Vec::new(),
                method_suitability: Vec::new(),
                herd_grazing_sums: Vec::new(),
                used_land: 0,
                used_sea: 0,
                used_units: 0,
                output: std::collections::BTreeMap::new(),
                cut_for_room: None,
            });
            let mut record = opening_level(
                camp.level_records.len(),
                0,
                Some(method.resource.clone()),
                seasonal_accounts(self.rules, definition, method),
            )?;
            record.ore_claim = level.claim;
            record.ore_factor_pm = level.factor_pm;
            camp.level_records.push(record);
            camp.method_levels[0] += 1;
            camp.used_units = camp
                .used_units
                .checked_add(method.size_units)
                .ok_or_else(overflow)?;
        }
        if let Some(camp) = &mut assignment {
            (camp.method_suitability, camp.herd_grazing_sums) =
                derive_level_sums(self.rules, definition, &camp.level_records)?;
            camp.output = opening_output_for_records(
                self.rules,
                definition,
                &camp.level_records,
                None,
                self.calendar,
                self.quality_pm,
            )?;
        }
        Ok(assignment)
    }
}

#[cfg(test)]
#[path = "opening_free_ground/tests.rs"]
mod tests;
