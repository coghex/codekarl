//! What a place's own ground gives, by the shipped rules.

use super::*;
use ck_sim::Canonical as _;

/// Land with these cells of a kind, amounts of a material and fertility of a terrain.
fn land(cells: &[(&str, u32)], materials: &[&str], fertile: &[&str]) -> LandCounts {
    let own = |id: &str| id.to_owned();
    LandCounts {
        land_cells: cells.iter().map(|&(id, count)| (own(id), count)).collect(),
        material_pm: materials.iter().map(|id| (own(id), 1000)).collect(),
        fertility_pm: fertile.iter().map(|id| (own(id), 1)).collect(),
        ..LandCounts::default()
    }
}

fn found(land: &LandCounts) -> (bool, bool) {
    let local = LocalTools::of(&crate::fixtures::shipped(), land);
    assert_eq!(local.both(), local.stone && local.wood);
    (local.stone, local.wood)
}

#[test]
fn any_ground_that_can_be_dug_for_stone_gives_a_stone() {
    for material in ["fieldstone", "quality_stone", "limestone"] {
        // The few sticks beside a quarry are not counted: a method dug by the day yields its dug good alone.
        assert_eq!(found(&land(&[], &[material], &[])), (true, false));
    }
    for material in ["clay", "iron_ore"] {
        assert_eq!(found(&land(&[], &[material], &[])), (false, false));
    }
}

#[test]
fn a_wood_a_bog_a_field_or_a_shore_gives_a_stick() {
    // Every one is less than a level needs, and all but the wood have only brushwood.
    for cells in [("forest", 1), ("bog", 1)] {
        assert_eq!(found(&land(&[cells], &[], &[])), (false, true));
    }
    for terrain in ["pasture", "marsh", "mountain"] {
        assert_eq!(found(&land(&[], &[], &[terrain])), (false, true));
        // Without fertile ground nothing grows there.
        assert_eq!(found(&land(&[(terrain, 5)], &[], &[])), (false, false));
    }
    let shore = LandCounts {
        shore: 1,
        ..LandCounts::default()
    };
    assert_eq!(found(&shore), (false, true));
    let sea = LandCounts {
        sea: 9,
        lake: 9,
        ..LandCounts::default()
    };
    assert_eq!(found(&sea), (false, false));
}

#[test]
fn every_building_of_a_place_has_the_answer_of_its_own_land_each_time() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    for _ in 0..2 {
        crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    }
    let id = place.id.clone();
    let mut state = crate::fixtures::world(vec![place]);
    let both = |state: &EconomyState| {
        let farms = state.places[0].buildings.iter();
        farms
            .map(|farm| farm.local_tools.both())
            .collect::<Vec<_>>()
    };
    let lands = BTreeMap::from([(id.clone(), crate::fixtures::stony_wood())]);
    fill(&rules, &lands, &mut state);
    assert_eq!(both(&state), [true, true]);
    // The answer follows the land and the rules, and a place without land has neither.
    let mut sterile = rules.clone();
    for values in sterile.suitability.values_mut() {
        for value in values.values_mut() {
            *value = 0;
        }
    }
    fill(&sterile, &lands, &mut state);
    assert_eq!(both(&state), [false, false]);
    fill(&rules, &lands, &mut state);
    fill(&rules, &BTreeMap::new(), &mut state);
    assert_eq!(both(&state), [false, false]);
    // It is not saved.
    let without = state.to_bytes().unwrap();
    fill(&rules, &lands, &mut state);
    assert_eq!(state.to_bytes().unwrap(), without);
    let loaded = EconomyState::from_bytes(&without).unwrap();
    assert_eq!(both(&loaded), [false, false]);
}
