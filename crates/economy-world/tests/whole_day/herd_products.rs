//! Whole days: herd products.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the fixture keeps its full state and assertions together"
)]
fn fourth_species_runs_its_lifecycle_and_ledger() {
    let mut rules = without_horses(shipped_rules());
    // The rations know only the shipped species.
    rules.animal_feed = stored_feed::AnimalFeed::default();
    let mut goat = rules
        .goods
        .iter()
        .find(|good| good.id == "cattle")
        .unwrap()
        .clone();
    goat.id = "goats".into();
    rules.goods.push(goat);
    rules.herd_species.push(HerdSpecies {
        head_per_herder: 40,
        carcass_units: 6,
        shearing_months: Vec::new(),
        animal: "goats".into(),
        manure_bundles_year: Some(1),
        births_pm_year: 1000,
        deaths_pm_year: 1200,
        emergency_order: 3,
        yields: vec![HerdYield {
            good: "hides".into(),
            units: 2,
        }],
        products: Vec::new(),
    });
    for terrain in &rules.terrain_order {
        rules
            .grazing
            .get_mut(terrain)
            .unwrap()
            .insert("goats".into(), 500);
    }
    rules.seasons.insert(
        "herd_births".into(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .herds
        .insert("goats".into(), HerdCapacity { maximum: 2 });
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = &mut state.places[0].buildings[0];
    farm.herds = vec![0, 0, 0, 10];
    farm.herd_birth_carries = vec![0; 4];
    farm.herd_death_carries = vec![0; 4];
    farm.herd_product_carries.clear();
    let ledger = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(ledger.herd_births, [0, 0, 0, 0]);
    assert_eq!(ledger.herd_deaths, [0, 0, 0, 1]);
    assert_eq!(ledger.herd_slaughter, [0, 0, 0, 0]);
    assert_eq!(ledger.herds_after, [0, 0, 0, 9]);
    assert_eq!(ledger.places[0].herd_slaughter[3], 0);
    assert_eq!(ledger.produced[good_at(&rules, "hides")], 0);
    assert_eq!(ledger.produced[good_at(&rules, "cow_milk")], 0);
    assert_eq!(
        state.places[0].buildings[0]
            .last_made
            .get(good_at(&rules, "hides"))
            .copied()
            .unwrap_or(0),
        0
    );
    assert_eq!(
        state.places[0].buildings[0]
            .last_made
            .get(good_at(&rules, "cow_milk"))
            .copied()
            .unwrap_or(0),
        0
    );
    let february = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 2,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(february.herd_deaths[3], 2);
    assert_eq!(state.places[0].buildings[0].herd_death_carries[3], 5800);
    let march = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(march.herd_deaths[3], 1);
    assert_eq!(state.places[0].buildings[0].herd_death_carries[3], 9200);
}
