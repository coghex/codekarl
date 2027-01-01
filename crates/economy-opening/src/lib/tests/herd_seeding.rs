//! Tests for herd seeding.

use super::*;

#[test]
fn starting_crop_levels_do_not_create_herds() {
    let mut rules = tiny_rules();
    install_fixture_herds(&mut rules);
    rules.herd_opening.spread = [1000, 1000];
    rules.herd_opening.keep_pm = 1000;
    let mut data = tiny_start_data();
    let defaults = data
        .defaults
        .get_mut("ringfort")
        .unwrap()
        .get_mut("1")
        .unwrap();
    defaults.farm_levels = 2;
    let location = StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    let mut one = data.clone();
    one.defaults
        .get_mut("ringfort")
        .unwrap()
        .get_mut("1")
        .unwrap()
        .farm_levels = 1;
    let (single, _) = starting_state(&rules, &one, std::slice::from_ref(&location), 10).unwrap();
    let single_farm = single.places[0]
        .buildings
        .iter()
        .find(|building| building.kind == "farm")
        .unwrap();
    assert_eq!(single_farm.herds, [0, 0, 0]);
    let (state, _) = starting_state(&rules, &data, std::slice::from_ref(&location), 10).unwrap();
    let farm = state.places[0]
        .buildings
        .iter()
        .find(|building| building.kind == "farm")
        .unwrap();
    assert_eq!(farm.method_levels, [2]);
    assert_eq!(farm.herds, [0, 0, 0]);
    let mut half = rules.clone();
    half.herd_start_share = [1, 2];
    let (state, _) = starting_state(&half, &data, std::slice::from_ref(&location), 10).unwrap();
    let farm = state.places[0]
        .buildings
        .iter()
        .find(|b| b.kind == "farm")
        .unwrap();
    assert_eq!(farm.herds, [0, 0, 0]);
}

#[test]
fn seeded_herds_follow_land_rank_and_stable_keys() {
    let mut rules = shipped_rules();
    rules.herd_opening.spread = [1000, 1000];
    rules.herd_opening.keep_pm = 1000;
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let demesne = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    let pasture = vec![1000, 400, 1000, 1000];
    let forest = vec![300, 400, 300, 300];
    let levels = |b: &BuildingType| {
        let mut v = vec![0; b.methods.len()];
        v[b.methods
            .iter()
            .position(|method| method.herding.as_deref() == Some("cattle"))
            .unwrap()] = 1;
        v
    };
    let one = opening_herds(&rules, &levels(farm), farm, &pasture, 42, "a", 0, false).unwrap();
    assert_eq!(one[0], 16);
    assert_eq!(
        opening_herds(&rules, &levels(farm), farm, &forest, 42, "a", 0, false).unwrap()[0],
        3
    );
    assert_eq!(
        opening_herds(
            &rules,
            &levels(demesne),
            demesne,
            &pasture,
            42,
            "a",
            80,
            true
        )
        .unwrap()[0],
        25
    );
    rules.herd_opening.spread = [1, 1];
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    assert_eq!(
        opening_herds(&rules, &levels(farm), farm, &pasture, 42, "a", 0, false).unwrap()[0],
        1
    );
    rules.herd_opening.spread = [1500, 1500];
    let demesne = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    // The rank and spread together would exceed room, so the seed is capped at 25.
    assert_eq!(
        opening_herds(
            &rules,
            &levels(demesne),
            demesne,
            &pasture,
            42,
            "a",
            80,
            true
        )
        .unwrap()[0],
        25
    );
    rules.herd_opening.spread = [800, 1200];
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let mut ten_levels = levels(farm);
    ten_levels[farm
        .methods
        .iter()
        .position(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap()] = 10;
    let ten_grazing = [10_000, 4_000, 10_000, 10_000];
    let counts: std::collections::BTreeSet<_> = (0..10_000)
        .map(|seed| {
            opening_herds(&rules, &ten_levels, farm, &ten_grazing, seed, "a", 0, false).unwrap()[0]
        })
        .collect();
    assert!(counts.iter().all(|n| (133..=200).contains(n)));
    assert!(counts.contains(&133) && counts.contains(&200));
    assert_ne!(
        herd_draw(42, &["a", "farm", "cattle", "keep"]),
        herd_draw(42, &["a", "farm", "cattle", "spread"])
    );
}

#[test]
fn opening_draw_is_stable_and_chance_floors_negative_grazing() {
    let opening = HerdOpening::default();
    assert_eq!(horse_keep_chance(&opening, 20, 1100 / 3), 216);
    let rules = shipped_rules();
    let demesne = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    let mut levels = vec![0; demesne.methods.len()];
    let horses = demesne
        .methods
        .iter()
        .position(|method| method.herding.as_deref() == Some("horses"))
        .unwrap();
    levels[horses] = 3;
    let grazing = [3000, 1200, 3000, 1100];
    for (seed, draw, kept) in [(1531, 215, true), (1212, 216, false)] {
        assert_eq!(
            herd_draw(seed, &["a", "demesne", "horses", "keep"]) % 1000,
            draw
        );
        assert_eq!(draw < horse_keep_chance(&opening, 20, 1100 / 3), kept);
        let herds = opening_herds(&rules, &levels, demesne, &grazing, seed, "a", 20, kept).unwrap();
        assert_eq!(herds[3] > 0, kept, "draw {draw}");
    }
    assert_eq!(u64::midpoint(1000, 367), 683);
    assert_eq!(
        herd_draw(42, &["a", "farm", "cattle", "keep"]),
        11_894_029_966_652_781_520
    );
    assert_ne!(herd_draw(42, &["ab", "c"]), herd_draw(42, &["a", "bc"]));
}

#[test]
fn opening_draws_are_independent_of_species_order() {
    let rules = shipped_rules();
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let mut levels = vec![0; farm.methods.len()];
    for (index, method) in farm.methods.iter().enumerate() {
        if method.herding.is_some() {
            levels[index] = 1;
        }
    }
    let grazing = vec![1000, 400, 1000, 1000];
    let before = opening_herds(&rules, &levels, farm, &grazing, 42, "a", 0, false).unwrap();
    let mut reversed = rules.clone();
    reversed.herd_species.reverse();
    let mut reverse_grazing = grazing;
    reverse_grazing.reverse();
    let farm = reversed.buildings.iter().find(|b| b.id == "farm").unwrap();
    let mut after = opening_herds(
        &reversed,
        &levels,
        farm,
        &reverse_grazing,
        42,
        "a",
        0,
        false,
    )
    .unwrap();
    after.reverse();
    assert_eq!(before, after);
}

#[test]
fn seed_spreads_herds_and_named_seats_always_keep_horses() {
    let rules = shipped_rules();
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let demesne = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    let levels = |b: &BuildingType| {
        let mut v = vec![0; b.methods.len()];
        for (index, method) in b.methods.iter().enumerate() {
            if method.herding.is_some() {
                v[index] = 1;
            }
        }
        v
    };
    let grazing = [300, 400, 300, 300];
    let mut horse_presence = std::collections::BTreeSet::new();
    let mut pig_presence = std::collections::BTreeSet::new();
    let mut starts = std::collections::BTreeSet::new();
    for seed in 0..100 {
        let a = opening_herds(&rules, &levels(farm), farm, &grazing, seed, "a", 0, false).unwrap();
        let b = opening_herds(&rules, &levels(farm), farm, &grazing, seed, "b", 0, false).unwrap();
        assert!(a[0] > 0 && b[0] > 0);
        assert_eq!(
            b,
            opening_herds(&rules, &levels(farm), farm, &grazing, seed, "b", 0, false).unwrap()
        );
        starts.insert(a.clone());
        pig_presence.insert(a[1] > 0);
        let royal = opening_herds(
            &rules,
            &levels(demesne),
            demesne,
            &grazing,
            seed,
            "a",
            20,
            true,
        )
        .unwrap();
        let keeps_horses = herd_draw(seed, &["a", "demesne", "horses", "keep"]) % 1000
            < horse_keep_chance(&rules.herd_opening, 20, 300);
        let ordinary = opening_herds(
            &rules,
            &levels(demesne),
            demesne,
            &grazing,
            seed,
            "a",
            20,
            keeps_horses,
        )
        .unwrap();
        assert!(royal[3] > 0);
        horse_presence.insert(ordinary[3] > 0);
    }
    assert!(starts.len() > 1);
    assert_eq!(pig_presence.len(), 2);
    assert_eq!(horse_presence.len(), 2);
}

#[test]
fn starting_herd_count_overflow_is_refused() {
    let mut rules = shipped_rules();
    let farm = &mut rules.buildings[0];
    farm.herds.get_mut("cattle").unwrap().maximum = u64::MAX;
    let error = herd_counts(&rules, &[2, 0], &rules.buildings[0]).unwrap_err();
    assert_eq!(error.entry, "buildings.farm.herds.cattle");
    assert!(error.problem.contains("overflow"));
}
