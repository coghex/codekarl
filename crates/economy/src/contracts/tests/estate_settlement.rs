//! Estate collection, lock ownership, and release.

use super::*;

#[test]
fn ck517_sole_owner_estate_collection_and_release_after_reload() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 3);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.stock.fill(0);
        pop.consumption.pantry_kcal.fill(0);
        pop.consumption.food_history = crate::food_energy::FoodHistory::default();
    }
    place.pops[1].kind = "peasant".into();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    place.buildings[farm].stock[oats] = 12;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    book.insert(Contract {
        kind: "loan".into(),
        parties: [1, 3],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            term: OrderedBundle::default(),
            final_payment: std::collections::BTreeMap::from([(resource, 6)]).into(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        }],
    })
    .unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    crate::swap_tests::own(&mut place, farm, 0, 0);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    let mut world = crate::fixtures::world(vec![place]);
    world.contracts = book;
    let held = |world: &crate::EconomyState| {
        let locks = PlaceEstateLocks::snapshot(&world.places[0], &world.contracts).unwrap();
        let mut supply = locks.supply_view(&world.places[0], &rules).unwrap();
        let shares = crate::resolve_owner_shares(&mut supply, farm).unwrap();
        crate::food_energy::held_kcal(&rules, &supply, 1, &[shares]).unwrap()
    };
    assert_eq!(held(&world), 0);
    world = crate::EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    crate::rehydrate_market_prices(&rules, &mut world).unwrap();
    assert_eq!(held(&world), 0);
    run_noon_stage(
        &rules,
        &mut world,
        date(768, 2, 1),
        &std::collections::BTreeMap::new(),
        0,
    )
    .unwrap();
    assert_eq!(world.places[0].buildings[farm].stock[oats], 6);
    assert_eq!(held(&world), 243_600);
    assert_eq!(
        world.places[0].pops[2]
            .consumption
            .food_history
            .expected_kcal(),
        243_600
    );
    assert_eq!(
        world.places[0].pops[1]
            .consumption
            .food_history
            .expected_kcal(),
        0
    );
}

#[test]
fn saved_estate_settles_its_locked_building_stock_at_noon() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 3);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.stock.fill(0);
        pop.consumption.pantry_kcal.fill(0);
        pop.consumption.food_history = crate::food_energy::FoodHistory::default();
        pop.consumption.food_out_history = crate::food_energy::FoodHistory::default();
    }
    place.pops[1].kind = "peasant".into();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 12;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    assert_eq!(
        book.estates[&1].buildings[&u32::try_from(farm).unwrap()][&resource],
        6
    );
    book.credit.insert(3, Credit::new(500).unwrap());
    book.insert(Contract {
        kind: "loan".into(),
        parties: [1, 3],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            term: OrderedBundle::default(),
            final_payment: std::collections::BTreeMap::from([(resource, 6)]).into(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        }],
    })
    .unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let mut world = crate::fixtures::world(vec![place]);
    world.contracts = book;
    world = crate::EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    crate::rehydrate_market_prices(&rules, &mut world).unwrap();
    let held = |world: &crate::EconomyState| {
        let place = &world.places[0];
        let locks = PlaceEstateLocks::snapshot(place, &world.contracts).unwrap();
        let mut supply = locks.supply_view(place, &rules).unwrap();
        let shares = crate::resolve_owner_shares(&mut supply, farm).unwrap();
        crate::food_energy::held_kcal(&rules, &supply, 1, &[shares]).unwrap()
    };
    assert_eq!(held(&world), 243_600);
    let mut released = world.clone();
    released.contracts.records.clear();
    run_noon_stage(
        &rules,
        &mut released,
        date(768, 2, 1),
        &std::collections::BTreeMap::new(),
        0,
    )
    .unwrap();
    assert_eq!(held(&released), 487_200);
    assert_eq!(
        released.places[0].pops[1]
            .consumption
            .food_history
            .expected_kcal(),
        0
    );
    run_noon_stage(
        &rules,
        &mut world,
        date(768, 2, 1),
        &std::collections::BTreeMap::new(),
        0,
    )
    .unwrap();
    assert_eq!(world.places[0].buildings[farm].stock[oats], 6);
    assert_eq!(world.places[0].pops[2].stock[oats], 6);
    assert_eq!(held(&world), 243_600);
    assert_eq!(
        world.places[0].pops[2]
            .consumption
            .food_history
            .expected_kcal(),
        243_600
    );
    assert_eq!(
        world.places[0].pops[1]
            .consumption
            .food_history
            .expected_kcal(),
        0
    );
    assert!(world.contracts.estates.is_empty());
    assert!(world.contracts.records.is_empty());
}

#[test]
fn lender_death_does_not_collect_from_the_borrower_or_change_credit() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut lender = crate::fixtures::place(&rules, 1);
    lender.id = "lender".into();
    lender.pops[0].id = 11;
    let mut borrower = crate::fixtures::place(&rules, 1);
    borrower.id = "borrower".into();
    borrower.pops[0].id = 22;
    borrower.pops[0].stock[oats] = 10;
    let mut book = ContractBook::default();
    book.capture_estate(&lender, 0).unwrap();
    book.credit.insert(22, Credit::new(600).unwrap());
    book.years.insert(
        22,
        CleanYear {
            owed: true,
            short: false,
        },
    );
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    book.insert(Contract {
        kind: "loan".into(),
        parties: [11, 22],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            payer: 1,
            initial: OrderedBundle::default(),
            term: OrderedBundle::default(),
            final_payment: OrderedBundle::default(),
            rate_pm: 10,
            principal: std::collections::BTreeMap::from([(
                resource,
                PrincipalPart {
                    millionths: 10_000_000,
                    rounded: false,
                },
            )])
            .into(),
            term_due_once: false,
        }],
    })
    .unwrap();
    lender.pops[0].workers = 0;
    lender.pops[0].dependents = 0;
    let mut state = crate::fixtures::world(vec![lender, borrower]);
    settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
    assert_eq!(state.places[1].pops[0].stock[oats], 10);
    assert_eq!(book.credit[&22].value(), 600);
    assert_eq!(
        book.years[&22],
        CleanYear {
            owed: true,
            short: false
        }
    );
    assert!(book.records.is_empty());
}

#[test]
fn two_deceased_coowners_settle_distinct_shares_after_reload() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 3);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
    }
    place.pops[1].kind = "peasant".into();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 12;
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    let mut book = ContractBook::default();
    book.credit.insert(3, Credit::new(500).unwrap());
    for payer in [1, 2] {
        book.insert(Contract {
            kind: "loan".into(),
            parties: [payer, 3],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                term: OrderedBundle::default(),
                final_payment: std::collections::BTreeMap::from([(resource, 6)]).into(),
                principal: OrderedBundle::default(),
                rate_pm: 0,
                term_due_once: false,
            }],
        })
        .unwrap();
    }
    book.capture_estate(&place, 0).unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    book.capture_estate(&place, 1).unwrap();
    place.pops[1].workers = 0;
    place.pops[1].dependents = 0;
    let slot = u32::try_from(farm).unwrap();
    assert_eq!(book.estates[&1].buildings[&slot][&resource], 6);
    assert_eq!(book.estates[&2].buildings[&slot][&resource], 6);
    let mut world = crate::fixtures::world(vec![place]);
    world.contracts = book;
    world = crate::EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    crate::rehydrate_market_prices(&rules, &mut world).unwrap();
    run_noon_stage(
        &rules,
        &mut world,
        date(768, 2, 1),
        &std::collections::BTreeMap::new(),
        0,
    )
    .unwrap();
    assert_eq!(world.places[0].buildings[farm].stock[oats], 0);
    assert_eq!(world.places[0].pops[2].stock[oats], 12);
    assert!(world.contracts.estates.is_empty());
    assert!(world.contracts.records.is_empty());
}

#[test]
fn estate_release_sends_personal_and_account_goods_to_church_first() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    place.pops[0].stock[oats] = 4;
    let church = crate::swap_tests::add_building(&rules, &mut place, "monastery", 1);
    place.buildings[church].method_levels[0] = 1;
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 0, oats, 3);
    let hold = EstateHold::capture(&place, 0, &[0, 0], &BTreeMap::new()).unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let mut state = crate::fixtures::world(vec![place]);
    let mut book = ContractBook::default();
    book.estates.insert(42, hold);
    let mut assets = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    let mut stage_book = book.clone();
    release_settled_estates_in_world(&mut assets, &mut stage_book).unwrap();
    release_settled_estates(&rules, &mut state, &mut book).unwrap();
    assert_eq!(assets.state, state);
    assert_eq!(stage_book, book);
    assert!(assets.estates.is_empty());
    let place = &state.places[0];
    assert!(book.estates.is_empty());
    assert_eq!(place.pops[0].stock[oats], 0);
    assert_eq!(place.buildings[house].stock[oats], 0);
    assert_eq!(place.buildings[church].stock[oats], 7);
    assert_eq!(place.pops[1].stock[oats], 0);
}

#[test]
fn estate_release_passes_to_commoners_then_records_unplaced_loss() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    place.pops[1].kind = "labourer".into();
    place.pops[0].stock[oats] = 4;
    let hold = EstateHold::capture(&place, 0, &[], &BTreeMap::new()).unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let mut book = ContractBook::default();
    book.estates.insert(42, hold);
    let mut state = crate::fixtures::world(vec![place]);
    let mut nobody = state.clone();
    nobody.places[0].pops[1].workers = 0;
    nobody.places[0].pops[1].dependents = 0;
    let mut nobody_book = book.clone();
    let mut traced = WorldAssets::new(&rules, &nobody, &nobody_book, 0).unwrap();
    let mut traced_book = nobody_book.clone();
    release_settled_estates_in_world(&mut traced, &mut traced_book).unwrap();
    assert_eq!(traced.stock_flows[0].alms_lost[oats], 4);
    release_settled_estates(&rules, &mut state, &mut book).unwrap();
    assert_eq!(state.places[0].pops[1].stock[oats], 4);
    release_settled_estates(&rules, &mut nobody, &mut nobody_book).unwrap();
    assert_eq!(nobody.places[0].counters.current.losses, 4);
    assert_eq!(nobody.places[0].pops[0].stock[oats], 0);
}

#[test]
fn held_personal_stock_is_not_shed_when_the_pop_dies() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].id = 42;
    place.pops[0].stock[oats] = 4;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let mut ledger = crate::DailyConsumptionLedger::default();
    crate::shed_pop_surplus(&rules, &mut place, 0, &mut ledger, &locks).unwrap();
    assert_eq!(place.pops[0].stock[oats], 4);
}

#[test]
fn live_ownership_snapshot_preserves_unsettled_estate_share() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 12;
    let hold = EstateHold::capture(&place, 0, &[500], &BTreeMap::new()).unwrap();
    let estates = BTreeMap::from([(42, hold)]);
    let mut stage = PlaceAssetStage::snapshot_with_estates(&place, &estates).unwrap();
    assert_eq!(stage.shares[farm], vec![0, 500]);
    let locks = BTreeMap::from([(
        (
            u32::try_from(farm).unwrap(),
            Resource::Good(u32::try_from(oats).unwrap()),
        ),
        6,
    )]);
    assert_eq!(stage.draw_good(&mut place, 1, oats, 12, &locks), Some(6));
    assert_eq!(place.buildings[farm].stock[oats], 6);
}

#[test]
fn successive_estate_captures_keep_each_deceased_owners_share() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 12;
    let mut without_contract = ContractBook::default();
    assert_eq!(without_contract.capture_estate(&place, 0), Ok(()));
    assert!(without_contract.estates.contains_key(&42));
    let mut book = ContractBook::default();
    book.insert(Contract {
        kind: "loan".into(),
        parties: [42, 99],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: Vec::new(),
    })
    .unwrap();
    assert_eq!(book.capture_estate(&place, 0), Ok(()));
    assert_eq!(book.capture_estate(&place, 1), Ok(()));
    let farm = u32::try_from(farm).unwrap();
    let good = Resource::Good(u32::try_from(oats).unwrap());
    assert_eq!(book.estates[&42].owner_shares[&farm], 500);
    assert_eq!(book.estates[&99].owner_shares[&farm], 500);
    assert_eq!(book.estates[&42].buildings[&farm][&good], 6);
    assert_eq!(book.estates[&99].buildings[&farm][&good], 6);
}

#[test]
fn ck519_estate_holds_fix_make_split_and_release_it_as_old() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 12;
    let building = u32::try_from(farm).unwrap();
    let good = u32::try_from(oats).unwrap();
    place.buildings[farm].monthly_make.insert(good, 8);
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    book.capture_estate(&place, 1).unwrap();
    assert_eq!(book.estates[&42].building_made[&building][&good], 2);
    assert_eq!(book.estates[&99].building_made[&building][&good], 6);
    let mut after_loss = book.clone();
    assert_eq!(
        after_loss.reconcile_good_locks(&place.id, building, good, 9),
        Ok(2)
    );
    assert_eq!(
        after_loss.estates[&42].buildings[&building][&Resource::Good(good)],
        5
    );
    assert_eq!(after_loss.estates[&42].building_made[&building][&good], 2);
    assert_eq!(after_loss.estates[&99].building_made[&building][&good], 4);
    book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
    let hold = book.estates.get_mut(&42).unwrap();
    assert_eq!(hold.draw_good(&mut place, good, 5), Some(5));
    assert_eq!(hold.building_made[&building][&good], 1);
    assert_eq!(place.buildings[farm].monthly_make[&good], 7);
    let mut state = crate::fixtures::world(vec![place]);
    release_settled_estates(&rules, &mut state, &mut book).unwrap();
    assert_eq!(state.places[0].buildings[farm].stock[oats], 7);
    assert!(state.places[0].buildings[farm].monthly_make.is_empty());
    assert!(book.estates.is_empty());
}

#[test]
fn ck499_parallel_collapse_merges_only_its_place_estates() {
    let mut original = ContractBook::default();
    for (id, place) in [(1, "a"), (2, "b")] {
        let mut hold = EstateHold {
            pop: id,
            place: place.into(),
            ..EstateHold::default()
        };
        hold.buildings
            .entry(0)
            .or_default()
            .insert(Resource::Herd(0), 10);
        original.estates.insert(id, hold);
        original.estate_order.push(id);
    }
    let mut a = original.clone();
    let mut b = original.clone();
    *a.estates
        .get_mut(&1)
        .unwrap()
        .buildings
        .get_mut(&0)
        .unwrap()
        .get_mut(&Resource::Herd(0))
        .unwrap() = 6;
    *b.estates
        .get_mut(&2)
        .unwrap()
        .buildings
        .get_mut(&0)
        .unwrap()
        .get_mut(&Resource::Herd(0))
        .unwrap() = 7;
    let mut merged = original.clone();
    merged
        .merge_place_estate_changes(&original, &a, "a")
        .unwrap();
    merged
        .merge_place_estate_changes(&original, &b, "b")
        .unwrap();
    assert_eq!(merged.estates[&1].buildings[&0][&Resource::Herd(0)], 6);
    assert_eq!(merged.estates[&2].buildings[&0][&Resource::Herd(0)], 7);
    let saved = merged.clone();
    let mut reversed = original.clone();
    reversed
        .merge_place_estate_changes(&original, &b, "b")
        .unwrap();
    reversed
        .merge_place_estate_changes(&original, &a, "a")
        .unwrap();
    assert_eq!(reversed, saved);
    assert!(
        merged
            .merge_place_estate_changes(&original, &a, "a")
            .is_err()
    );
    assert_eq!(merged, saved);
    let mut invalid_book = original.clone();
    invalid_book.next_number += 1;
    assert!(
        merged
            .merge_place_estate_changes(&original, &invalid_book, "a")
            .is_err()
    );
    assert_eq!(merged, saved);
    let mut invalid = original.clone();
    invalid.estates.get_mut(&2).unwrap().personal.insert(0, 1);
    assert!(
        merged
            .merge_place_estate_changes(&original, &invalid, "a")
            .is_err()
    );
    assert_eq!(merged, saved);
}

#[test]
fn two_unsettled_estates_dissolve_their_contract_without_credit_change() {
    let record = |a, b| Contract {
        kind: "fief".into(),
        parties: [a, b],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: Vec::new(),
    };
    let mut book = ContractBook::default();
    for pop in [1, 2, 3] {
        book.credit.insert(pop, Credit::new(500).unwrap());
    }
    book.estates.insert(
        1,
        EstateHold {
            pop: 1,
            place: "a".into(),
            ..EstateHold::default()
        },
    );
    book.estates.insert(
        2,
        EstateHold {
            pop: 2,
            place: "b".into(),
            ..EstateHold::default()
        },
    );
    book.estate_order = vec![1, 2];
    assert_eq!(book.insert(record(1, 2)), Some(1));
    assert_eq!(book.insert(record(1, 3)), Some(2));
    let mut restored = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
    let credit = restored.credit.clone();
    let estates = restored.estates.clone();
    assert_eq!(restored.dissolve_joint_estates(), vec![1]);
    assert_eq!(restored.credit, credit);
    assert_eq!(restored.estates, estates);
    assert!(restored.records.contains_key(&2));
    assert!(restored.dissolve_joint_estates().is_empty());
}

#[test]
fn estate_stage_dissolves_two_dead_sides_without_moving_either_hold() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut a = crate::fixtures::place(&rules, 1);
    a.id = "a".into();
    a.pops[0].id = 1;
    a.pops[0].stock[oats] = 4;
    let mut b = crate::fixtures::place(&rules, 1);
    b.id = "b".into();
    b.pops[0].id = 2;
    b.pops[0].stock[oats] = 7;
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(400).unwrap());
    book.credit.insert(2, Credit::new(600).unwrap());
    book.capture_estate(&a, 0).unwrap();
    book.capture_estate(&b, 0).unwrap();
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    let direction = |payer| Direction {
        given_value: 0,
        payer,
        initial: OrderedBundle::default(),
        final_payment: BTreeMap::from([(resource, 10)]).into(),
        term: OrderedBundle::default(),
        principal: OrderedBundle::default(),
        rate_pm: 0,
        term_due_once: false,
    };
    book.insert(Contract {
        kind: "fixture".into(),
        parties: [1, 2],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: vec![direction(0), direction(1)],
    })
    .unwrap();
    let mut book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
    let holds = book.estates.clone();
    let credit = book.credit.clone();
    let mut state = crate::fixtures::world(vec![a, b]);
    settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
    assert!(book.records.is_empty());
    assert_eq!(book.estates, holds);
    assert_eq!(book.credit, credit);
    assert_eq!(
        (
            state.places[0].pops[0].stock[oats],
            state.places[1].pops[0].stock[oats]
        ),
        (4, 7)
    );
}
