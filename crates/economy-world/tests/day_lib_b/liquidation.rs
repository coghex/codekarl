//! Tests for liquidation.

use super::*;

#[test]
fn ck886_the_world_counts_what_starves_in_a_closing_payday() {
    let mut rules = fixtures::shipped();
    let mut species = rules.herd_species.iter();
    let cattle = species.position(|item| item.animal == "cattle").unwrap();
    let species = &mut rules.herd_species[cattle];
    (species.births_pm_year, species.deaths_pm_year) = (0, 0);
    let mut kinds = rules.buildings.iter();
    let methods = &kinds.find(|kind| kind.id == "farm").unwrap().methods;
    let mut methods = methods.iter();
    let herding = methods.position(|method| method.id == "cattle_herding");
    let herding = herding.unwrap();
    let mut place = fixtures::place(&rules, 2);
    // The first farm owes the second's owner more than it is worth. Three weak animals owe a death and a part of one together.
    let farms = [2_u64, 1].map(|heads| {
        let pop = 2 - usize::try_from(heads).unwrap();
        let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
        swap_tests::own(&mut place, farm, pop, 1);
        let building = &mut place.buildings[farm];
        building.method_levels[herding] = 1;
        sync_levels(&rules, building);
        for record in &mut building.level_records {
            record.ground = Some("pasture".into());
        }
        building.herds = vec![0; rules.herd_species.len()];
        building.herd_birth_carries = building.herds.clone();
        building.herd_death_carries = building.herds.clone();
        building.herds[cattle] = heads;
        let weak = herd_condition::Condition {
            points: 200_000,
            starving: 1_300_000,
            ..Default::default()
        };
        set_herd_condition(building, cattle, weak);
        farm
    });
    let owed = BTreeMap::from([(1, 1_000_000_000_000)]);
    place.buildings[farms[0]].wage_arrears = owed;
    prepare_test_people(&mut place);
    let mut state = fixtures::world(vec![place]);
    let ledger = run_closing_payday(&rules, &mut state, fixtures::noon(768, 4, 1)).unwrap();
    let buildings = &state.places[0].buildings;
    assert!(buildings[farms[0]].abandoned);
    assert_eq!(farms.map(|farm| buildings[farm].herds[cattle]), [0, 2]);
    let place = &ledger.places[0];
    for (before, after, slaughtered, starved, held) in [
        (
            &ledger.herds_before,
            &ledger.herds_after,
            &ledger.herd_slaughter,
            &ledger.herd_starved,
            &ledger.held_starved,
        ),
        (
            &place.herds_before,
            &place.herds_after,
            &place.herd_slaughter,
            &place.herd_starved,
            &place.held_starved,
        ),
    ] {
        let count = [before, after, slaughtered, starved, held].map(|heads| heads[cattle]);
        assert_eq!(count, [3, 2, 0, 1, 0]);
    }
}
