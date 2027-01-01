//! Sex-aware monthly hiring from anonymous unemployed adults.

use crate::{
    DataError, PlaceState, ProductionJob, Rules, SexCounts, missing_data,
    population::{Population, Sex, Stage},
};
use rayon::prelude::*;

fn fail() -> DataError {
    missing_data(
        "employment.hiring".into(),
        "invalid census, job, or hiring input",
    )
}

/// The sex and source chosen for one hire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    /// Called sex or the allowed fallback.
    pub sex: Sex,
    /// Source order: quitter, unemployed, then movement.
    pub source: usize,
    /// The share used to update the carry after a called-sex hire.
    pub women_share: u16,
}

/// Choose one hire across quitter, unemployed and movement pools, without advancing the carry.
/// `room` holds the job's remaining sex-capacity slots.
#[must_use]
pub fn choose(
    carry: &crate::population::HireCarry,
    target: Option<u16>,
    pass: u8,
    pools: &[SexCounts; 3],
    room: &SexCounts,
) -> Option<Choice> {
    if !(1..=2).contains(&pass)
        || target.is_some_and(|value| value > 1000)
        || (pass == 1 && target.is_none())
    {
        return None;
    }
    let women = pools
        .iter()
        .map(|pool| u128::from(pool.women))
        .sum::<u128>()
        * u128::from(room.women > 0);
    let men =
        pools.iter().map(|pool| u128::from(pool.men)).sum::<u128>() * u128::from(room.men > 0);
    let total = women + men;
    if total == 0 {
        return None;
    }
    let share = if let Some(target) = target {
        target
    } else {
        u16::try_from(women * 1000 / total).ok()?
    };
    let called = carry.called(share)?;
    let allowed = |sex| {
        if sex == Sex::Woman {
            women > 0
        } else {
            men > 0
        }
    };
    let other = if called == Sex::Woman {
        Sex::Man
    } else {
        Sex::Woman
    };
    let sex = if allowed(called) {
        called
    } else if pass == 2 && allowed(other) {
        other
    } else {
        return None;
    };
    let source = pools.iter().position(|pool| {
        if sex == Sex::Woman {
            pool.women > 0
        } else {
            pool.men > 0
        }
    })?;
    Some(Choice {
        sex,
        source,
        women_share: share,
    })
}

pub(crate) mod monthly;
mod movement;
mod owners_back;
mod quitters;
mod tiers;
mod turn;
mod unemployed;
#[cfg(test)]
pub(crate) use monthly::monthly_phase_traced;
pub use monthly::{FillInputs, FillPlacement, MonthlyInputs, fill_places, monthly_phase};
pub use movement::{
    HireSource, MovementInputs, MovementPool, NextHire, NextInputs, movement_candidates, next_hire,
};
pub use quitters::{Quitter, QuitterInputs, move_quitter, quitter_surplus, quitters};
use tiers::HireTiers;
use turn::run_turn_inner;
pub use turn::{CommitInputs, TurnInputs, TurnResult, commit_hire, run_turn};
pub use unemployed::Idle;
pub use unemployed::most_idle;
pub use unemployed::{UnemployedPool, hire_unemployed, unemployed_pools, unemployed_turn};

#[cfg(test)]
mod tests;
