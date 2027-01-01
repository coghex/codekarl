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
        Some(HerdTransfer::healthy(5, 50))
    );
    assert_eq!(place.buildings[farm].herds[sheep], 5);
    assert_eq!(place.buildings[farm].recipe_state.fleece["sheep"], 50);
    assert_eq!(
        hold.draw_herd(&rules, &mut place, u32::try_from(sheep).unwrap(), 1),
        Some(HerdTransfer::default())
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

#[test]
fn ck886_a_payment_in_animals_is_averaged_once_and_its_dead_are_lost() {
    let mut rules = crate::fixtures::herd_rules();
    let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    let herds = &mut farm.unwrap().herds;
    herds.insert("cattle".into(), crate::HerdCapacity { maximum: 25 });
    let cattle = crate::fixtures::good(&rules, "cattle");
    let pay = |[from, to]: [(u32, u32); 2]| {
        let place = |id: &str, pop, heads, (points, starving)| {
            let mut place = crate::fixtures::place(&rules, 1);
            place.id = id.into();
            place.pops[0].id = pop;
            let farm = crate::swap_tests::cattle_farm(&rules, &mut place, heads, &[(0, 1)]);
            let condition = crate::herd_condition::Condition {
                points,
                starving,
                ..Default::default()
            };
            let conditions = &mut place.buildings[farm].recipe_state.conditions;
            conditions.set(0, condition);
            (place, farm)
        };
        let (source, _) = place("source", 11, 2, from);
        let (destination, farm) = place("destination", 22, 16, to);
        let state = crate::fixtures::world(vec![source, destination]);
        let book = ContractBook::default();
        let mut world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
        assert_eq!(world.transfer(11, 22, Resource::Herd(0), 2), Ok(2));
        let place = &world.state.places[1];
        let building = &place.buildings[farm];
        let condition = building.recipe_state.conditions.of(0);
        let lost = place.counters.current.lost.get(cattle).copied();
        (
            building.herds[0],
            condition.points,
            condition.starving,
            lost.unwrap_or(0),
        )
    };
    assert_eq!(pay([(580_000, 0), (490_000, 0)]), (18, 500_000, 0, 0));
    let owing = (200_000, 1_300_000);
    assert_eq!(pay([owing, owing]), (17, 200_000, 100_000, 1));
}

#[test]
fn ck886_a_payment_from_two_farms_keeps_every_point_and_counts_its_dead() {
    use ck_sim::Canonical;
    let mut rules = crate::fixtures::herd_rules();
    let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    let herds = &mut farm.unwrap().herds;
    herds.insert("cattle".into(), crate::HerdCapacity { maximum: 25 });
    let [cattle, beef] = ["cattle", "beef"].map(|id| crate::fixtures::good(&rules, id));
    let now = GameTime::from_date(date(768, 3, 10)).unwrap().hours();
    let yesterday = crate::herd_condition::day_number(date(768, 3, 9));
    let owner = |id: &str, pop, farms: &[(u64, u32, u32)]| {
        let mut place = crate::fixtures::place(&rules, 1);
        place.id = id.into();
        place.pops[0].id = pop;
        for &(heads, points, starving) in farms {
            let farm = crate::swap_tests::cattle_farm(&rules, &mut place, heads, &[(0, 1)]);
            let condition = crate::herd_condition::Condition {
                points,
                starving,
                fed_on: yesterday,
                ..Default::default()
            };
            let conditions = &mut place.buildings[farm].recipe_state.conditions;
            conditions.set(0, condition);
        }
        place
    };
    let settle = |from: &[(u64, u32, u32)], to| {
        let paid = from.iter().map(|farm| farm.0).sum();
        let (source, destination) = (owner("source", 11, from), owner("destination", 22, &[to]));
        let state = crate::fixtures::world(vec![source, destination]);
        let book = ContractBook::default();
        let mut world = WorldAssets::new(&rules, &state, &book, now).unwrap();
        assert_eq!(world.transfer(11, 22, Resource::Herd(0), paid), Ok(paid));
        world.state
    };
    // One of the three fills the herd to its standard and two go past it: 9,500,000 over 19 is 500 points each.
    let filled = settle(&[(2, 553_333, 0), (1, 553_334, 0)], (16, 490_000, 0));
    let herd = filled.places[1].buildings.last().unwrap();
    assert_eq!(herd.herds[0], 19);
    assert_eq!(herd.recipe_state.conditions.of(0).points, 500_000);
    // Without room both are held together, and the two parts of a death that they owe make one.
    let owing = (1, 200_000, 1_300_000);
    let paid = settle(&[owing, owing], (25, 1_000_000, 0));
    let place = &paid.places[1];
    let job = &place.trade.jobs[0];
    let condition = job.conditions.of(0);
    assert_eq!((job.animals[0], condition.starving), (1, 100_000));
    assert_eq!(condition.starved, 1);
    assert_eq!(place.counters.current.lost[cattle], 1);
    assert_eq!(place.pops[0].counters.current.losses, 1);
    assert_eq!((job.stock[beef], place.pops[0].stock[beef]), (0, 0));
    let loaded = crate::EconomyState::from_bytes(&paid.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.places[1].trade.jobs[0], *job);
    crate::trade::validate_trade_state_at(&rules, &loaded, now).unwrap();
}
