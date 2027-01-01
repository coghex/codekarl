//! The jobs of a place that an operation took somebody from.

use std::collections::{BTreeMap, BTreeSet};

use crate::{BuildingState, PlaceState, population::EmploymentChoice};

/// The jobs of a place that an operation took somebody from. Those that are empty when it commits are filled together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LostJobs(pub(crate) BTreeMap<usize, BTreeSet<String>>);

impl LostJobs {
    /// One job of a building.
    pub(crate) fn add(&mut self, building: usize, job: String) {
        self.0.entry(building).or_default().insert(job);
    }

    /// The job, if any, of somebody who died, aged or fell ill for good.
    pub(crate) fn add_choice(&mut self, choice: EmploymentChoice) {
        if let EmploymentChoice::Job { building, job } = choice
            && let Ok(building) = usize::try_from(building)
        {
            self.add(building, job);
        }
    }

    /// Also those of another step of the same operation.
    pub(crate) fn join(&mut self, other: Self) {
        for (building, jobs) in other.0 {
            self.0.entry(building).or_default().extend(jobs);
        }
    }

    /// The jobs that had somebody before an operation and have nobody after it.
    pub(crate) fn between(before: &PlaceState, after: &PlaceState) -> Self {
        let mut lost = Self::default();
        for (index, (old, new)) in before.buildings.iter().zip(&after.buildings).enumerate() {
            if old.employment == new.employment {
                continue;
            }
            for job in occupied(old).difference(&occupied(new)) {
                lost.add(index, (*job).clone());
            }
        }
        lost
    }
}

/// The jobs of a building that somebody holds, at home or away.
pub(crate) fn occupied(building: &BuildingState) -> BTreeSet<&String> {
    let entries = building.employment.iter().flat_map(|entry| &entry.jobs);
    entries
        .filter(|(_, count)| **count > 0)
        .map(|(job, _)| job)
        .collect()
}
