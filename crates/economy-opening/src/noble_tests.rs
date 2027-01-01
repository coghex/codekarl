//! CK-359 (characters P1): the noble pop, the demesne and the rent on owned living space.

use std::{collections::BTreeMap, path::Path};

use ck_sim::Date;

use super::*;
use crate::fixtures::nobles::*;

// ---------------------------------------------------------------- start fixtures

fn fort(land: LandCounts) -> [StartLocation; 1] {
    [StartLocation {
        id: "fort".to_owned(),
        kind: "ringfort".to_owned(),
        size: 1,
        latitude_e4: 530_000,
        land,
    }]
}

pub(super) fn start(
    rules: &Rules,
    data: &ScenarioEconomy,
    land: LandCounts,
) -> Result<(EconomyState, Vec<String>), DataError> {
    let (mut state, report) = starting_state(rules, data, &fort(land), 9)?;
    give_food(rules, &mut state);
    Ok((state, report))
}

/// The same start as the builder leaves it, before peasants take a monastery's empty places (CK-707) and the replayed year.
pub(super) fn built(
    rules: &Rules,
    data: &ScenarioEconomy,
    land: LandCounts,
) -> Result<(EconomyState, Vec<String>), DataError> {
    let first = Date {
        year: 1,
        month: 9,
        day: 1,
        hour: 0,
    };
    let (mut state, report) =
        build_structural_state(rules, data, &fort(land), first, 0, &BTreeMap::new())?;
    give_food(rules, &mut state);
    Ok((state, report))
}

mod household;
mod opening;
mod production;
mod shipped_data;
