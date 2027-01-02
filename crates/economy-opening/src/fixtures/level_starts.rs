//! The real start of a place with mixed levels (CK-406).

use std::collections::BTreeMap;

use ck_economy::fixtures::good_at;
use ck_economy::{EconomyState, LandCounts, Rules};

use crate::{
    NobleStart, ScenarioEconomy, StartDefaults, StartLocation, StartOverride, starting_state,
};

// ---------------------------------------------------------------- CK-406: two years of the real start, day by day

/// The real start of one place on mixed ground, with its farm, monastery, demesne and storehouse, and its pops partly staffed.
pub fn levels_witness_state(rules: &Rules) -> EconomyState {
    let data = ScenarioEconomy {
        building_forms: BTreeMap::new(),
        stone_built: Vec::new(),
        horses_always: Vec::new(),
        defaults: BTreeMap::from([(
            "ringfort".to_owned(),
            BTreeMap::from([(
                "1".to_owned(),
                StartDefaults {
                    peasants: 1500,
                    clergy: 24,
                    labourers: 0,
                    farm_levels: 12,
                    monastery_levels: 6,
                    storehouse_levels: 3,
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
        nobles: BTreeMap::from([(
            "fort".to_owned(),
            NobleStart {
                culture: "ulaid".to_owned(),
                religion: "christianity".to_owned(),
                people: 40,
                demesne_levels: 4,
            },
        )]),
        opening_contracts: Vec::new(),
    };
    let cells = |terrain: &str| (terrain.to_owned(), 300_u32);
    let fertility = |terrain: &str| (terrain.to_owned(), 300_000_u64);
    let (mut state, _) = starting_state(
        rules,
        &data,
        &[StartLocation {
            id: "fort".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts {
                land_cells: BTreeMap::from([cells("pasture"), cells("forest"), cells("bog")]),
                fertility_pm: BTreeMap::from([
                    fertility("pasture"),
                    fertility("forest"),
                    fertility("bog"),
                ]),
                fertile_cells: 900,
                fertile_cells_by_terrain: BTreeMap::new(),
                sea: 300,
                ..Default::default()
            },
        }],
        9,
    )
    .unwrap();
    for place in &mut state.places {
        for pop in &mut place.pops {
            let heads = pop.workers + pop.dependents;
            pop.stock[good_at(rules, "oats")] = heads * 30;
            pop.stock[good_at(rules, "cow_milk")] = heads * 4;
        }
        for building in &mut place.buildings {
            if matches!(
                building.kind.as_str(),
                "farm" | "monastery" | "nunnery" | "demesne"
            ) {
                building.stock[good_at(rules, "oats")] = 20;
            }
        }
    }
    // Partly staffed: every building has half of the workers its start gave it.
    for place in &mut state.places {
        for (index, building) in place.buildings.iter_mut().enumerate() {
            for (slot, employment) in building.employment.iter_mut().enumerate() {
                for workers in employment.jobs.values_mut() {
                    *workers /= 2;
                }
                employment.jobs.retain(|_, workers| *workers > 0);
                employment.workers = employment.jobs.values().sum();
                place.pops[slot].employment[index] = employment.clone();
            }
        }
    }
    state
}
