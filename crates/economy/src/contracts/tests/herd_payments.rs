//! Contract and estate transfers of animals and herd losses.

use super::*;
use crate::contracts::estate_settlement::settle_keeper_debt_estate;
use std::collections::BTreeMap;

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
            final_payment: BTreeMap::from([(Resource::Herd(0), 3)]).into(),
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
        Some(Arrivals::of(
            Stand::Building(farm),
            HerdTransfer::healthy(5, 50)
        ))
    );
    assert_eq!(place.buildings[farm].herds[sheep], 5);
    assert_eq!(place.buildings[farm].recipe_state.fleece["sheep"], 50);
    assert_eq!(
        hold.draw_herd(&rules, &mut place, u32::try_from(sheep).unwrap(), 1),
        Some(Arrivals::default())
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

/// A home with a healthy cow on one farm and three at half of full condition on another. A cow is worth 24 bushels of barley, of which it
/// has none.
fn two_qualities(rules: &crate::Rules) -> crate::PlaceState {
    herds_of(rules, &[(1, 1_000_000), (3, 500_000)])
}

/// A home with farms of so many cows each, in these conditions.
fn herds_of(rules: &crate::Rules, herds: &[(u64, u32)]) -> crate::PlaceState {
    let mut place = crate::fixtures::place(rules, 1);
    place.id = "source".into();
    place.pops[0].id = 11;
    crate::fixtures::clear_fixture_pop_stock(&mut place.pops[0]);
    for (id, price) in [("cattle", 24), ("barley", 1)] {
        let good = u32::try_from(crate::fixtures::good(rules, id)).unwrap();
        place.market.enter(good, price * 1000);
    }
    for &(heads, points) in herds {
        let farm = crate::swap_tests::cattle_farm(rules, &mut place, heads, &[(0, 1)]);
        let condition = crate::herd_condition::Condition {
            points,
            ..Default::default()
        };
        let conditions = &mut place.buildings[farm].recipe_state.conditions;
        conditions.set(0, condition);
    }
    place
}

fn shown(lots: &Result<Vec<AnimalLot>, &'static str>) -> Vec<(u16, u64)> {
    let lots = lots.as_ref().unwrap().iter();
    lots.map(|lot| (lot.pm(), lot.heads)).collect()
}

fn heads(place: &crate::PlaceState) -> Vec<u64> {
    let farms = place.buildings.iter();
    farms
        .filter_map(|farm| farm.herds.first().copied())
        .filter(|&heads| heads > 0)
        .collect()
}

#[test]
fn ck881_animals_pay_a_debt_of_value_by_what_they_are_worth_and_a_debt_of_heads_by_count() {
    let rules = crate::fixtures::herd_rules();
    let barley = u32::try_from(crate::fixtures::good(&rules, "barley")).unwrap();
    let source = two_qualities(&rules);
    let mut destination = crate::fixtures::place(&rules, 1);
    destination.id = "destination".into();
    destination.pops[0].id = 22;
    crate::swap_tests::cattle_farm(&rules, &mut destination, 0, &[(0, 1)]);
    let state = crate::fixtures::world(vec![source, destination]);
    let book = ContractBook::default();
    let mut world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    assert_eq!(
        shown(&world.lots(11, Resource::Herd(0))),
        [(1000, 1), (750, 3)]
    );
    let debt = |units: u64| NamedRemainder {
        arrears: BTreeMap::from([(Resource::Good(barley), units)]).into(),
        principal: OrderedBundle::default(),
        due_value: 0,
    };
    // The healthy cow pays 24 bushels, and two of the others 18 each.
    let paid = pay_substitutes(&mut world, 11, 22, &debt(60)).unwrap();
    assert_eq!((paid.arrears_left, paid.overpaid), (0, 0));
    assert_eq!(heads(&world.state.places[0]), [1]);
    assert_eq!(heads(&world.state.places[1]), [3]);
    // The last one is worth 18, whatever it joins.
    let paid = pay_substitutes(&mut world, 11, 22, &debt(20)).unwrap();
    let bushel = world.unit_value(11, Resource::Good(barley)).unwrap();
    assert_eq!(paid.arrears_left, 2 * bushel);

    // A promise of three cows is kept with any three.
    let mut world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    assert_eq!(world.transfer(11, 22, Resource::Herd(0), 3), Ok(3));
}

#[test]
fn ck881_an_estate_pays_with_each_of_its_herds_at_its_worth() {
    let rules = crate::fixtures::herd_rules();
    let mut place = two_qualities(&rules);
    let mut heir = place.pops[0].clone();
    heir.id = 22;
    place.pops.push(heir);
    for building in &mut place.buildings {
        building.employment.push(crate::Employment::default());
    }
    let shares = vec![1000; place.buildings.len()];
    let hold = EstateHold::capture(&place, 0, &shares, &BTreeMap::new()).unwrap();
    let mut book = ContractBook::default();
    book.estates.insert(11, hold.clone());
    let state = crate::fixtures::world(vec![place]);
    let world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    let mut assets = EstateAssets { world, hold };
    let herd = Resource::Herd(0);
    let lots = assets.lots(11, herd).unwrap();
    assert_eq!(shown(&Ok(lots.clone())), [(1000, 1), (750, 3)]);
    assets.transfer_lots(11, 22, herd, &lots[1..]).unwrap();
    assert_eq!(shown(&assets.lots(11, herd)), [(1000, 1)]);
    // What was drawn once is not there again.
    assert!(assets.transfer_lots(11, 22, herd, &lots[1..]).is_err());
}

#[test]
fn ck881_what_settles_one_debt_joins_a_herd_once() {
    let rules = crate::fixtures::herd_rules();
    let barley = Resource::Good(u32::try_from(crate::fixtures::good(&rules, "barley")).unwrap());
    let source = herds_of(&rules, &[(1, 750_002), (1, 500_001)]);
    let mut destination = herds_of(&rules, &[(1, 1_000_000)]);
    destination.id = "destination".into();
    destination.pops[0].id = 22;
    let state = crate::fixtures::world(vec![source, destination]);
    let joined = |state: &crate::EconomyState| {
        let farm = state.places[1].buildings.last().unwrap();
        (farm.herds[0], farm.recipe_state.conditions.points(0))
    };
    // 2,250,003 over three heads. One after the other they would lose a point on the way.
    let book = ContractBook::default();
    let mut world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    let debt = NamedRemainder {
        arrears: BTreeMap::from([(barley, 39)]).into(),
        principal: OrderedBundle::default(),
        due_value: 0,
    };
    let paid = pay_substitutes(&mut world, 11, 22, &debt).unwrap();
    assert_eq!((paid.arrears_left, paid.taken.len()), (0, 2));
    assert_eq!(joined(&world.state), (3, 750_001));

    // The same out of an estate, for a debt to the keeper of a house.
    let shares = vec![1000; state.places[0].buildings.len()];
    let hold = EstateHold::capture(&state.places[0], 0, &shares, &BTreeMap::new()).unwrap();
    let mut book = ContractBook::default();
    book.estates.insert(11, hold.clone());
    let world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    let mut assets = EstateAssets { world, hold };
    settle_keeper_debt_estate(&mut assets, 11, 22, 39_000).unwrap();
    assert_eq!(joined(&assets.world.state), (3, 750_001));
}

#[test]
fn ck881_a_fief_that_is_kept_is_priced_in_the_order_of_the_draw() {
    let rules = crate::fixtures::herd_rules();
    // An empty farm stands before the thin herd and the healthy one. All are the home's alike.
    let place = herds_of(&rules, &[(0, 1_000_000), (1, 500_000), (1, 1_000_000)]);
    let state = crate::fixtures::world(vec![place]);
    let world = WorldAssets::new(&rules, &state, &ContractBook::default(), 0).unwrap();
    let herd = Resource::Herd(0);
    assert_eq!(shown(&world.lots(11, herd)), [(750, 1), (1000, 1)]);
    let mut drawn = world.clone();
    let taken = drawn.stages[0]
        .draw_herd(&rules, &mut drawn.state.places[0], 0, 0, 1, &drawn.locks[0])
        .unwrap();
    assert_eq!(taken.lots(), world.lots(11, herd).unwrap()[..1]);
}
