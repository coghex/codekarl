//! Tests for herd opening.

use super::*;

#[test]
fn herding_candidates_require_fertility_even_on_forest() {
    let mut rules = shipped_rules();
    let farm = &mut rules.buildings[0];
    let mut pigs = farm.methods[0].clone();
    pigs.id = "pig_keeping".into();
    pigs.resource = "forest".into();
    pigs.cells_per_level = None;
    pigs.herding = Some("pigs".into());
    pigs.herding_terrain = vec!["forest".into()];
    pigs.herding_land_size = Some(2);
    pigs.producer = Some("peasant_labour".into());
    pigs.annual_output.clear();
    pigs.score_share_pm.clear();
    pigs.size_units = 1;
    let pig_index = farm.methods.len();
    farm.methods.push(pigs);
    let land = LandCounts {
        land_cells: BTreeMap::from([("forest".into(), 2)]),
        fertility_pm: BTreeMap::from([("forest".into(), 0)]),
        fertile_cells: 0,
        fertile_cells_by_terrain: BTreeMap::new(),
        sea: 0,
        ..Default::default()
    };
    let budget = land_claims::LandBudget::new(&land);
    let candidates = level_candidates(
        &rules,
        &rules.buildings[0],
        &land,
        0,
        &FarmlandQuality::uniform(550),
        &vec![0; rules.buildings[0].methods.len()],
        Some(&budget),
        1,
        &[],
        None,
        (1, 1),
        None,
    )
    .unwrap();
    assert!(
        !candidates
            .iter()
            .any(|candidate| candidate.index == pig_index)
    );
    let mut fertile = land.clone();
    fertile.fertility_pm.insert("forest".into(), 2000);
    let budget = land_claims::LandBudget::new(&fertile);
    let candidates = level_candidates(
        &rules,
        &rules.buildings[0],
        &fertile,
        0,
        &FarmlandQuality::uniform(550),
        &vec![0; rules.buildings[0].methods.len()],
        Some(&budget),
        1,
        &[],
        None,
        (1, 1),
        None,
    )
    .unwrap();
    assert!(
        candidates
            .iter()
            .any(|candidate| candidate.index == pig_index
                && candidate.terrain.as_deref() == Some("forest"))
    );
    let excluded = std::collections::BTreeSet::from(["pigs".to_owned()]);
    let candidates = level_candidates(
        &rules,
        &rules.buildings[0],
        &fertile,
        0,
        &FarmlandQuality::uniform(550),
        &vec![0; rules.buildings[0].methods.len()],
        Some(&budget),
        1,
        &[],
        None,
        (1, 1),
        Some(&excluded),
    )
    .unwrap();
    assert!(
        !candidates
            .iter()
            .any(|candidate| candidate.index == pig_index)
    );
}

#[test]
fn opening_fleece_uses_the_month_before_the_first_payday() {
    for (month, hour, season, expected) in [
        (1, 0, &[6][..], 50_000),
        (7, 0, &[6][..], 110_000),
        (7, 0, &[5, 6][..], 110_000),
        (1, 13, &[6][..], 60_000),
    ] {
        let date = Date {
            year: 768,
            month,
            day: 1,
            hour,
        };
        assert_eq!(
            opening_fleece_for_payday(10, first_payday_for_start(date), season).unwrap(),
            expected
        );
    }
}

/// The processors that would come with each herding level of a demesne of `ulaid` people with room for `units_left`
/// more units, when it holds `held` already.
fn herd_companions(held: &[&str], units_left: u32) -> BTreeMap<String, Vec<String>> {
    let rules = shipped_rules();
    let demesne = rules
        .buildings
        .iter()
        .find(|building| building.id == "demesne")
        .unwrap();
    let ground = ["pasture", "forest"];
    let land = LandCounts {
        land_cells: ground.map(|id| (id.to_owned(), 100)).into(),
        fertility_pm: ground.map(|id| (id.to_owned(), 100_000)).into(),
        fertile_cells: 200,
        fertile_cells_by_terrain: ground.map(|id| (id.to_owned(), 100)).into(),
        ..Default::default()
    };
    let mut assigned = vec![0; demesne.methods.len()];
    let records = held
        .iter()
        .zip(0..)
        .map(|(id, number)| {
            let method = demesne.methods.iter().position(|m| m.id == *id).unwrap();
            assigned[method] += 1;
            let ground = demesne.methods[method].herding.is_some();
            opening_level_selection::opening_level(
                number,
                method,
                ground.then(|| "pasture".to_owned()),
                BTreeMap::new(),
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    level_candidates(
        &rules,
        demesne,
        &land,
        0,
        &FarmlandQuality::uniform(1000),
        &assigned,
        Some(&land_claims::LandBudget::new(&land)),
        units_left,
        &records,
        Some("ulaid"),
        (768, 10),
        None,
    )
    .unwrap()
    .into_iter()
    .filter(|candidate| demesne.methods[candidate.index].herding.is_some())
    .map(|candidate| {
        let id = |method: &usize| demesne.methods[*method].id.clone();
        let companions = candidate.accompanies.iter().map(id).collect();
        (id(&candidate.index), companions)
    })
    .collect()
}

#[test]
fn a_butcher_comes_only_with_a_herd_worth_butchering() {
    // By the opening's own projection a cow or a sheep is worth no more dead than alive, and a pig is.
    let companions = herd_companions(&[], 5);
    assert_eq!(companions["cattle_herding"], ["milking"]);
    assert_eq!(companions["pig_keeping"], ["butchering"]);
}

#[test]
fn a_butcher_left_out_beside_cattle_comes_with_a_later_pig_herd() {
    let companions = herd_companions(&["cattle_herding", "milking"], 5);
    assert!(companions["cattle_herding"].is_empty());
    assert_eq!(companions["pig_keeping"], ["butchering"]);
}

#[test]
fn milking_takes_the_one_unit_an_idle_butcher_would_have_had() {
    let companions = herd_companions(&[], 2);
    assert_eq!(companions["cattle_herding"], ["milking"]);
}
