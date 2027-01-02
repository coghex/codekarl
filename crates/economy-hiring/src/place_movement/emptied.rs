//! The pops that a step's moves will empty.

use std::collections::{BTreeMap, btree_map::Entry};

use super::{StagedLedger, fail};
use crate::{
    DataError, PlaceState, Rules,
    population::{Population, Sex, Stage},
};

/// The people of a pop, by sex and stage, who are at home and have no work, without the named.
pub(super) fn free_at_home(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    named: &Population,
) -> Result<[u64; 10], DataError> {
    let cells = &place.pops.get(pop).ok_or_else(fail)?.cells;
    let home = place
        .trade
        .anonymous_at_home(pop, cells, named)
        .ok_or_else(fail)?;
    let rosters = crate::place_ageing::rosters(rules, place, pop).ok_or_else(fail)?;
    let mut free = [0_u64; 10];
    for (sex_index, sex) in [Sex::Man, Sex::Woman].into_iter().enumerate() {
        let employed = rosters[sex_index]
            .iter()
            .try_fold(0_u64, |n, row| n.checked_add(row.count))
            .ok_or_else(fail)?;
        for stage in [
            Stage::Infant,
            Stage::Child,
            Stage::Adult,
            Stage::Disabled,
            Stage::Elder,
        ] {
            let mut count = home.cell_count(sex, stage);
            if stage == Stage::Adult {
                count = count.checked_sub(employed).ok_or_else(fail)?;
            }
            free[crate::deaths::DeathPlans::index(sex, stage)] = count;
        }
    }
    Ok(free)
}

impl StagedLedger {
    /// The pops that everyone they had before the step will have left once it is settled. Who follows the primaries of each pair is
    /// reckoned as the settlement does it: the households that come into a pop meanwhile are never among them.
    pub(super) fn sources_to_empty(
        &self,
        rules: &Rules,
        economy: &crate::EconomyState,
        named: &[Vec<Population>],
    ) -> Result<Vec<(usize, usize)>, DataError> {
        let mut left = BTreeMap::new();
        for (&(_, _, place, pop), pair) in &self.pairs {
            let source = self.sources.get(&(place, pop)).ok_or_else(fail)?;
            if let Entry::Vacant(row) = left.entry((place, pop)) {
                let census = named.get(place).and_then(|pops| pops.get(pop));
                let state = economy.places.get(place).ok_or_else(fail)?;
                let free = free_at_home(rules, state, pop, census.ok_or_else(fail)?)?;
                let before = &source.snapshot.pop;
                let people = before.workers.checked_add(before.dependents);
                row.insert((free, people.ok_or_else(fail)?));
            }
            let (free, people) = left.get_mut(&(place, pop)).ok_or_else(fail)?;
            let household = crate::population_transfer::household(
                *free,
                pair.household_primaries,
                source.able_adults,
            )
            .ok_or_else(fail)?;
            let household = crate::population_transfer::cap_household(household, *free);
            for (cell, free) in free.iter_mut().enumerate() {
                *free = free.checked_sub(household[cell]).ok_or_else(fail)?;
                *people = people
                    .checked_sub(household[cell])
                    .and_then(|people| people.checked_sub(pair.primaries[cell]))
                    .ok_or_else(fail)?;
            }
        }
        let emptied = left.into_iter().filter(|(_, (_, people))| *people == 0);
        Ok(emptied.map(|(home, _)| home).collect())
    }
}
