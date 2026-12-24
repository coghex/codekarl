//! Contract and estate transfers of animals and herd losses.

use super::*;

#[test]
fn contract_animals_move_between_owned_building_herds() {
    let rules = crate::fixtures::herd_rules();
    let mut source = crate::fixtures::place(&rules, 1);
    source.id = "source".into();
    source.pops[0].id = 11;
    let from = crate::swap_tests::cattle_farm(&rules, &mut source, 10, &[(0, 1)]);
    let mut destination = crate::fixtures::place(&rules, 1);
    destination.id = "destination".into();
    destination.pops[0].id = 22;
    let to = crate::swap_tests::cattle_farm(&rules, &mut destination, 0, &[(0, 1)]);
    let state = crate::fixtures::world(vec![source, destination]);
    let book = ContractBook::default();
    let mut world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    assert_eq!(world.transfer(11, 22, Resource::Herd(0), 3), Ok(3));
    assert_eq!(world.state.places[0].buildings[from].herds[0], 7);
    assert_eq!(world.state.places[1].buildings[to].herds[0], 3);
}

#[test]
fn forced_creditor_closeout_can_collect_heads_below_status_reserve() {
    let rules = crate::fixtures::herd_rules();
    let mut source = crate::fixtures::place(&rules, 1);
    source.id = "source".into();
    source.pops[0].id = 11;
    source.pops[0].consumption.status = Some(crate::status::Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "ulaid".into(),
        components: Vec::new(),
        targets: [Some(crate::switching::Fraction::integer(10)), None],
    });
    let farm = crate::swap_tests::cattle_farm(&rules, &mut source, 10, &[(0, 1)]);
    let mut destination = crate::fixtures::place(&rules, 1);
    destination.id = "destination".into();
    destination.pops[0].id = 22;
    let creditor_farm = crate::swap_tests::cattle_farm(&rules, &mut destination, 0, &[(0, 1)]);
    let state = crate::fixtures::world(vec![source, destination]);
    let mut book = ContractBook::default();
    book.credit.insert(11, Credit::new(500).unwrap());
    book.credit.insert(22, Credit::new(500).unwrap());
    let mut kind = rules
        .contract_kinds
        .iter()
        .find(|kind| kind.id == "loan")
        .unwrap()
        .clone();
    kind.id = "fief".into();
    kind.forced_end = [ForcedEnd::Forfeit, ForcedEnd::CloseOut];
    book.insert(Contract {
        kind: "fief".into(),
        parties: [22, 11],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 1,
            initial: OrderedBundle::default(),
            term: OrderedBundle::default(),
            final_payment: std::collections::BTreeMap::from([(Resource::Herd(0), 3)]).into(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        }],
    })
    .unwrap();
    let mut world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    book.end_forced(&mut world, date(768, 2, 1), &[(1, 1)], &[kind], 10, 12)
        .unwrap();
    assert_eq!(world.state.places[0].buildings[farm].herds[0], 7);
    assert_eq!(world.state.places[1].buildings[creditor_farm].herds[0], 3);
}

#[test]
fn estate_herd_draw_uses_its_lock_and_preserves_proportional_fleece() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let sheep = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "sheep")
        .unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].id = 42;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].herds = vec![0; rules.herd_species.len()];
    place.buildings[farm].herds[sheep] = 10;
    place.buildings[farm]
        .recipe_state
        .fleece
        .insert("sheep".into(), 100);
    let mut shares = vec![0; place.buildings.len()];
    shares[farm] = 500;
    let mut hold = EstateHold::capture(&place, 0, &shares, &BTreeMap::new()).unwrap();
    assert_eq!(
        hold.draw_herd(&rules, &mut place, u32::try_from(sheep).unwrap(), 8),
        Some(HerdTransfer {
            heads: 5,
            fleece: 50
        })
    );
    assert_eq!(place.buildings[farm].herds[sheep], 5);
    assert_eq!(place.buildings[farm].recipe_state.fleece["sheep"], 50);
    assert_eq!(
        hold.draw_herd(&rules, &mut place, u32::try_from(sheep).unwrap(), 1),
        Some(HerdTransfer {
            heads: 0,
            fleece: 0
        })
    );
}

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
        book.reconcile_herd_step(&place.id, farm, species, 10, &natural),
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
        capped.reconcile_herd_step(&place.id, farm, species, 10, &cap),
        Ok(10)
    );
    assert_eq!(
        capped.reconcile_herd_locks(&place.id, farm, species, 8),
        Ok(8)
    );
}
