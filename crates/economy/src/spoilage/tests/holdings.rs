#[test]
fn a_personal_or_private_account_lock_only_falls_after_free_stock() {
    let mut book = crate::contracts::ContractBook::default();
    let hold = crate::contracts::EstateHold {
        pop: 42,
        place: "island".into(),
        owner_shares: std::collections::BTreeMap::default(),
        personal: std::collections::BTreeMap::from([(0, 5)]),
        buildings: std::collections::BTreeMap::default(),
        building_made: std::collections::BTreeMap::default(),
        accounts: std::collections::BTreeMap::from([(
            1,
            std::collections::BTreeMap::from([(0, 4)]),
        )]),
    };
    book.estates.insert(42, hold);
    book.reconcile_personal_spoilage("island", 42, 0, 7);
    book.reconcile_account_spoilage("island", 42, 1, 0, 5);
    assert_eq!(book.estates[&42].personal[&0], 5);
    assert_eq!(book.estates[&42].accounts[&1][&0], 4);
    book.reconcile_personal_spoilage("island", 42, 0, 3);
    book.reconcile_account_spoilage("island", 42, 1, 0, 2);
    assert_eq!(book.estates[&42].personal[&0], 3);
    assert_eq!(book.estates[&42].accounts[&1][&0], 2);
}

#[test]
fn whole_stock_loss_takes_free_then_earmarked_then_locked() {
    use crate::state_records::HoldSplit;
    let locked = HoldSplit { old: 5, made: 0 };
    let reserved = HoldSplit { old: 12, made: 0 };
    let result = super::stock_loss_order(20, 0, locked, reserved, 3).unwrap();
    assert_eq!((result.earmarked.old, result.locked_survivors), (12, 5));
    let result = super::stock_loss_order(20, 0, locked, reserved, 5).unwrap();
    assert_eq!((result.earmarked.old, result.locked_survivors), (10, 5));
    let result = super::stock_loss_order(15, 0, locked, result.earmarked, 13).unwrap();
    assert_eq!((result.earmarked.old, result.locked_survivors), (0, 2));
    let reserved = HoldSplit { old: 1, made: 1 };
    let result = super::stock_loss_order(5, 2, HoldSplit::default(), reserved, 3).unwrap();
    assert_eq!(
        (
            result.remaining_make,
            result.earmarked.old,
            result.earmarked.made
        ),
        (1, 1, 1)
    );
    let result = super::stock_loss_order(5, 2, HoldSplit::default(), reserved, 4).unwrap();
    assert_eq!(
        (
            result.remaining_make,
            result.earmarked.old,
            result.earmarked.made
        ),
        (1, 0, 1)
    );
}

#[test]
fn pop_store_and_pantry_spoil_separately_and_survive_reload() {
    use ck_sim::Reader;
    let mut rules = crate::fixtures::shipped();
    let index = rules.goods.iter().position(|g| g.id == "cow_milk").unwrap();
    let key = u32::try_from(index).unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    let pop = &mut place.pops[0];
    pop.stock.fill(0);
    pop.stock[index] = 2;
    pop.consumption.pantry_kcal = vec![0; rules.goods.len()];
    pop.consumption.pantry_kcal[index] = 2_000;
    pop.consumption.pantry_spoilage.set(key, 1_000_000_000);
    let mut bytes = Vec::new();
    crate::encode_pop_consumption(&pop.consumption, &mut bytes).unwrap();
    pop.consumption = crate::decode_pop_consumption(&mut Reader::new(&bytes)).unwrap();
    let losses = super::spoil_pop(&rules, pop).unwrap();
    let loss = losses.iter().find(|loss| loss.good == key).unwrap();
    assert_eq!((loss.stock_units, loss.pantry_kcal), (1, 2_000));
    assert_eq!(pop.stock[index], 1);
    assert_eq!(pop.consumption.pantry_kcal[index], 0);
    assert_eq!(pop.consumption.pantry_spoilage.get(key), 0);
    rules.goods[index].spoil_ppm = 0;
    assert!(super::spoil_pop(&rules, pop).unwrap().is_empty());
}

#[test]
fn pantry_loss_displaces_only_the_reserved_part_after_free_milliunits() {
    let mut rules = crate::fixtures::shipped();
    let index = rules.goods.iter().position(|g| g.id == "straw").unwrap();
    rules.goods[index].spoil_ppm = 533_334;
    let mut place = crate::fixtures::place(&rules, 1);
    let slot = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let building = &mut place.buildings[slot];
    let key = u32::try_from(index).unwrap();
    building
        .recipe_state
        .pantry_milli
        .insert("straw".into(), 1_500);
    building.condition.repair_reserve.insert(
        crate::building_condition::RepairSource::Building,
        std::collections::BTreeMap::from([(
            key,
            crate::building_condition::RepairReserveLot {
                pantry_milli: 1_000,
                earmarked_units: 0,
                reserved_milli: 1_000,
            },
        )]),
    );
    let losses = super::spoil_pantry(&rules, definition, building).unwrap();
    assert_eq!(losses[0].milli, 800);
    let lot = &building.condition.repair_reserve
        [&crate::building_condition::RepairSource::Building][&key];
    assert_eq!(lot.pantry_milli, 700);
    assert_eq!(lot.reserved_milli, 700);
    assert_eq!(building.recipe_state.pantry_milli["straw"], 700);
}

#[test]
fn fractional_pantry_loss_survives_reload_and_takes_the_last_fraction() {
    use ck_sim::{Canonical, Reader};
    let mut rules = crate::fixtures::shipped();
    let index = rules.goods.iter().position(|g| g.id == "straw").unwrap();
    rules.goods[index].spoil_ppm = 500_000;
    let mut place = crate::fixtures::place(&rules, 1);
    let slot = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let building = &mut place.buildings[slot];
    building.recipe_state.pantry_milli.insert("straw".into(), 3);
    building.recipe_state.pantry_fractions.insert(
        "straw".into(),
        crate::RecipeFraction {
            numerator: vec![1],
            denominator: vec![3],
        },
    );
    assert_eq!(
        super::spoil_pantry(&rules, definition, building).unwrap()[0].milli,
        1
    );
    assert_eq!(
        super::spoil_pantry(&rules, definition, building).unwrap()[0].milli,
        1
    );
    let mut bytes = Vec::new();
    building.recipe_state.encode(&mut bytes).unwrap();
    building.recipe_state = crate::RecipeState::decode(&mut Reader::new(&bytes)).unwrap();
    let loss = super::spoil_pantry(&rules, definition, building).unwrap();
    assert_eq!(loss[0].milli, 1);
    assert!(loss[0].fraction.is_some());
    assert_eq!(building.recipe_state.pantry_milli["straw"], 0);
    assert_eq!(
        building
            .recipe_state
            .pantry_spoilage
            .get(u32::try_from(index).unwrap()),
        0
    );
    assert_eq!(building.recipe_state.spoiled_milli["straw"], 3);
    assert!(
        building
            .recipe_state
            .spoiled_fractions
            .contains_key("straw")
    );
}
