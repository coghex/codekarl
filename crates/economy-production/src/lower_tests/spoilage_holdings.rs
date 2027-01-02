//! Physical and account stock, claims, and pantry spoilage tests.

use ck_economy::internal::production_tests::storage_capacity;
#[test]
fn save_validation_refuses_orphaned_building_pantry_age() {
    let rules = crate::fixtures::rules();
    let mut place = crate::fixtures::place(&rules, 1);
    let index = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[index];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .unwrap();
    let good = crate::fixtures::good(&rules, "oats");
    building
        .recipe_state
        .pantry_spoilage
        .set(u32::try_from(good).unwrap(), 1);
    assert!(
        crate::production_validation::check_recipe_state(&rules, definition, building, "fixture")
            .unwrap_err()
            .contains("pantry spoilage")
    );
}

#[test]
fn place_loss_displaces_repair_before_an_estate() {
    let mut rules = crate::fixtures::shipped();
    let straw = rules.goods.iter().position(|g| g.id == "straw").unwrap();
    rules.goods[straw].spoil_ppm = 250_000;
    let key = u32::try_from(straw).unwrap();
    let mut place = crate::fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.stock.fill(0);
    }
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let slot = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, slot, 0, 1);
    crate::swap_tests::own(&mut place, slot, 1, 3);
    place.buildings[slot].stock[straw] = 20;
    place.buildings[slot].condition.repair_reserve.insert(
        ck_economy::building_condition::RepairSource::Building,
        std::collections::BTreeMap::from([(
            key,
            ck_economy::building_condition::RepairReserveLot {
                pantry_milli: 0,
                earmarked_units: 12,
                reserved_milli: 12_000,
            },
        )]),
    );
    let mut book = ck_economy::contracts::ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let building = u32::try_from(slot).unwrap();
    assert_eq!(
        book.estates[&42].buildings[&building][&ck_economy::contracts::Resource::Good(key)],
        5
    );
    let losses = crate::live_caps::spoil_place(&rules, &mut place, &mut book).unwrap();
    assert_eq!(losses.measured[straw], 5);
    assert_eq!(place.buildings[slot].stock[straw], 15);
    let lot = &place.buildings[slot].condition.repair_reserve
        [&ck_economy::building_condition::RepairSource::Building][&key];
    assert_eq!((lot.earmarked_units, lot.reserved_milli), (10, 10_000));
    assert_eq!(
        book.estates[&42].buildings[&building][&ck_economy::contracts::Resource::Good(key)],
        5
    );
}

#[test]
fn ck518_unpaid_fees_spoil_separately_across_reload() {
    use ck_sim::{Canonical, Reader};
    let mut rules = crate::fixtures::shipped();
    let milk = rules.goods.iter().position(|g| g.id == "cow_milk").unwrap();
    rules.goods[milk].spoil_ppm = 500_000;
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "storehouse")
        .unwrap()
        .spoil_pm = crate::SpoilageModifiers::default();
    let mut place = crate::fixtures::place(&rules, 1);
    for pop in &mut place.pops {
        pop.stock.fill(0);
    }
    let slot = crate::swap_tests::add_building(&rules, &mut place, "storehouse", 1);
    let building = &mut place.buildings[slot];
    building.storehouse_accounts = Some(storage_capacity::empty_storehouse_accounts(&rules, 1));
    building.fee_pending[milk] = 1;
    let mut book = ck_economy::contracts::ContractBook::default();
    let first = crate::live_caps::spoil_place(&rules, &mut place, &mut book).unwrap();
    assert_eq!(first.measured[milk], 0);
    assert_eq!(
        place.buildings[slot]
            .recipe_state
            .fee_spoilage
            .get(u32::try_from(milk).unwrap()),
        500_000
    );
    let mut bytes = Vec::new();
    place.buildings[slot]
        .recipe_state
        .encode(&mut bytes)
        .unwrap();
    place.buildings[slot].recipe_state =
        crate::RecipeState::decode(&mut Reader::new(&bytes)).unwrap();
    let second = crate::live_caps::spoil_place(&rules, &mut place, &mut book).unwrap();
    assert_eq!(second.measured[milk], 0);
    assert_eq!(place.buildings[slot].fee_pending[milk], 0);
    assert!(second.travelling.iter().any(|entry| entry.holding
        == ck_economy::daily_ledger::SpoilageHolding::FeePending(slot)
        && entry.good == u32::try_from(milk).unwrap()
        && entry.amount == 1));
}

#[test]
fn storehouse_accounts_age_separately_and_debit_physical_once() {
    use ck_sim::{Canonical, Reader};
    let rules = crate::fixtures::shipped();
    let milk = rules.goods.iter().position(|g| g.id == "cow_milk").unwrap();
    let mut place = crate::fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.stock.fill(0);
    }
    let slot = crate::swap_tests::add_building(&rules, &mut place, "storehouse", 1);
    let building = &mut place.buildings[slot];
    let mut accounts = storage_capacity::empty_storehouse_accounts(&rules, 2);
    accounts.pops[0][milk] = 1;
    accounts.pops[1][milk] = 1;
    building.stock[milk] = 2;
    building.storehouse_accounts = Some(accounts);
    let mut book = ck_economy::contracts::ContractBook::default();
    assert_eq!(
        crate::live_caps::spoil_place(&rules, &mut place, &mut book)
            .unwrap()
            .measured[milk],
        0
    );
    let mut bytes = Vec::new();
    place.buildings[slot]
        .recipe_state
        .encode(&mut bytes)
        .unwrap();
    place.buildings[slot].recipe_state =
        crate::RecipeState::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(
        crate::live_caps::spoil_place(&rules, &mut place, &mut book)
            .unwrap()
            .measured[milk],
        0
    );
    assert_eq!(
        crate::live_caps::spoil_place(&rules, &mut place, &mut book)
            .unwrap()
            .measured[milk],
        2
    );
    let building = &place.buildings[slot];
    assert_eq!(building.stock[milk], 0);
    let accounts = building.storehouse_accounts.as_ref().unwrap();
    assert_eq!((accounts.pops[0][milk], accounts.pops[1][milk]), (0, 0));
    assert!(building.recipe_state.account_spoilage.is_empty());
}
