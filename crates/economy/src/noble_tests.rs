//! CK-359 (characters P1): the noble pop, the demesne and the rent on owned living space.

use std::{collections::BTreeMap, path::Path};

use ck_sim::{Canonical, Date, days_in_month};

use super::*;

// ---------------------------------------------------------------- start fixtures

pub(super) fn pasture(cells: u32, fertility_each: u64) -> LandCounts {
    LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), cells)]),
        fertility_pm: BTreeMap::from([("pasture".to_owned(), u64::from(cells) * fertility_each)]),
        fertile_cells: cells,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".to_owned(), cells)]),
        sea: 0,
        ..Default::default()
    }
}

/// One ringfort `fort` with 100 peasants and the given labourers, monastery and farm levels.
pub(super) fn start_data(
    noble: Option<NobleStart>,
    labourers: u64,
    monastery_levels: u32,
    farm_levels: u32,
) -> ScenarioEconomy {
    ScenarioEconomy {
        building_forms: BTreeMap::new(),
        stone_built: Vec::new(),
        horses_always: Vec::new(),
        defaults: BTreeMap::from([(
            "ringfort".to_owned(),
            BTreeMap::from([(
                "1".to_owned(),
                StartDefaults {
                    peasants: 100,
                    clergy: 0,
                    labourers,
                    farm_levels,
                    monastery_levels,
                    storehouse_levels: 0,
                    wright_levels: 0,
                },
            )]),
        )]),
        places: BTreeMap::from([(
            "fort".to_owned(),
            StartOverride {
                culture: Some("ulaid".to_owned()),
                religion: Some("christianity".to_owned()),
                clergy_religion: Some("christianity".to_owned()),
                ..StartOverride::default()
            },
        )]),
        nobles: noble
            .into_iter()
            .map(|noble| ("fort".to_owned(), noble))
            .collect(),
        opening_contracts: Vec::new(),
    }
}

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

fn give_food(rules: &Rules, state: &mut EconomyState) {
    let oats = good(rules, "oats");
    let milk = good(rules, "cow_milk");
    for place in &mut state.places {
        for pop in &mut place.pops {
            let heads = pop.workers + pop.dependents;
            pop.stock[oats] = heads * 3;
            pop.stock[milk] = heads;
        }
        for building in &mut place.buildings {
            if matches!(
                building.kind.as_str(),
                "farm" | "monastery" | "nunnery" | "demesne"
            ) {
                building.stock[oats] = 2;
            }
        }
    }
}

pub(super) fn building_index(place: &PlaceState, kind: &str) -> usize {
    place
        .buildings
        .iter()
        .position(|item| item.kind == kind)
        .unwrap()
}

mod household;
mod housing;
mod opening;
mod production;
mod rent;
mod shipped_data;
mod support;

use support::{
    Tenant, building, building_state, good, house, kind_index, ordinary_positions, paid_and_short,
    pay_rent, place_of, rent_rules, rules, rules_with_small_housing,
};
