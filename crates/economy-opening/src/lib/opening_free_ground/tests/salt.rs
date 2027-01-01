//! CK-697: whether a place by the sea starts with salt pans, by where its wood comes from.

use super::*;

/// A place by the sea with so much own forest and own bog, and three camps' free forest 100 metres away.
fn coast(own_forest: u32, own_bog: u32) -> LandCounts {
    LandCounts {
        sea: 1,
        ..land(own_forest, own_bog, &[(100, Forest, 12)])
    }
}

/// The levels of the farm and of the camps at a start of `people` on `land`, by method, with their grounds.
fn started(
    rules: &Rules,
    people: StartOverride,
    land: &LandCounts,
) -> Vec<(String, Option<String>)> {
    let (state, _) = begin(rules, 6, &[("fort", people, land)]);
    let buildings = &state.places[0].buildings;
    let mut levels = Vec::new();
    for building in buildings {
        let methods = rules.buildings.iter().find(|def| def.id == building.kind);
        for record in &building.level_records {
            let method = &methods.unwrap().methods[record.method as usize];
            levels.push((method.id.clone(), record.ground.clone()));
        }
    }
    levels
}

fn count(levels: &[(String, Option<String>)], method: &str) -> usize {
    levels.iter().filter(|(id, _)| id == method).count()
}

#[test]
fn only_wood_that_is_already_provided_boils_salt() {
    let rules = rules(20);
    let of = |people, land| {
        let levels = started(&rules, people, &land);
        ["salt_boiling", "woodcutting", "turf_cutting"].map(|method| count(&levels, method))
    };
    // A listed camp cuts sixteen times the homes' year. A camp by need stands before the pick, on the place's own forest or
    // on free ground (CK-777, CK-794).
    assert_eq!(of(listed(1), coast(4, 0)), [1, 1, 0]);
    assert_eq!(of(people(100, 0, 0), coast(4, 0)), [1, 1, 0]);
    assert_eq!(of(people(100, 0, 0), coast(0, 0)), [1, 1, 0]);
    // Turf to spare for many levels holds no salt, with or without that forest.
    assert_eq!(of(people(100, 0, 0), coast(0, 20)), [0, 0, 1]);
    let mut bare = land(0, 20, &[]);
    bare.sea = 1;
    assert_eq!(of(people(100, 0, 0), bare), [0, 0, 1]);
}

#[test]
fn the_herds_and_shearers_are_those_of_a_start_without_salt() {
    let mut place = listed(1);
    place.farm_units = Some(32);
    let levels = started(&all_adults(rules(20)), place, &coast(4, 0));
    assert_eq!(count(&levels, "salt_boiling"), 1);
    let kept = levels
        .into_iter()
        .filter(|(method, _)| {
            method.contains("herding") || ["milking", "shearing"].contains(&&**method)
        })
        .collect::<Vec<_>>();
    let grazing = |id: &str| (id.to_owned(), Some("pasture".to_owned()));
    let plain = |id: &str| (id.to_owned(), None);
    // As batch 24, which placed no salt pans, has them on the same ground.
    assert_eq!(
        kept,
        [
            grazing("sheep_herding"),
            plain("milking"),
            grazing("cattle_herding"),
            plain("milking"),
            grazing("cattle_herding"),
            grazing("cattle_herding"),
            plain("milking"),
            plain("shearing"),
        ]
    );
}
