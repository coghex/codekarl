//! Physical and account stock, claims, and pantry spoilage tests.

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
        crate::check_recipe_state(&rules, definition, building, "fixture")
            .unwrap_err()
            .contains("pantry spoilage")
    );
}

#[test]
fn spoiled_food_is_not_intake_use_or_a_receipt() {
    let rules = crate::fixtures::shipped();
    let milk = crate::fixtures::good(&rules, "cow_milk");
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].stock.fill(0);
    place.pops[0].stock[milk] = 2;
    place.pops[0].consumption.last_food_eaten = 73;
    place.pops[0].consumption.food_history = crate::food_energy::FoodHistory::seeded(12_000);
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut culture = crate::culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &crate::culture_goods::Defaults::default(),
    );
    culture[milk].used_year = 12_345;
    culture[milk].wanted_year = 67_890;
    let culture_id = place.pops[0].culture.clone();
    let mut state = crate::EconomyState {
        places: vec![place],
        culture_goods: std::collections::BTreeMap::from([(culture_id.clone(), culture)]),
        ..Default::default()
    };
    let before_intake = state.places[0].pops[0].consumption.last_food_eaten;
    let before_ring = state.places[0].pops[0].consumption.food_history.clone();
    let before_ledger = state.culture_goods[&culture_id].clone();
    let loss = super::spoil_place(&rules, &mut state.places[0], &mut state.contracts).unwrap();
    assert_eq!(loss.measured[milk], 1);
    assert_eq!(state.places[0].pops[0].stock[milk], 1);
    assert_eq!(
        state.places[0].pops[0].consumption.last_food_eaten,
        before_intake
    );
    assert_eq!(
        state.places[0].pops[0].consumption.food_history,
        before_ring
    );
    assert_eq!(state.culture_goods[&culture_id], before_ledger);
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
        crate::building_condition::RepairSource::Building,
        std::collections::BTreeMap::from([(
            key,
            crate::building_condition::RepairReserveLot {
                pantry_milli: 0,
                earmarked_units: 12,
                reserved_milli: 12_000,
            },
        )]),
    );
    let mut book = crate::contracts::ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let building = u32::try_from(slot).unwrap();
    assert_eq!(
        book.estates[&42].buildings[&building][&crate::contracts::Resource::Good(key)],
        5
    );
    let losses = super::spoil_place(&rules, &mut place, &mut book).unwrap();
    assert_eq!(losses.measured[straw], 5);
    assert_eq!(place.buildings[slot].stock[straw], 15);
    let lot = &place.buildings[slot].condition.repair_reserve
        [&crate::building_condition::RepairSource::Building][&key];
    assert_eq!((lot.earmarked_units, lot.reserved_milli), (10, 10_000));
    assert_eq!(
        book.estates[&42].buildings[&building][&crate::contracts::Resource::Good(key)],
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
    building.storehouse_accounts = Some(crate::empty_storehouse_accounts(&rules, 1));
    building.fee_pending[milk] = 1;
    let mut book = crate::contracts::ContractBook::default();
    let first = super::spoil_place(&rules, &mut place, &mut book).unwrap();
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
    let second = super::spoil_place(&rules, &mut place, &mut book).unwrap();
    assert_eq!(second.measured[milk], 0);
    assert_eq!(place.buildings[slot].fee_pending[milk], 0);
    assert!(second.travelling.iter().any(|entry| entry.holding
        == crate::daily_ledger::SpoilageHolding::FeePending(slot)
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
    let mut accounts = crate::empty_storehouse_accounts(&rules, 2);
    accounts.pops[0][milk] = 1;
    accounts.pops[1][milk] = 1;
    building.stock[milk] = 2;
    building.storehouse_accounts = Some(accounts);
    let mut book = crate::contracts::ContractBook::default();
    assert_eq!(
        super::spoil_place(&rules, &mut place, &mut book)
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
        super::spoil_place(&rules, &mut place, &mut book)
            .unwrap()
            .measured[milk],
        0
    );
    assert_eq!(
        super::spoil_place(&rules, &mut place, &mut book)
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
    use crate::daily_production::HoldSplit;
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

#[test]
fn ck887_hay_keeps_twice_as_long_in_a_sound_barn_and_its_open_part_goes_at_the_same_pace() {
    let mut rules = crate::fixtures::shipped();
    let hay = crate::fixtures::good(&rules, "hay");
    rules.goods[hay].spoil_ppm = 100_000;
    let lost = |kind: &str, condition: u32| {
        let mut place = crate::fixtures::place(&rules, 1);
        for pop in &mut place.pops {
            pop.stock.fill(0);
        }
        let slot = crate::swap_tests::add_building(&rules, &mut place, kind, 1);
        crate::swap_tests::own(&mut place, slot, 0, 1);
        place.buildings[slot].stock[hay] = 1000;
        place.buildings[slot].condition.value = condition;
        // A cow's day opens one of the trusses and leaves 18.75 kg of it.
        let eater = crate::stored_feed::Eater {
            home: crate::stored_feed::Home::Building(slot),
            species: crate::grazing::tests::species(&rules, "cattle"),
            heads: 1,
            grazed: ck_sim::exact_ratio::ExactRatio::ZERO,
        };
        let prices = place.prices_milli.clone();
        let free =
            |at, _, good| u64::from(good == hay && at == crate::food_plan::GrainPlace::Share(slot));
        let feed = crate::stored_feed::reserve(&rules, &place, vec![eater], &prices, &free, false);
        let take = |place: &mut crate::PlaceState, building: usize, good: usize, units: u64| {
            place.buildings[building].stock[good] -= units;
            Ok(())
        };
        let feed = feed.unwrap().unwrap();
        feed.eat(&rules, &mut place, |_, eater| eater.heads, take)
            .unwrap();
        place.buildings[slot].stock[hay] = 1000;
        let mut book = crate::contracts::ContractBook::default();
        let losses = super::spoil_place(&rules, &mut place, &mut book).unwrap();
        let open = place.buildings[slot].recipe_state.open_feed.values();
        let grams = open.flat_map(crate::stored_feed::OpenFeed::grams);
        (
            losses.measured[hay],
            grams.map(|(_, grams)| grams).sum::<u64>(),
        )
    };
    let sound = 120_000;
    // Stacks outside the farm lose a tenth, and those in a barn half of that while it stands well.
    assert_eq!(lost("farm", sound), (100, 16_875));
    assert_eq!(lost("barn", sound), (50, 17_812));
    let (units, grams) = lost("barn", sound / 10);
    assert!(units > 50 && grams < 17_812, "{units} {grams}");
}
