//! Payments and receipts from personal and shared stock.

use super::*;

#[test]
fn daily_allowance_and_successive_estates_never_double_spend_stock() {
    let oats = Resource::Good(0);
    let mut daily = StageAllowances::default();
    daily.insert(7, 0, oats, 12, 1, 2).unwrap();
    assert_eq!(daily.draw(7, 0, oats, 5, 12), Some(5));
    assert_eq!(daily.draw(7, 0, oats, 5, 7), Some(1));
    assert_eq!(daily.draw(7, 0, oats, 1, 6), Some(0));
    let first = estate_lock(12, 1, 2, 0).unwrap();
    let second = estate_lock(12, 1, 2, first).unwrap();
    assert_eq!((first, second), (6, 6));
    assert_eq!(estate_lock(12, 3, 4, 9), Some(3));
    assert_eq!(estate_lock(12, 1, 2, 13), None);
}

#[test]
fn ck517_contract_payment_from_a_coowned_building_debits_only_the_payer() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 3);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.stock.fill(0);
        pop.consumption.food_history = crate::food_energy::FoodHistory::default();
        pop.consumption.food_out_history = crate::food_energy::FoodHistory::default();
    }
    place.pops[1].kind = "peasant".into();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 12;
    let key = u32::try_from(oats).unwrap();
    place.buildings[farm]
        .recipe_state
        .stock_spoilage
        .set(key, 600_000);
    let shares = vec![vec![500, 500, 0]];
    let held = |place: &crate::PlaceState, pop| {
        crate::food_energy::held_kcal(&rules, place, pop, &shares).unwrap()
    };
    assert_eq!(held(&place, 0), 243_600);
    assert_eq!(held(&place, 1), 243_600);
    let state = crate::fixtures::world(vec![place]);
    let book = ContractBook::default();
    let mut assets = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    assert_eq!(
        assets.transfer(1, 3, Resource::Good(u32::try_from(oats).unwrap()), 5),
        Ok(5)
    );
    let place = &assets.state.places[0];
    assert_eq!(place.buildings[farm].stock[oats], 7);
    assert_eq!(
        place.buildings[farm].recipe_state.stock_spoilage.get(key),
        350_000
    );
    assert_eq!(place.pops[2].consumption.stock_spoilage.get(key), 250_000);
    assert_eq!(held(place, 0), 142_100);
    assert_eq!(held(place, 1), 142_100);
    assert_eq!(
        place.pops[0].consumption.food_out_history.expected_kcal(),
        203_000
    );
    assert_eq!(place.pops[1].consumption.food_history.expected_kcal(), 0);
    assert_eq!(
        place.pops[1].consumption.food_out_history.expected_kcal(),
        0
    );
    assert_eq!(
        place.pops[2].consumption.food_history.expected_kcal(),
        203_000
    );
}

#[test]
fn two_due_contracts_share_one_coowned_building_allowance() {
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
    place.pops[0].stock[oats] = 0;
    let state = crate::fixtures::world(vec![place]);
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(500).unwrap());
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    for _ in 0..2 {
        book.insert(Contract {
            kind: "fixture".into(),
            parties: [1, 3],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(2)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                value_ahead: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                final_payment: OrderedBundle::default(),
                principal: OrderedBundle::default(),
                rate_pm: 1000,
                term: std::collections::BTreeMap::from([(
                    resource,
                    TermItem {
                        base_millionths: 5_000_000,
                        arrears: 0,
                        carry: TermCarry::default(),
                    },
                )])
                .into(),
                term_due_once: false,
            }],
        })
        .unwrap();
    }
    let mut world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    book.pay_due(&mut world, date(768, 2, 1)).unwrap();
    assert_eq!(world.state.places[0].buildings[farm].stock[oats], 6);
    assert_eq!(book.records[&1].directions[0].term[&resource].arrears, 0);
    assert_eq!(book.records[&2].directions[0].term[&resource].arrears, 4);
}

#[test]
fn place_draws_personal_then_owned_share_then_private_account() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[1].kind = "peasant".into();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.pops[0].stock[oats] = 0;
    place.buildings[farm].stock[oats] = 12;
    let mut stage = PlaceAssetStage::snapshot(&place).unwrap();
    assert_eq!(
        stage.draw_good(
            &mut place,
            0,
            oats,
            5,
            &std::collections::BTreeMap::default()
        ),
        Some(5)
    );
    assert_eq!(
        stage.draw_good(
            &mut place,
            0,
            oats,
            5,
            &std::collections::BTreeMap::default()
        ),
        Some(1)
    );
    assert_eq!(place.buildings[farm].stock[oats], 6);

    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[1].kind = "peasant".into();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.pops[0].stock[oats] = 2;
    place.buildings[farm].stock[oats] = 12;
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 0, oats, 4);
    crate::swap_tests::account(&mut place, house, 1, oats, 9);
    let mut stage = PlaceAssetStage::snapshot(&place).unwrap();
    assert_eq!(
        stage.draw_good(
            &mut place,
            0,
            oats,
            11,
            &std::collections::BTreeMap::default()
        ),
        Some(11)
    );
    assert_eq!(place.pops[0].stock[oats], 0);
    assert_eq!(place.buildings[farm].stock[oats], 6);
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(
        (
            accounts.pops[0][oats],
            accounts.pops[1][oats],
            place.buildings[house].stock[oats]
        ),
        (1, 9, 10)
    );
}

#[test]
fn ck517_shared_barn_deposit_and_contract_receipt_follow_held_shares() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.kind = "peasant".into();
        pop.workers = if index == 0 { 75 } else { 25 };
        pop.dependents = 0;
        pop.stock.fill(0);
        pop.consumption.pantry_kcal.fill(0);
        pop.consumption.food_history = crate::food_energy::FoodHistory::default();
        pop.consumption.food_out_history = crate::food_energy::FoodHistory::default();
    }
    place.pops[0].stock[oats] = 4;
    let start = crate::StorageStart {
        kind: "barn".into(),
        levels: 1,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    let mut barn = crate::opening_storage(&rules, &place.pops, &start, "test", 0).unwrap();
    assert!(barn.employment[0].add_sex_job("keepers", crate::population::Sex::Man, 1));
    barn.stock[oats] = 4;
    place.buildings.push(barn);
    for pop in &mut place.pops {
        pop.employment.push(crate::Employment::default());
    }
    let shares = vec![vec![750, 250]];
    let held = |place: &crate::PlaceState, pop| {
        crate::food_energy::held_kcal(&rules, place, pop, &shares).unwrap()
    };
    assert_eq!(held(&place, 0), 284_200);
    assert_eq!(held(&place, 1), 40_600);
    place.pops[0].stock[oats] -= 4;
    assert_eq!(
        crate::route_pop_surplus(
            &rules,
            &crate::food_plan::AlmsDay::default(),
            &mut place.pops,
            &mut place.buildings,
            0,
            oats,
            4
        )
        .unwrap(),
        0
    );
    assert_eq!(held(&place, 0), 243_600);
    assert_eq!(held(&place, 1), 81_200);
    assert!(
        place
            .pops
            .iter()
            .all(|pop| pop.consumption.food_history.expected_kcal() == 0
                && pop.consumption.food_out_history.expected_kcal() == 0)
    );
    place.pops[0].stock[oats] =
        crate::pop_store_accepts(&rules, 75, &place.pops[0].stock, oats, u64::MAX).unwrap();
    let stage = PlaceAssetStage::snapshot(&place).unwrap();
    let receipt = stage
        .receive_good(&rules, &mut place, 0, oats, 2, false)
        .unwrap();
    assert_eq!((receipt.held, receipt.unplaced), (2, 0));
    assert_eq!(place.buildings[0].stock[oats], 10);
    assert_eq!(
        place.pops[0].consumption.food_history.expected_kcal(),
        60_900
    );
    assert_eq!(
        place.pops[1].consumption.food_history.expected_kcal(),
        20_300
    );
}

#[test]
fn ck517_contract_receipt_in_shared_building_splits_kcal_not_units() {
    let rules = crate::fixtures::rules();
    let barley = crate::fixtures::good(&rules, "barley");
    let mut place = crate::fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.kind = "peasant".into();
        pop.workers = 1;
        pop.dependents = 0;
        pop.stock.fill(0);
        pop.consumption.food_history = crate::food_energy::FoodHistory::default();
    }
    let (_, capacity) = crate::pop_store_limits(&rules, 1, barley).unwrap();
    place.pops[0].stock[barley] =
        u64::try_from(capacity / u128::from(rules.goods[barley].volume_ml)).unwrap();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 100);
    place.buildings[farm].method_levels[0] = 100;
    crate::swap_tests::own(&mut place, farm, 0, 2);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    let stage = PlaceAssetStage::snapshot(&place).unwrap();
    let receipt = stage
        .receive_good(&rules, &mut place, 0, barley, 3, false)
        .unwrap();
    assert_eq!((receipt.held, receipt.unplaced), (3, 0));
    assert_eq!(place.buildings[farm].stock[barley], 3);
    assert_eq!(
        place.pops[0].consumption.food_history.expected_kcal(),
        135_268
    );
    assert_eq!(
        place.pops[1].consumption.food_history.expected_kcal(),
        67_532
    );
}

#[test]
fn ck821_a_contract_payment_never_fills_the_receivers_smithy() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    // The home is full and owns an empty smithy. A neighbour has room for the bushel, or has none.
    for ready in [true, false] {
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 22;
        place.pops[1].id = 33;
        for (slot, pop) in place.pops.iter_mut().enumerate() {
            pop.stock.fill(0);
            if slot == 0 || !ready {
                crate::receive_pop(&rules, pop, oats, 1_000_000).unwrap();
            }
        }
        let smithy = crate::swap_tests::add_building(&rules, &mut place, "smithy", 1);
        place.buildings[smithy].method_levels[0] = 1;
        crate::swap_tests::own(&mut place, smithy, 0, 1);
        let before = place.pops[1].stock[oats];
        let state = crate::fixtures::world(vec![place]);
        let now = GameTime::from_date(date(768, 11, 1)).unwrap().hours();
        let mut assets = WorldAssets::new(&rules, &state, &ContractBook::default(), now).unwrap();
        // Refused beforehand as a first payment. One that is due goes to the neighbour, or is lost once.
        assert_eq!(assets.can_receive_good(22, oats, 1), Some(false));
        assets
            .receive_good_payment(22, oats, 1, &mut crate::spoilage::Ages::default())
            .unwrap();
        let place = &assets.state.places[0];
        assert_eq!(place.buildings[smithy].stock[oats], 0);
        assert_eq!(place.pops[1].stock[oats] - before, u64::from(ready));
        assert_eq!(place.counters.current.losses, u64::from(!ready));
    }
}

#[test]
fn contract_storehouse_debit_and_receipt_keep_accounts_equal_to_stock() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[1].workers = 1;
    place.pops[1].dependents = 0;
    let (_, capacity) = crate::pop_store_limits(&rules, 1, oats).unwrap();
    place.pops[1].stock[oats] =
        u64::try_from(capacity / u128::from(rules.goods[oats].volume_ml)).unwrap();
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::own(&mut place, house, 1, 1);
    crate::swap_tests::account(&mut place, house, 0, oats, 10);
    crate::swap_tests::account(&mut place, house, 1, oats, 3);
    let mut stage = PlaceAssetStage::snapshot(&place).unwrap();
    assert_eq!(
        stage.draw_good(&mut place, 0, oats, 6, &std::collections::BTreeMap::new()),
        Some(6)
    );
    let received = stage
        .receive_good(&rules, &mut place, 1, oats, 6, false)
        .unwrap();
    assert_eq!((received.held, received.unplaced), (6, 0));
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(
        (
            accounts.pops[0][oats],
            accounts.pops[1][oats],
            accounts.communal[oats]
        ),
        (4, 9, 0)
    );
    assert_eq!(place.buildings[house].stock[oats], 13);
}

#[test]
fn ck499_contract_allowance_shares_only_unreserved_building_stock() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let good = u32::try_from(oats).unwrap();
    let mut source = crate::fixtures::place(&rules, 2);
    source.id = "source".into();
    source.pops[0].id = 11;
    source.pops[1].id = 22;
    source.pops[0].stock.fill(0);
    source.pops[1].stock.fill(0);
    let farm = crate::swap_tests::add_building(&rules, &mut source, "farm", 1);
    crate::swap_tests::own(&mut source, farm, 0, 1);
    crate::swap_tests::own(&mut source, farm, 1, 1);
    source.buildings[farm].stock[oats] = 10;
    source.buildings[farm]
        .condition
        .repair_reserve
        .entry(crate::building_condition::RepairSource::Building)
        .or_default()
        .insert(
            good,
            crate::building_condition::RepairReserveLot::new(8000, 0, 10).unwrap(),
        );
    let mut destination = crate::fixtures::place(&rules, 1);
    destination.id = "destination".into();
    destination.pops[0].id = 33;
    destination.pops[0].stock.fill(0);
    let state = crate::fixtures::world(vec![source, destination]);
    let mut world = WorldAssets::new(&rules, &state, &ContractBook::default(), 0).unwrap();
    assert_eq!(world.transfer(11, 33, Resource::Good(good), 10), Ok(1));
    assert_eq!(world.state.places[0].buildings[farm].stock[oats], 9);
}

#[test]
fn ck499_contract_payment_cannot_spend_repair_earmarks() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let good = u32::try_from(oats).unwrap();
    let mut source = crate::fixtures::place(&rules, 1);
    source.id = "source".into();
    source.pops[0].id = 11;
    source.pops[0].stock[oats] = 3;
    let farm = crate::swap_tests::add_building(&rules, &mut source, "farm", 1);
    crate::swap_tests::own(&mut source, farm, 0, 1);
    source.buildings[farm].stock[oats] = 4;
    source.buildings[farm]
        .condition
        .repair_reserve
        .entry(crate::building_condition::RepairSource::Building)
        .or_default()
        .insert(
            good,
            crate::building_condition::RepairReserveLot::new(4000, 0, 4).unwrap(),
        );
    let mut destination = crate::fixtures::place(&rules, 1);
    destination.id = "destination".into();
    destination.pops[0].id = 22;
    destination.pops[0].stock[oats] = 0;
    let state = crate::fixtures::world(vec![source, destination]);
    let mut world = WorldAssets::new(&rules, &state, &ContractBook::default(), 0).unwrap();
    assert_eq!(world.transfer(11, 22, Resource::Good(good), 10), Ok(3));
    assert_eq!(world.state.places[0].pops[0].stock[oats], 0);
    assert_eq!(world.state.places[0].buildings[farm].stock[oats], 4);
}

#[test]
fn ck519_contract_transfer_records_each_places_real_stock_flow() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut source = crate::fixtures::place(&rules, 1);
    source.id = "source".into();
    source.pops[0].id = 11;
    source.pops[0].stock[oats] = 10;
    let mut destination = crate::fixtures::place(&rules, 1);
    destination.id = "destination".into();
    destination.pops[0].id = 22;
    let state = crate::fixtures::world(vec![source, destination]);
    let mut world = WorldAssets::new(&rules, &state, &ContractBook::default(), 0).unwrap();
    assert_eq!(
        world.transfer(11, 22, Resource::Good(u32::try_from(oats).unwrap()), 4),
        Ok(4)
    );
    assert_eq!(world.stock_flows[0].paid[oats], 4);
    assert_eq!(world.stock_flows[0].received[oats], 0);
    assert_eq!(world.stock_flows[1].paid[oats], 0);
    assert_eq!(world.stock_flows[1].received[oats], 4);
    assert_eq!(world.state.places[0].pops[0].stock[oats], 6);
    assert_eq!(world.state.places[1].pops[0].stock[oats], 4);
}

#[test]
fn contract_receipts_split_by_shares_and_a_voucher_or_alms_is_not_own_room() {
    use crate::tests::owner_order::{full_pops, owned, pop_room, unit_rules};
    let rules = unit_rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = full_pops(&rules, &["peasant", "labourer"]);
    let farms = [(); 2].map(|()| owned(&rules, &mut place, "farm", 0, 60));
    let stage = PlaceAssetStage::snapshot(&place).unwrap();
    let receipt = stage
        .receive_good(&rules, &mut place, 0, oats, 60, false)
        .unwrap();
    assert_eq!(
        (receipt.held, receipt.overflowed, receipt.unplaced),
        (60, 0, 0)
    );
    assert_eq!(
        farms.map(|farm| place.buildings[farm].stock[oats]),
        [30, 30]
    );

    // The receiver has no room of its own. Its neighbour would take alms.
    let mut place = full_pops(&rules, &["peasant", "labourer"]);
    pop_room(&rules, &mut place, 1, 100);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
    }
    let world = crate::fixtures::world(vec![place.clone()]);
    let assets = WorldAssets::new(&rules, &world, &ContractBook::default(), 0).unwrap();
    assert_eq!(assets.can_receive_good(1, oats, 5), Some(false));
    let stage = PlaceAssetStage::snapshot(&place).unwrap();
    let receipt = stage
        .receive_good(&rules, &mut place, 0, oats, 5, true)
        .unwrap();
    assert_eq!(
        (receipt.held, receipt.overflowed, receipt.unplaced),
        (0, 5, 0)
    );
    assert_eq!(place.pops[1].stock[oats], 5);
}

#[test]
fn ck894_no_payment_takes_the_grain_of_the_last_resort() {
    let mut rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    crate::swap_tests::small(&mut place, 1);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
    }
    place.pops[0].stock[oats] = 1_000;
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    let book = ContractBook::default();
    let state = crate::fixtures::world(vec![place]);
    let assets = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    assert_eq!(assets.available(1, resource), Ok(1_000));

    crate::food_plan::tests::mark(&mut rules.goods[oats]);
    let rules = rules.clone();
    let locks = PlaceEstateLocks::default();
    let kept = crate::food_plan::kept_at(&rules, &state.places[0], 0, &locks).unwrap();
    let kept = kept.of(oats, false);
    assert!(kept > 0 && kept < 1_000);
    let mut assets = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    assert_eq!(assets.available(1, resource), Ok(1_000 - kept));
    assert_eq!(assets.foods(1), Ok(vec![(resource, 1_000 - kept)]));
    assert_eq!(assets.transfer(1, 2, resource, 1_000), Ok(1_000 - kept));
    assert_eq!(assets.state.places[0].pops[0].stock[oats], kept);
    assert_eq!(assets.transfer(1, 2, resource, 1), Ok(0));
}

#[test]
fn ck894_what_another_owner_pays_leaves_a_home_its_own_grain() {
    use crate::food_plan::reader_tests::case;
    // Six days are left. The first home has other food for all of them, and the second needs six bushels. They own a farm with equal shares, so
    // twelve have to stay there, however many the first home would have to spare of its own half.
    for (held, estate, free) in [(12, 0, 0), (18, 6, 0), (16, 0, 2), (20, 6, 1), (40, 0, 14)] {
        let mut case = case(3, 9, 25);
        let farm = crate::swap_tests::add_building(&case.rules, &mut case.place, "farm", 1);
        for owner in [0, 1] {
            crate::swap_tests::own(&mut case.place, farm, owner, 1);
        }
        case.place.buildings[farm].stock[case.oats] = held;
        case.feed(0, 400);
        let oats = Resource::Good(u32::try_from(case.oats).unwrap());
        let mut book = ContractBook::default();
        if estate > 0 {
            let locked = std::collections::BTreeMap::from([(oats, estate)]);
            let hold = EstateHold {
                pop: 3,
                place: case.place.id.clone(),
                buildings: std::collections::BTreeMap::from([(
                    u32::try_from(farm).unwrap(),
                    locked,
                )]),
                ..Default::default()
            };
            book.estates.insert(70, hold);
        }
        let state = crate::fixtures::world(vec![case.place]);
        for order in [[1, 2], [2, 1]] {
            let mut assets = WorldAssets::new(&case.rules, &state, &book, 0).unwrap();
            for payer in order {
                // In two draws, so that the second sees what the first has left. What the other owner pays changes nothing.
                assert_eq!(assets.available(payer, oats), Ok(free), "{order:?}");
                assert_eq!(assets.transfer(payer, 3, oats, 1), Ok(free.min(1)));
                let rest = free.saturating_sub(1);
                assert_eq!(assets.available(payer, oats), Ok(rest));
                assert_eq!(assets.transfer(payer, 3, oats, 90), Ok(rest));
            }
            // The next stage divides what is left anew.
            let left = assets.state.places[0].buildings[farm].stock[case.oats];
            assert_eq!(left, held - 2 * free);
            assert!(left - estate >= 12, "{held} {estate}");
        }
    }
}

#[test]
fn ck895_an_owner_whose_people_are_away_leaves_the_other_its_grain() {
    use crate::food_plan::reader_tests::{case, joint::nobody_home};
    use crate::food_plan::{GrainPlace, GrainSource, GrainUse};
    // The second home needs six bushels for its last resort, or has other food and was promised flour of four.
    for (flour, held, free) in [(false, 12, 0), (false, 16, 2), (true, 8, 0), (true, 12, 2)] {
        let mut case = case(3, 9, 25);
        let farm = crate::swap_tests::add_building(&case.rules, &mut case.place, "farm", 1);
        for owner in [0, 1] {
            crate::swap_tests::own(&mut case.place, farm, owner, 1);
        }
        case.place.buildings[farm].stock[case.oats] = held;
        nobody_home(&mut case, 0);
        if flour {
            case.feed(1, 400);
            let at = GrainPlace::Share(farm);
            let mut bags = case.bags(3, &[(at, 20)]);
            bags.pop = 1;
            let GrainUse { source, .. } = &mut bags.grain[0];
            *source = GrainSource { pop: 1, ..*source };
            assert_eq!(case.accept(&[bags], &[]).unwrap()[0].bags, 20);
        }
        let oats = Resource::Good(u32::try_from(case.oats).unwrap());
        let state = crate::fixtures::world(vec![case.place]);
        let book = ContractBook::default();
        let mut assets = WorldAssets::new(&case.rules, &state, &book, 0).unwrap();
        assert_eq!(assets.available(1, oats), Ok(free), "{flour} {held}");
        assert_eq!(assets.transfer(1, 3, oats, 90), Ok(free));
        // Each has half of what is left.
        let left = assets.state.places[0].buildings[farm].stock[case.oats];
        assert!(left / 2 >= if flour { 4 } else { 6 }, "{flour} {held}");
    }
}

#[test]
fn ck894_a_contract_is_paid_from_the_lot_that_is_free() {
    use crate::food_plan::reader_tests::case;
    let mut case = case(2, 9, 25);
    case.rules.goods[case.oats].spoil_ppm = 1_000;
    let house = crate::swap_tests::storehouse(&case.rules, &mut case.place);
    case.place.pops[0].stock[case.oats] = 6;
    crate::swap_tests::account(&mut case.place, house, 0, case.oats, 6);
    let oats = Resource::Good(u32::try_from(case.oats).unwrap());
    let state = crate::fixtures::world(vec![case.place]);
    let mut assets = WorldAssets::new(&case.rules, &state, &ContractBook::default(), 0).unwrap();
    // Its own store loses more and is eaten first, so the account is free.
    assert_eq!(assets.available(1, oats), Ok(6));
    assert_eq!(assets.foods(1).unwrap(), [(oats, 6)]);
    assert_eq!(assets.transfer(1, 2, oats, 9), Ok(6));
    assert_eq!(assets.state.places[0].pops[0].stock[case.oats], 6);
    assert_eq!(assets.available(1, oats), Ok(0));
}

#[test]
fn ck894_a_settlement_takes_its_own_holds_with_its_lots() {
    use crate::food_plan::reader_tests::case;
    // Six days are left, and the home's farm has ready food for three. Another's estate holds it, and the place has not been told.
    let mut case = case(3, 9, 25);
    let farm = crate::swap_tests::add_building(&case.rules, &mut case.place, "farm", 1);
    crate::swap_tests::own(&mut case.place, farm, 0, 1);
    case.place.buildings[farm].stock[case.meal] = 3;
    case.place.pops[0].stock[case.oats] = 10;
    let [farm, oats, meal] = [farm, case.oats, case.meal].map(|at| u32::try_from(at).unwrap());
    let locked = std::collections::BTreeMap::from([(Resource::Good(meal), 3)]);
    let hold = EstateHold {
        pop: 3,
        place: case.place.id.clone(),
        buildings: std::collections::BTreeMap::from([(farm, locked)]),
        ..Default::default()
    };
    let mut book = ContractBook::default();
    book.estates.insert(70, hold);
    let state = crate::fixtures::world(vec![case.place]);
    for (book, free) in [(ContractBook::default(), 7), (book, 4)] {
        let assets = WorldAssets::new(&case.rules, &state, &book, 0).unwrap();
        assert_eq!(assets.available(1, Resource::Good(oats)), Ok(free));
    }
}
