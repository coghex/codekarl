//! Exact daily infectious-disease state transitions.

pub use crate::state_records::disease::DailyFlows;
pub use crate::state_records::disease::DiseaseCell;
pub use crate::state_records::disease::DiseaseStates;
pub use crate::state_records::disease::DiseaseTrack;
pub use crate::state_records::disease::FlowCarry;
pub use crate::state_records::disease::PlagueCell;
pub use crate::state_records::disease::PlagueTransition;
use ck_sim::exact_ratio::ExactRatio;
#[cfg(test)]
use ck_sim::{Canonical, Reader};
use num_bigint::BigInt;

/// Update introduction in millionths after the day's new infections.
/// An empty pop has no infections and keeps its existing value.
#[must_use]
pub fn introduction_after_infections(
    introduction: u32,
    infections: u64,
    people: u64,
) -> Option<u32> {
    if introduction > 1_000_000 || infections > people {
        return None;
    }
    if people == 0 {
        return Some(introduction);
    }
    let people = i128::from(people);
    let fraction = (i128::from(infections) * 2).min(people);
    let numerator = i128::from(1_000_000 - introduction) * fraction;
    let rise = (numerator + people / 2) / people;
    u32::try_from(i128::from(introduction) + rise).ok()
}

/// Blend resident and incoming introduction in millionths, weighted by people.
#[must_use]
pub fn blend_introduction(
    resident: u32,
    residents: u64,
    incoming: u32,
    movers: u64,
) -> Option<u32> {
    if resident > 1_000_000 || incoming > 1_000_000 {
        return None;
    }
    let total = i128::from(residents) + i128::from(movers);
    if total == 0 {
        return None;
    }
    let numerator =
        i128::from(resident) * i128::from(residents) + i128::from(incoming) * i128::from(movers);
    u32::try_from((numerator + total / 2) / total).ok()
}

mod factors;
mod opening;
pub use factors::{
    DailyFactors, daily_factors, daily_factors_precise, expectations, work_share_ppm,
};
#[cfg(test)]
use factors::{exact_fatal_share, one_plus_scaled};
pub use opening::{OpeningCell, OpeningDisease, opening_allocation, seed_opening, seed_place};

#[cfg(test)]
mod tests;
