//! The replay uses the running game's local sea-catch mean.

use super::*;
use crate::{
    PlaceWaters, ScenarioEconomy, StartDefaults, StartLocation, complete_stage_a, fixtures::world,
};

fn fishery(rules: &Rules, waters: PlaceWaters) -> PlaceState {
    let mut local = empty_fixture(rules, farm(rules, &[("sea_fishing", 1)], "pasture"));
    local.id = "sea-fixture".into();
    local.waters = waters;
    local.buildings[0].level_records[0].ground = None;
    local.pops[0].clothing_state.balance_tenths = 0;
    local
}

fn sea_day(rules: &Rules, waters: PlaceWaters) -> [Ratio; 2] {
    let local = fishery(rules, waters);
    let day = date(768, 7, 1, 0);
    let mut production = Production::new(rules, &local, day).unwrap();
    let land = LandCounts {
        sea: 1,
        ..LandCounts::default()
    };
    let emitted = production
        .day(rules, &local.buildings[0], &land, 0, day)
        .unwrap();
    let sea = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|m| m.id == "sea_fishing")
        .unwrap();
    ["white_fish", "oily_fish"].map(|id| {
        let g = good(rules, id);
        Ratio::from(emitted[g]) + &production.carry[0][sea][g]
    })
}

#[test]
fn one_replayed_sea_day_matches_the_local_table_mean() {
    let rules = shipped();
    let default = sea_day(&rules, PlaceWaters::default());
    assert_eq!(
        default,
        [
            Ratio::from_unsigned(37_458 * 160, 1000 * 31),
            Ratio::from_unsigned(6_189 * 200, 1000 * 31),
        ]
    );
    assert!(default.iter().all(|value| value > &Ratio::ZERO));

    let lower_share = sea_day(
        &rules,
        PlaceWaters {
            oily_share_pm: 200,
            ..PlaceWaters::default()
        },
    );
    assert_eq!(lower_share[0], &default[0] * Ratio::from_unsigned(8, 7));

    let abundant = sea_day(
        &rules,
        PlaceWaters {
            abundance_pm: 1500,
            ..PlaceWaters::default()
        },
    );
    assert_eq!(abundant[1], &default[1] * Ratio::from_unsigned(3, 2));
}

#[test]
fn replay_checks_waters_once_and_stage_a_refusal_is_atomic() {
    let rules = shipped();
    let day = date(768, 7, 1, 0);
    for (share, abundance) in [(1001, 1000), (300, 49), (300, 2001)] {
        let local = fishery(
            &rules,
            PlaceWaters {
                oily_share_pm: share,
                abundance_pm: abundance,
                ..PlaceWaters::default()
            },
        );
        let Err(error) = Production::new(&rules, &local, day) else {
            panic!("invalid waters accepted");
        };
        assert!(
            error.problem.contains("sea-fixture") && error.problem.contains("water"),
            "{error}"
        );
    }
    for (share, abundance) in [(0, 1000), (1000, 1000), (300, 50), (300, 2000)] {
        let values = sea_day(
            &rules,
            PlaceWaters {
                oily_share_pm: share,
                abundance_pm: abundance,
                rough_pm: Vec::new(),
            },
        );
        if share == 1000 {
            assert_eq!(values[0], Ratio::ZERO);
        } else {
            assert!(values[0] > Ratio::ZERO);
        }
        if share == 0 {
            assert_eq!(values[1], Ratio::ZERO);
        } else {
            assert!(values[1] > Ratio::ZERO);
        }
    }

    let local = fishery(
        &rules,
        PlaceWaters {
            oily_share_pm: 1001,
            ..PlaceWaters::default()
        },
    );
    let mut state = world(vec![local]);
    let before = state.clone();
    let data = ScenarioEconomy {
        stone_built: Vec::new(),
        building_forms: BTreeMap::new(),
        defaults: BTreeMap::from([(
            "ringfort".into(),
            BTreeMap::from([(
                "1".into(),
                StartDefaults {
                    peasants: 1000,
                    clergy: 0,
                    labourers: 0,
                    farm_levels: 1,
                    monastery_levels: 0,
                    storehouse_levels: 0,
                    wright_levels: 0,
                },
            )]),
        )]),
        places: BTreeMap::new(),
        nobles: BTreeMap::new(),
        horses_always: Vec::new(),
        opening_contracts: Vec::new(),
    };
    let starts = [StartLocation {
        id: "sea-fixture".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            sea: 1,
            ..LandCounts::default()
        },
    }];
    let error = complete_stage_a(
        &rules,
        &data,
        &starts,
        day,
        &crate::OpeningPeople::unnamed(0),
        &mut state,
    )
    .unwrap_err();
    assert!(
        error.problem.contains("sea-fixture") && error.problem.contains("water"),
        "{error}"
    );
    assert_eq!(state, before);
}
