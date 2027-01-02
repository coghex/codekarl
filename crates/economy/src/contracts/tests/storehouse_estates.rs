//! Estate locks, communal balances, and private storehouse accounts.

use super::*;

#[test]
fn estate_capture_preserves_private_balances_and_caps_locks_by_physical_remainder() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[0].stock[oats] = 2;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].stock[oats] = 12;
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 0, oats, 4);
    crate::swap_tests::account(&mut place, house, 1, oats, 9);
    let good = u32::try_from(oats).unwrap();
    let farm_slot = u32::try_from(farm).unwrap();
    let existing = BTreeMap::from([((farm_slot, Resource::Good(good)), 8)]);
    let mut shares = vec![0; place.buildings.len()];
    shares[farm] = 500;
    let hold = EstateHold::capture(&place, 0, &shares, &existing).unwrap();
    assert_eq!(hold.pop, 42);
    assert_eq!(hold.owner_shares[&farm_slot], 500);
    assert_eq!(hold.personal[&good], 2);
    assert_eq!(hold.buildings[&farm_slot][&Resource::Good(good)], 4);
    assert_eq!(hold.accounts[&u32::try_from(house).unwrap()][&good], 4);
    assert_eq!(place.buildings[farm].stock[oats], 12);
    assert_eq!(
        EstateHold::from_bytes(&hold.to_bytes().unwrap()).unwrap(),
        hold
    );
    assert_eq!(
        EstateHold::living_shares(&[600, 400], &[300]),
        Some(vec![420, 280])
    );
    assert_eq!(EstateHold::living_shares(&[1000], &[500]), Some(vec![500]));
    assert_eq!(EstateHold::living_shares(&[1000], &[700, 400]), None);
}

#[test]
fn storehouse_estate_ownership_locks_only_the_communal_account() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 1, oats, 15);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[oats] = 5;
    place.buildings[house].stock[oats] += 5;
    let mut shares = vec![0; place.buildings.len()];
    shares[house] = 1000;
    let house_slot = u32::try_from(house).unwrap();
    let good = u32::try_from(oats).unwrap();
    let mut hold = EstateHold::capture(&place, 0, &shares, &BTreeMap::new()).unwrap();
    assert_eq!(hold.buildings[&house_slot][&Resource::Good(good)], 5);
    assert!(!hold.accounts.contains_key(&house_slot));
    let mut book = ContractBook::default();
    book.estates.insert(42, hold.clone());
    let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
    assert_eq!(
        locks.building_available(house, Resource::Good(good), 5),
        Some(0)
    );
    assert_eq!(locks.account_available(house, 1, oats, 15), Some(15));
    assert_eq!(
        locks.building_available(house, Resource::Good(good), 4),
        None
    );
    let available = locks.supply_view(&place, &rules).unwrap();
    assert_eq!(available.buildings[house].stock[oats], 15);
    assert_eq!(
        available.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[1][oats],
        15
    );
    assert_eq!(place.buildings[house].stock[oats], 20);
    assert_eq!(
        place.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[1][oats],
        15
    );
    assert_eq!(place.buildings[house].stock[oats], 20);
    let earlier = BTreeMap::from([((house_slot, Resource::Good(good)), 3)]);
    let capped = EstateHold::capture(&place, 0, &shares, &earlier).unwrap();
    assert_eq!(capped.buildings[&house_slot][&Resource::Good(good)], 2);
    let mut with_private = place.clone();
    crate::swap_tests::account(&mut with_private, house, 0, oats, 4);
    let mut both = EstateHold::capture(&with_private, 0, &shares, &BTreeMap::new()).unwrap();
    assert_eq!(
        estate_locks::draw_held_good(&mut both, &mut with_private, good, 6),
        Some(6)
    );
    let both_accounts = with_private.buildings[house]
        .storehouse_accounts
        .as_ref()
        .unwrap();
    assert_eq!(
        (
            both_accounts.communal[oats],
            both_accounts.pops[0][oats],
            both_accounts.pops[1][oats]
        ),
        (0, 3, 15)
    );
    assert_eq!(with_private.buildings[house].stock[oats], 18);
    assert_eq!(
        estate_locks::draw_held_good(&mut hold, &mut place, good, 10),
        Some(5)
    );
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.communal[oats], 0);
    assert_eq!(accounts.pops[1][oats], 15);
    assert_eq!(place.buildings[house].stock[oats], 15);
    assert_eq!(
        estate_locks::draw_held_good(&mut hold, &mut place, good, 1),
        Some(0)
    );
}

#[test]
fn storehouse_fee_cannot_debit_held_accounts_or_communal_stock() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 0, oats, 50);
    crate::swap_tests::account(&mut place, house, 1, oats, 100);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[oats] = 100;
    place.buildings[house].stock[oats] += 100;
    place.buildings[house].fee_carries = vec![vec![0; rules.goods.len()]; 3];
    place.buildings[house].fee_carries[0][oats] = 600;
    let hold = EstateHold::capture(&place, 0, &[1000], &BTreeMap::new()).unwrap();
    let mut book = ContractBook::default();
    book.estates.insert(42, hold);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[oats] += 200;
    place.buildings[house].stock[oats] += 200;
    let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    crate::pay_storehouse_fee_with_locks(
        &rules,
        &place.id,
        &place.prices_milli,
        0,
        768,
        &mut place.pops,
        &mut place.buildings,
        house,
        &mut place.counters,
        &mut ledger,
        &locks,
    )
    .unwrap();
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(
        (
            accounts.pops[0][oats],
            accounts.pops[1][oats],
            accounts.communal[oats]
        ),
        (50, 99, 298)
    );
    assert_eq!(place.buildings[house].stock[oats], 447);
    assert_eq!(place.buildings[house].fee_carries[0][oats], 600);
    assert_eq!(place.buildings[house].fee_carries[2][oats], 0);
    assert_eq!(PlaceEstateLocks::snapshot(&place, &book).unwrap(), locks);
}

#[test]
fn payday_uses_only_unlocked_communal_stock_and_keeps_private_accounts() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 1, oats, 15);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[oats] = 5;
    place.buildings[house].stock[oats] += 5;
    let hold = EstateHold::capture(&place, 0, &[1000], &BTreeMap::new()).unwrap();
    let mut book = ContractBook::default();
    book.estates.insert(42, hold);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[oats] += 7;
    place.buildings[house].stock[oats] += 7;
    let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let prices = place.prices_milli.clone();
    let mut claims = vec![0, prices[oats] * 100];
    let mut output = vec![0; rules.goods.len()];
    let mut overflow = Vec::new();
    let mut output_lots = crate::food_credit::output_lots(&rules, None, &output, None).unwrap();
    crate::settle_claim_class_with_locks(
        &rules,
        &prices,
        &mut place.pops,
        &mut place.buildings[house],
        &mut output,
        &mut claims,
        true,
        house,
        &mut overflow,
        &locks,
        &[0, 1000],
        &mut output_lots,
    )
    .unwrap();
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!((accounts.communal[oats], accounts.pops[1][oats]), (5, 15));
    assert_eq!(place.buildings[house].stock[oats], 20);
    assert_eq!(place.pops[1].stock[oats], 7);
}

#[test]
fn ck517_storehouse_estate_settlement_keeps_living_private_account() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 3);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.stock.fill(0);
        pop.consumption.pantry_kcal.fill(0);
        pop.consumption.food_history = crate::food_energy::FoodHistory::default();
    }
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::own(&mut place, house, 0, 1);
    crate::swap_tests::account(&mut place, house, 2, oats, 15);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[oats] = 5;
    place.buildings[house].stock[oats] += 5;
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
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            term: OrderedBundle::default(),
            final_payment: std::collections::BTreeMap::from([(resource, 3)]).into(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        }],
    })
    .unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    crate::swap_tests::own(&mut place, house, 0, 0);
    crate::swap_tests::own(&mut place, house, 1, 1);
    let mut world = crate::fixtures::world(vec![place]);
    world.contracts = book;
    world = crate::EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    crate::rehydrate_market_prices(&rules, &mut world).unwrap();
    let locks = PlaceEstateLocks::snapshot(&world.places[0], &world.contracts).unwrap();
    let supply = locks.supply_view(&world.places[0], &rules).unwrap();
    let shares = vec![vec![0, 1000, 0]];
    assert_eq!(
        crate::food_energy::held_kcal(&rules, &supply, 1, &shares).unwrap(),
        0
    );
    assert_eq!(
        crate::food_energy::held_kcal(&rules, &supply, 2, &shares).unwrap(),
        609_000
    );
    run_noon_stage(
        &rules,
        &mut world,
        date(768, 2, 1),
        &std::collections::BTreeMap::new(),
        0,
    )
    .unwrap();
    let place = &world.places[0];
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(
        (
            accounts.communal[oats],
            accounts.pops[2][oats],
            place.buildings[house].stock[oats]
        ),
        (2, 15, 17)
    );
    assert_eq!(
        crate::food_energy::held_kcal(&rules, place, 1, &shares).unwrap(),
        81_200
    );
    assert_eq!(
        place.pops[2].consumption.food_history.expected_kcal(),
        121_800
    );
    assert_eq!(place.pops[1].consumption.food_history.expected_kcal(), 0);
}

#[test]
fn estate_closeout_collects_communal_lock_without_taking_another_account() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    place.pops[0].stock[oats] = 0;
    place.pops[1].stock[oats] = 0;
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 1, oats, 15);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[oats] = 5;
    place.buildings[house].stock[oats] += 5;
    let mut shares = vec![0; place.buildings.len()];
    shares[house] = 1000;
    let hold = EstateHold::capture(&place, 0, &shares, &BTreeMap::new()).unwrap();
    let mut book = ContractBook::default();
    book.estates.insert(42, hold.clone());
    let state = crate::fixtures::world(vec![place]);
    let world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    let mut assets = EstateAssets { world, hold };
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    let direction = Direction {
        given_value: 0,
        value_ahead: 0,
        payer: 0,
        initial: OrderedBundle::default(),
        final_payment: BTreeMap::from([(resource, 10)]).into(),
        term: OrderedBundle::default(),
        principal: OrderedBundle::default(),
        rate_pm: 0,
        term_due_once: false,
    };
    let price = assets.unit_value(42, resource).unwrap();
    assert_eq!(
        settle_estate_direction(&mut assets, 42, 99, &direction),
        Ok(5 * price)
    );
    let place = &assets.world.state.places[0];
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.communal[oats], 0);
    assert!(accounts.pops[1][oats] >= 15);
    assert_eq!(place.pops[1].stock[oats] + accounts.pops[1][oats], 20);
}

#[test]
fn held_borrower_contract_collects_only_its_estate_and_ends_without_credit_change() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut borrower = crate::fixtures::place(&rules, 1);
    borrower.id = "borrower".into();
    borrower.pops[0].id = 42;
    borrower.pops[0].stock[oats] = 4;
    let key = u32::try_from(oats).unwrap();
    borrower.pops[0]
        .consumption
        .stock_spoilage
        .set(key, 800_000);
    let hold = EstateHold::capture(&borrower, 0, &[], &BTreeMap::new()).unwrap();
    let mut lender = crate::fixtures::place(&rules, 1);
    lender.id = "lender".into();
    lender.pops[0].id = 99;
    let mut state = crate::fixtures::world(vec![borrower, lender]);
    let mut book = ContractBook::default();
    book.estates.insert(42, hold);
    book.credit.insert(99, Credit::new(500).unwrap());
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    book.insert(Contract {
        kind: "loan".into(),
        parties: [42, 99],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            final_payment: BTreeMap::from([(resource, 10)]).into(),
            term: OrderedBundle::default(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        }],
    })
    .unwrap();
    let mut assets = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    let mut stage_book = book.clone();
    settle_held_contracts_in_world(&mut assets, &mut stage_book).unwrap();
    let mut full_stage = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    let mut full_book = book.clone();
    settle_existing_in_world(
        &mut full_stage,
        &mut full_book,
        date(768, 2, 1),
        &[],
        &[],
        &BTreeMap::new(),
        10,
        12,
    )
    .unwrap();
    assert!(full_book.estates.is_empty());
    assert!(full_book.records.is_empty());
    assert_eq!(full_stage.state.places[1].pops[0].stock[oats], 4);
    settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
    assert_eq!(assets.state, state);
    assert_eq!(stage_book, book);
    assert!(book.records.is_empty());
    assert_eq!(book.credit[&99].value(), 500);
    assert_eq!(state.places[0].pops[0].stock[oats], 0);
    assert_eq!(state.places[1].pops[0].stock[oats], 4);
    assert_eq!(
        state.places[1].pops[0].consumption.stock_spoilage.get(key),
        800_000
    );
    assert_eq!(book.estates[&42].personal[&u32::try_from(oats).unwrap()], 0);
}
