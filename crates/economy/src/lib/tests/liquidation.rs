//! Tests for liquidation.

use super::*;

#[test]
fn insolvent_building_awards_stock_and_releases_workers() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    def.methods[0].annual_output.clear();
    def.herds.clear();
    let place = &mut state.places[0];
    place.pops[0].workers = 10;
    place.pops[0].stock.fill(0);
    let old_owner_stock = place.pops[1].stock.clone();
    let building = &mut place.buildings[1];
    building.herds.fill(0);
    building.stock.fill(0);
    building.stock[0] = 5;
    building.recipe_state.stock_spoilage.set(0, 500_000);
    building.wage_arrears.insert(0, 10_000);
    let mut held_place = place.clone();
    for (index, pop) in held_place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
    }
    let mut book = contracts::ContractBook::default();
    book.capture_estate(&held_place, 1).unwrap();
    assert_eq!(
        book.estates[&2].buildings[&1][&contracts::Resource::Good(0)],
        5
    );
    held_place.buildings[1].stock[0] += 3;
    held_place.buildings[1].condition.repair_intent = Some(building_condition::RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::new(),
        plan: None,
    });
    held_place.buildings[1]
        .condition
        .repair_reserve
        .entry(building_condition::RepairSource::Building)
        .or_default()
        .insert(
            0,
            building_condition::RepairReserveLot::new(2000, 0, 3).unwrap(),
        );
    let locks = contracts::PlaceEstateLocks::snapshot(&held_place, &book).unwrap();
    let mut held_ledger =
        PlaceProductionLedger::new(&held_place.id, rules.goods.len(), rules.herd_species.len());
    liquidate_insolvent_with_locks(
        &rules,
        &mut held_place,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut held_ledger,
        Date {
            year: 1,
            month: 1,
            day: 1,
            hour: 12,
        },
        &locks,
    )
    .unwrap();
    assert!(held_place.buildings[1].abandoned);
    assert!(held_place.buildings[1].condition.repair_intent.is_none());
    assert!(held_place.buildings[1].condition.repair_reserve.is_empty());
    assert_eq!(held_place.buildings[1].stock[0], 5);
    assert_eq!(held_place.pops[0].stock[0], 3);
    assert_eq!(
        held_place.buildings[1].recipe_state.stock_spoilage.get(0),
        312_500
    );
    assert_eq!(
        held_place.pops[0].consumption.stock_spoilage.get(0),
        187_500
    );
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    liquidate_insolvent(
        &rules,
        place,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut ledger,
    )
    .unwrap();
    assert!(place.buildings[1].abandoned);
    assert!(place.buildings[1].heir.is_none());
    assert_eq!(place.buildings[1].stock[0], 0);
    assert!(place.buildings[1].wage_arrears.is_empty());
    assert_eq!(place.pops[0].stock[0], 5);
    assert_eq!(place.buildings[1].recipe_state.stock_spoilage.get(0), 0);
    assert_eq!(place.pops[0].consumption.stock_spoilage.get(0), 500_000);
    assert_eq!(place.pops[1].stock, old_owner_stock);
    assert_eq!(place.pops[1].employment[1].workers, 0);
}

#[test]
fn business_value_counts_herd_heads_at_base_prices_without_automatic_products() {
    let (mut rules, mut state) = daily_accounting_fixture();
    rules
        .goods
        .iter_mut()
        .find(|g| g.id == "food")
        .unwrap()
        .base_price = 100;
    rules
        .goods
        .iter_mut()
        .find(|g| g.id == "cattle")
        .unwrap()
        .base_price = 2_400;
    rules
        .goods
        .iter_mut()
        .find(|g| g.id == "cow_milk")
        .unwrap()
        .base_price = 40;
    rules.herd_species[0].products = vec![HerdProduct {
        good: "cow_milk".into(),
        amount_milli: Some(72_000),
        season: None,
        month: Some(6),
    }];
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.methods[0].annual_output = BTreeMap::from([("food".into(), 600)]);
    let place = &mut state.places[0];
    place.buildings[1].herds = vec![12, 0, 0];
    let value = wage_offers::business_value(
        &rules,
        place,
        &place.buildings[1],
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    let mut without_herd = place.buildings[1].clone();
    without_herd.herds.fill(0);
    let empty_value = wage_offers::business_value(
        &rules,
        place,
        &without_herd,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    assert_eq!(value - empty_value, 12 * 2_400_000);
}

/// A farm of two cattle that owes its two owners' pops as much each, beside a pasture with room, a level of the first.
fn two_creditors_of_a_herd() -> (Rules, EconomyState) {
    let (mut rules, mut state) = daily_accounting_fixture();
    let definition = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    definition.methods[0].annual_output.clear();
    let mut cattle_herding = definition.methods[0].clone();
    cattle_herding.id = "cattle_herding".into();
    cattle_herding.size_units = 1;
    cattle_herding.herding = Some("cattle".into());
    cattle_herding.herding_terrain = vec!["pasture".into()];
    cattle_herding.herding_land_size = Some(2);
    cattle_herding.producer = Some("peasant_labour".into());
    definition.methods.push(cattle_herding);
    let method_count = definition.methods.len();
    let place = &mut state.places[0];
    for building in &mut place.buildings {
        if building.kind == "farm" {
            building.method_levels.resize(method_count, 0);
        }
    }
    place.pops[0].workers = 1000;
    let mut third = place.pops[0].clone();
    third.stock.fill(0);
    third.employment = vec![Employment::default(); 3];
    place.pops.push(third);
    for building in &mut place.buildings {
        building.employment.push(Employment::default());
    }
    let mut target = place.buildings[1].clone();
    target.herds.fill(0);
    target.units = 1;
    target.method_levels = vec![0, 1];
    target.level_records = vec![level(0, 1, Some("pasture"), MATURE_PAYDAYS)].into();
    target.stock.fill(0);
    target.employment = vec![
        Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
            workers: 1,
            labour: BTreeMap::new(),
        },
        Employment::default(),
        Employment::default(),
    ];
    target.wage_arrears.clear();
    place.buildings.push(target);
    place.pops[0]
        .employment
        .push(place.buildings[2].employment[0].clone());
    place.pops[1].employment.push(Employment::default());
    let debtor = &mut place.buildings[1];
    debtor.herds = vec![2, 0, 0];
    debtor.stock.fill(0);
    debtor.wage_arrears = BTreeMap::from([(0, 100_000_000), (2, 100_000_000)]);
    (rules, state)
}

#[test]
fn liquidation_places_a_head_in_a_creditors_herd_and_butchers_the_other() {
    let (rules, mut state) = two_creditors_of_a_herd();
    let place = &mut state.places[0];
    let beef = rules
        .goods
        .iter()
        .position(|good| good.id == "beef")
        .unwrap();
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    liquidate_insolvent(
        &rules,
        place,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut ledger,
    )
    .unwrap();
    assert_eq!(place.buildings[2].herds[0], 1);
    assert_eq!(ledger.herd_slaughter[0], 1);
    assert_eq!(
        place.pops[2].stock[beef],
        rules.herd_species[0]
            .yields
            .iter()
            .find(|item| item.good == "beef")
            .unwrap()
            .units
    );
}

#[test]
fn ck886_liquidated_animals_join_a_shared_herd_at_once_and_the_rest_give_their_wool() {
    let (mut rules, mut state) = two_creditors_of_a_herd();
    fixtures::shear_cattle(&mut rules);
    let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    farm.unwrap().methods[0].producer = Some("peasant_labour".into());
    let wool = rules.goods.iter().position(|good| good.id == "wool");
    let settle = |place: &mut PlaceState| {
        let mut ledger =
            PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
        let quality = FarmlandQuality::uniform(rules.fertility_reference_pm);
        liquidate_insolvent(&rules, place, 1, &quality, &mut ledger).unwrap();
        ledger
    };
    let weak = |points| herd_condition::Condition {
        points,
        starving: 1_300_000,
        ..Default::default()
    };
    let place = &mut state.places[0];
    place.buildings[1]
        .recipe_state
        .conditions
        .set(0, weak(200_003));
    place.buildings[1]
        .recipe_state
        .fleece
        .insert("cattle".into(), 24_000);
    // The third pop has no herd of its own: its head is cut up, and gives a pound of the pound and a half on it.
    let mut alone = place.clone();
    let ledger = settle(&mut alone);
    assert_eq!(ledger.herd_slaughter[0], 1);
    assert_eq!(ledger.produced[wool.unwrap()], 1);
    // With a share in the pasture both heads go to it, and their owed deaths with its own make one.
    place.buildings[2].herds = vec![1, 0, 0];
    place.buildings[2]
        .recipe_state
        .conditions
        .set(0, weak(200_000));
    let share = place.buildings[2].employment[0].clone();
    place.pops[2].employment[2] = share.clone();
    place.buildings[2].employment[2] = share;
    let ledger = settle(place);
    let condition = place.buildings[2].recipe_state.conditions.of(0);
    assert_eq!((ledger.herd_slaughter[0], ledger.herd_starved[0]), (0, 1));
    assert_eq!(place.buildings[2].herds[0], 2);
    assert_eq!((condition.points, condition.starving), (200_002, 100_000));
}

#[test]
fn liquidation_overflow_cannot_return_to_debtor_or_former_owner() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    def.methods[0].annual_output.clear();
    def.herds.clear();
    let place = &mut state.places[0];
    place.buildings.remove(0);
    for pop in &mut place.pops {
        pop.employment.remove(0);
    }
    place.pops[0].stock[0] = 1;
    let old_owner_stock = place.pops[1].stock.clone();
    let building = &mut place.buildings[0];
    building.herds.fill(0);
    building.stock.fill(0);
    building.stock[0] = 5;
    building.wage_arrears.insert(0, 10_000);
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    liquidate_insolvent(
        &rules,
        place,
        0,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut ledger,
    )
    .unwrap();
    assert_eq!(place.buildings[0].stock[0], 0);
    assert_eq!(place.pops[1].stock, old_owner_stock);
    assert_eq!(ledger.lost[0], 5);
}

#[test]
fn butchered_liquidation_overflow_cannot_reach_former_owner() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    def.methods[0].annual_output.clear();
    let place = &mut state.places[0];
    place.buildings.remove(0);
    for pop in &mut place.pops {
        pop.employment.remove(0);
    }
    let beef = rules
        .goods
        .iter()
        .position(|good| good.id == "beef")
        .unwrap();
    place.pops[0].stock[beef] = u64::MAX / 1000;
    let owner_stock = place.pops[1].stock.clone();
    let debtor = &mut place.buildings[0];
    debtor.stock.fill(0);
    debtor.herds = vec![1, 0, 0];
    debtor.wage_arrears.insert(0, u64::MAX);
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    liquidate_insolvent(
        &rules,
        place,
        0,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut ledger,
    )
    .unwrap();
    assert_eq!(ledger.herd_slaughter[0], 1);
    assert_eq!(place.pops[1].stock, owner_stock);
    assert!(ledger.lost[beef] > 0);
}
