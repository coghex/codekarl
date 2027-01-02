//! Contract and estate transfers of animals and herd losses.

use super::*;

#[test]
fn herd_mortality_shares_shortfall_by_saved_hold_creation_order() {
    let rules = crate::fixtures::rules();
    let sheep = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "sheep")
        .unwrap();
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 99;
    place.pops[1].id = 42;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].herds = vec![0; rules.herd_species.len()];
    place.buildings[farm].herds[sheep] = 10;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    book.capture_estate(&place, 1).unwrap();
    let mut book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
    let farm = u32::try_from(farm).unwrap();
    let species = u32::try_from(sheep).unwrap();
    assert_eq!(
        book.reconcile_herd_locks(&place.id, farm, species, 11),
        Ok(10)
    );
    assert_eq!(
        book.reconcile_herd_locks(&place.id, farm, species, 9),
        Ok(9)
    );
    let herd = Resource::Herd(species);
    assert_eq!(book.estates[&99].buildings[&farm][&herd], 5);
    assert_eq!(book.estates[&42].buildings[&farm][&herd], 4);
}

#[test]
fn herd_step_charges_natural_deaths_before_unlocked_births_and_cap_losses() {
    let rules = crate::fixtures::rules();
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].id = 42;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    place.buildings[farm].herds = vec![0; rules.herd_species.len()];
    place.buildings[farm].herds[cattle] = 10;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let mut capped = book.clone();
    let farm = u32::try_from(farm).unwrap();
    let species = u32::try_from(cattle).unwrap();
    let natural = crate::herd::ResultStep {
        heads: 10,
        births: 1,
        deaths: 1,
        natural_deaths: 1,
        cap_deaths: 0,
        birth_carry: 0,
        death_carry: 0,
    };
    assert_eq!(
        reconcile_herd_step(&mut book, &place.id, farm, species, 10, &natural),
        Ok(9)
    );
    assert_eq!(
        book.estates[&42].buildings[&farm][&Resource::Herd(species)],
        9
    );
    let cap = crate::herd::ResultStep {
        heads: 20,
        births: 12,
        deaths: 2,
        natural_deaths: 0,
        cap_deaths: 2,
        birth_carry: 0,
        death_carry: 0,
    };
    assert_eq!(
        reconcile_herd_step(&mut capped, &place.id, farm, species, 10, &cap),
        Ok(10)
    );
    assert_eq!(
        capped.reconcile_herd_locks(&place.id, farm, species, 8),
        Ok(8)
    );
}
