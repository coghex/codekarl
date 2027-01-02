//! Assets protected from draws, from cargo to repair earmarks.

use super::*;

#[test]
fn contract_cannot_draw_food_held_by_a_trade_job() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut source = crate::fixtures::place(&rules, 1);
    source.id = "source".into();
    source.pops[0].id = 11;
    let mut held = vec![0; rules.goods.len()];
    held[oats] = 10;
    source.trade.jobs.push(crate::Job {
        number: 1,
        pop: 0,
        kind: crate::JobKind::Held {
            origin: vec![0; rules.herd_species.len()],
        },
        made: 0,
        need_goods: vec![0; rules.goods.len()],
        need_animals: vec![0; rules.herd_species.len()],
        stock: held,
        animals: vec![0; rules.herd_species.len()],
        fleece: std::collections::BTreeMap::new(),
        conditions: crate::herd_condition::Conditions::default(),
        hands: None,
        given_up: Some(0),
    });
    let mut receiver = crate::fixtures::place(&rules, 1);
    receiver.id = "receiver".into();
    receiver.pops[0].id = 22;
    let state = crate::fixtures::world(vec![source, receiver]);
    let mut world = WorldAssets::new(&rules, &state, &ContractBook::default(), 0).unwrap();
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    assert_eq!(world.available(11, resource), Ok(0));
    assert_eq!(world.transfer(11, 22, resource, 10), Ok(0));
    assert_eq!(world.state.places[0].trade.jobs[0].stock[oats], 10);
}

#[test]
fn ck519_contract_draw_keeps_locked_old_and_spends_unlocked_make() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 3);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.stock.fill(0);
    }
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 10;
    let good = u32::try_from(oats).unwrap();
    place.buildings[farm].monthly_make.insert(good, 6);
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let mut world =
        WorldAssets::new(&rules, &crate::fixtures::world(vec![place]), &book, 0).unwrap();
    assert_eq!(world.transfer(2, 3, Resource::Good(good), 3), Ok(3));
    assert_eq!(world.state.places[0].buildings[farm].stock[oats], 7);
    assert_eq!(world.state.places[0].buildings[farm].monthly_make[&good], 3);
    assert_eq!(world.state.places[0].pops[2].stock[oats], 3);
}
