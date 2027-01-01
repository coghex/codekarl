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
fn ck886_the_world_counts_what_starves_in_a_closing_payday() {
    let mut rules = fixtures::shipped();
    let mut species = rules.herd_species.iter();
    let cattle = species.position(|item| item.animal == "cattle").unwrap();
    let species = &mut rules.herd_species[cattle];
    (species.births_pm_year, species.deaths_pm_year) = (0, 0);
    let mut kinds = rules.buildings.iter();
    let methods = &kinds.find(|kind| kind.id == "farm").unwrap().methods;
    let mut methods = methods.iter();
    let herding = methods.position(|method| method.id == "cattle_herding");
    let herding = herding.unwrap();
    let mut place = fixtures::place(&rules, 2);
    // The first farm owes the second's owner more than it is worth. Three weak animals owe a death and a part of one together.
    let farms = [2_u64, 1].map(|heads| {
        let pop = 2 - usize::try_from(heads).unwrap();
        let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
        swap_tests::own(&mut place, farm, pop, 1);
        let building = &mut place.buildings[farm];
        building.method_levels[herding] = 1;
        sync_levels(&rules, building);
        for record in &mut building.level_records {
            record.ground = Some("pasture".into());
        }
        building.herds = vec![0; rules.herd_species.len()];
        building.herd_birth_carries = building.herds.clone();
        building.herd_death_carries = building.herds.clone();
        building.herds[cattle] = heads;
        let weak = herd_condition::Condition {
            points: 200_000,
            starving: 1_300_000,
            ..Default::default()
        };
        building.recipe_state.conditions.set(cattle, weak);
        farm
    });
    let owed = BTreeMap::from([(1, 1_000_000_000_000)]);
    place.buildings[farms[0]].wage_arrears = owed;
    prepare_test_people(&mut place);
    let mut state = fixtures::world(vec![place]);
    let ledger = run_closing_payday(&rules, &mut state, fixtures::noon(768, 4, 1)).unwrap();
    let buildings = &state.places[0].buildings;
    assert!(buildings[farms[0]].abandoned);
    assert_eq!(farms.map(|farm| buildings[farm].herds[cattle]), [0, 2]);
    let place = &ledger.places[0];
    for (before, after, slaughtered, starved, held) in [
        (
            &ledger.herds_before,
            &ledger.herds_after,
            &ledger.herd_slaughter,
            &ledger.herd_starved,
            &ledger.held_starved,
        ),
        (
            &place.herds_before,
            &place.herds_after,
            &place.herd_slaughter,
            &place.herd_starved,
            &place.held_starved,
        ),
    ] {
        let count = [before, after, slaughtered, starved, held].map(|heads| heads[cattle]);
        assert_eq!(count, [3, 2, 0, 1, 0]);
    }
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

/// Give the place a one-level farm of method 0 worked by a peasant man and woman, who own it.
fn worked_farm(rules: &Rules, place: &mut PlaceState) -> usize {
    use crate::{population::Sex, swap_tests::PEASANT};
    let farm = swap_tests::add_building(rules, place, "farm", 1);
    let definition = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let building = &mut place.buildings[farm];
    building.units = definition.methods[0].size_units;
    building.method_levels[0] = 1;
    sync_levels(rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    for sex in [Sex::Man, Sex::Woman] {
        assert!(building.employment[PEASANT].add_sex_job("peasant_labour", sex, 1));
    }
    place.pops[PEASANT].employment[farm] = building.employment[PEASANT].clone();
    farm
}

/// Run payday's liquidation over every building and its wage offers, then what the next noon and a load read of the away
/// workers' places.
fn liquidate_and_read_held_places(rules: &Rules, state: &mut EconomyState, debtor: usize) {
    use crate::swap_tests::{PEASANT, THIRD};
    let place = &mut state.places[0];
    place.buildings[debtor]
        .wage_arrears
        .insert(u32::try_from(THIRD).unwrap(), u64::MAX);
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    for building in 0..place.buildings.len() {
        liquidate_insolvent(
            rules,
            place,
            building,
            &FarmlandQuality::uniform(rules.fertility_reference_pm),
            &mut ledger,
        )
        .unwrap();
        assert_eq!(place.buildings[building].abandoned, building == debtor);
    }
    wage_offers::commit_wage_offers(
        rules,
        place,
        None,
        3,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    // The dead farm offers a peasant enough, so a worker who came back with a claim on it would be hired there again.
    let pop = &place.pops[PEASANT];
    let minimum = wages::pop_minimum_wage(rules, &place.prices_milli, pop, &pop.kind).unwrap();
    assert!(place.buildings[debtor].wage_offers["peasant_labour"] >= minimum);
    trade::accumulate_sick_days(rules, place).unwrap();
    daily_production::sample_attendance(place, true).unwrap();
    assert!(place_ageing::rosters(rules, place, PEASANT).is_some());
    assert!(food_energy::household_staffing(rules, place, PEASANT).is_some());
    validate_trade_state(rules, state).unwrap();
    // The trip's destination has no wage offers in this fixture, so the building checks load the home place alone.
    let home = fixtures::world(vec![state.places[0].clone()]);
    validate_wage_state(rules, &home).unwrap();
    validate_level_records(rules, &home).unwrap();
}

/// The peasants' adults are all at home, and nobody works in the liquidated building.
fn assert_home_without_a_job(state: &EconomyState, debtor: usize) {
    use crate::swap_tests::PEASANT;
    let place = &state.places[0];
    let pop = &place.pops[PEASANT];
    assert_eq!(place.trade.held(PEASANT), 0);
    let home = pop.disease_state.home_adults().unwrap().unwrap();
    assert_eq!(
        (home.men, home.women),
        (pop.cells.men.adults, pop.cells.women.adults)
    );
    for (pop, entry) in place.pops.iter().zip(&place.buildings[debtor].employment) {
        assert_eq!(entry, &Employment::default());
        assert_eq!(&pop.employment[debtor], entry);
    }
}

#[test]
fn liquidation_releases_a_hand_away_on_a_trade_job() {
    use crate::{
        expedition_tests::{at, hours, two_places},
        population::Sex,
        swap_tests::{PEASANT, good, herd_rules},
    };
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let farm = worked_farm(&rules, &mut state.places[0]);
    let slot = u32::try_from(farm).unwrap();
    state.places[0].pops[PEASANT].stock[good(&rules, "hardwood")] = 2;
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(10, 5)))
        .unwrap();
    run_trade_hour(&rules, &mut state, at(10, 5)).unwrap();
    // Departure picks the unemployed first, so the hand's row is given the farm place by hand.
    let hands = state.places[0].trade.jobs[0].hands.as_mut().unwrap();
    assert_eq!((hands.count, hands.rows[0].sex), (1, Sex::Man));
    let left_unemployed = hands.rows[0].clone();
    assert!(left_unemployed.building.is_none());
    hands.rows[0].building = Some(slot);
    hands.rows[0].job = Some("peasant_labour".into());
    hands.by_building = vec![(slot, 1)];
    validate_trade_state(&rules, &state).unwrap();

    liquidate_and_read_held_places(&rules, &mut state, farm);
    let hands = state.places[0].trade.jobs[0].hands.as_ref().unwrap();
    assert_eq!(hands.rows, [left_unemployed]);
    assert!(hands.by_building.is_empty());

    run_trade_hour(&rules, &mut state, at(10, 9)).unwrap();
    assert!(state.places[0].trade.jobs.is_empty());
    assert_home_without_a_job(&state, farm);
}

#[test]
fn liquidation_releases_a_worker_away_on_an_expedition() {
    use crate::{
        expedition_tests::{at, hours, the_plan, tick, two_places},
        population::Sex,
        swap_tests::{PEASANT, good, herd_rules},
    };
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let farm = worked_farm(&rules, &mut state.places[0]);
    let solvent = worked_farm(&rules, &mut state.places[0]);
    let slots = [farm, solvent].map(|slot| u32::try_from(slot).unwrap());
    // Four fish end the trade at its first noon, so the trip is home the same day.
    let mut plan = the_plan(&rules, 6, 5);
    plan.wanted[good(&rules, "white_fish")] = 4;
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    // The man holds a place in the farm that fails, the woman one in the farm that does not.
    let group = &mut state.places[0].trade.expeditions[0].groups[0];
    assert_eq!(group.rows.len(), 2);
    let left_unemployed = group.rows.clone();
    for row in &mut group.rows {
        assert_eq!(row.count, 1);
        row.building = Some(slots[usize::from(row.sex == Sex::Woman)]);
        row.job = Some("peasant_labour".into());
    }
    group.by_building = slots.map(|slot| (slot, 1)).to_vec();
    validate_trade_state(&rules, &state).unwrap();
    let held = state.places[0].trade.expeditions[0].groups[0].rows.clone();
    let kept = state.places[0].buildings[solvent].employment.clone();

    liquidate_and_read_held_places(&rules, &mut state, farm);
    let group = &state.places[0].trade.expeditions[0].groups[0];
    assert_eq!(group.by_building, [(slots[1], 1)]);
    for ((row, held), left) in group.rows.iter().zip(&held).zip(&left_unemployed) {
        assert_eq!(row, if row.sex == Sex::Man { left } else { held });
    }

    for hour in 6..24 {
        tick(&rules, &mut state, at(10, hour));
    }
    assert!(state.places[0].trade.expeditions.is_empty());
    assert_home_without_a_job(&state, farm);
    assert_eq!(state.places[0].buildings[solvent].employment, kept);
}
