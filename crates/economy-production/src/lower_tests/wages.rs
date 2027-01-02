//! Tests for wages.

use crate::fixtures::{daily_accounting_fixture, stock_daily_fixture_upkeep};
use crate::wage_payments::pay_committed_wages;
use crate::{Employment, FarmlandQuality, LandCounts, PlaceState, wage_offers};
use std::collections::BTreeMap;

#[test]
fn payday_pays_creditor_before_owner_and_owner_shortfall_expires() {
    let (rules, mut state) = daily_accounting_fixture();
    let place = &mut state.places[0];
    for pop in &mut place.pops {
        pop.workers = 100;
        pop.stock.fill(0);
    }
    let building = &mut place.buildings[1];
    for entry in &mut building.employment {
        entry.jobs = BTreeMap::from([("peasant_labour".into(), 1)]);
        entry.workers = 1;
    }
    building.stock.fill(0);
    building.wage_offers.insert("peasant_labour".into(), 8_000);
    let mut output = vec![0; rules.goods.len()];
    output[0] = 8;
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let overflow = pay_committed_wages(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        building,
        def,
        1,
        &output,
        &[],
        30,
        &[1000, 0],
    )
    .unwrap();
    assert!(overflow.is_empty());
    assert_eq!(place.pops[0].stock[0], 0);
    assert_eq!(place.pops[1].stock[0], 8);
    assert!(building.wage_arrears.is_empty());
}

#[test]
fn payday_settles_arrears_from_output_then_stock_before_current_wages() {
    let (rules, mut state) = daily_accounting_fixture();
    let place = &mut state.places[0];
    for pop in &mut place.pops {
        pop.workers = 100;
        pop.stock.fill(0);
    }
    let building = &mut place.buildings[1];
    for entry in &mut building.employment {
        entry.jobs = BTreeMap::from([("peasant_labour".into(), 1)]);
        entry.workers = 1;
    }
    building.stock.fill(0);
    building.stock[0] = 5;
    building.wage_offers.insert("peasant_labour".into(), 8_000);
    building.wage_arrears = BTreeMap::from([(0, 4_000), (1, 4_000)]);
    let mut output = vec![0; rules.goods.len()];
    output[0] = 3;
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let overflow = pay_committed_wages(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        building,
        def,
        1,
        &output,
        &[],
        30,
        &[0, 0],
    )
    .unwrap();
    assert!(overflow.is_empty());
    assert_eq!((place.pops[0].stock[0], place.pops[1].stock[0]), (4, 4));
    assert_eq!(building.stock[0], 0);
    assert_eq!(
        building.wage_arrears,
        BTreeMap::from([(0, 8_000), (1, 8_000)])
    );
}

#[test]
fn wage_offers_share_one_building_profit_across_levels() {
    let (mut rules, mut state) = daily_accounting_fixture();
    stock_daily_fixture_upkeep(&mut rules, &mut state);
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.herds.clear();
    let method = &mut def.methods[0];
    method.grows = true;
    method.annual_output = BTreeMap::from([("food".to_owned(), 1200)]);
    method.jobs[0].places = 2;
    method.jobs[0].pop_types = vec!["absent".into()];
    let mut second = method.clone();
    second.id = "other".into();
    second.annual_output.insert("food".into(), 0);
    second.jobs[0].places = 1;
    def.methods.push(second);
    let building = &mut state.places[0].buildings[1];
    building.method_levels = vec![1, 1];
    building.levels = 2;
    let mut record = building.level_records[0].clone();
    record.number = 1;
    record.method = 1;
    building.level_records.push(record);
    let quality = rules.fertility_reference_pm;
    wage_offers::commit_wage_offers(
        &rules,
        &mut state.places[0],
        None,
        1,
        &FarmlandQuality::uniform(quality),
    )
    .unwrap();
    assert_eq!(
        state.places[0].buildings[1].wage_offers["peasant_labour"],
        13_333
    );
    state.places[0].buildings[1].level_records[1].paused = true;
    wage_offers::commit_wage_offers(
        &rules,
        &mut state.places[0],
        None,
        1,
        &FarmlandQuality::uniform(quality),
    )
    .unwrap();
    assert_eq!(
        state.places[0].buildings[1].wage_offers["peasant_labour"],
        20_000
    );
}

#[test]
fn committed_offers_use_last_rival_and_cap_at_profit() {
    let (mut rules, mut state) = daily_accounting_fixture();
    stock_daily_fixture_upkeep(&mut rules, &mut state);
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.herds.clear();
    def.methods[0].grows = true;
    def.methods[0].annual_output = BTreeMap::from([("food".into(), 1200)]);
    let place = &mut state.places[0];
    let mut rival = place.buildings[1].clone();
    rival.wage_offers.insert("peasant_labour".into(), 8_000);
    place.buildings.push(rival);
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
    }
    wage_offers::commit_wage_offers(
        &rules,
        place,
        None,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    assert_eq!(place.buildings[1].wage_offers["peasant_labour"], 8_000);
    place.buildings[2]
        .wage_offers
        .insert("peasant_labour".into(), 12_000);
    wage_offers::commit_wage_offers(
        &rules,
        place,
        None,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    assert_eq!(place.buildings[1].wage_offers["peasant_labour"], 10_000);
}

#[test]
fn committed_offer_uses_household_minimum_as_a_floor() {
    let (mut rules, mut state) = daily_accounting_fixture();
    stock_daily_fixture_upkeep(&mut rules, &mut state);
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.herds.clear();
    def.methods[0].grows = true;
    def.methods[0].annual_output = BTreeMap::from([("food".into(), 1200)]);
    let place = &mut state.places[0];
    place.pops[0].consumption.necessities_pm = 1000;
    place.pops[0].consumption.food_part_pm = 1000;
    place.pops[1].consumption.necessities_pm = 1000;
    place.pops[1].consumption.food_part_pm = 1000;
    wage_offers::commit_wage_offers(
        &rules,
        place,
        None,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    assert_eq!(place.buildings[1].wage_offers["peasant_labour"], 4_000);
    rules.pop_types[0].min_wage_pm = 250;
    wage_offers::commit_wage_offers(
        &rules,
        place,
        None,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    // The kcal reference basket makes this household's minimum 6,000.
    assert_eq!(place.buildings[1].wage_offers["peasant_labour"], 6_000);
}

/// Monks ask no wage, and what their own work pays draws nobody from a job they share with labourers (CK-818).
#[test]
fn ck818_a_job_shared_with_monks_offers_what_its_paid_kinds_need() {
    let (mut rules, mut state) = daily_accounting_fixture();
    stock_daily_fixture_upkeep(&mut rules, &mut state);
    let mut clergy = rules.pop_types[0].clone();
    clergy.id = "clergy".into();
    rules.pop_types[0].min_wage_pm = 250;
    rules.pop_types.push(clergy);
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.herds.clear();
    def.methods[0].grows = true;
    def.methods[0].annual_output = BTreeMap::from([("food".into(), 1200)]);
    let mut house = def.clone();
    house.id = "house".into();
    house.methods[0].jobs[0].pop_types = vec!["clergy".into()];
    def.methods[0].jobs[0].pop_types = vec!["peasant".into(), "clergy".into()];
    rules.buildings.push(house);
    let place = &mut state.places[0];
    let mut house = place.buildings[1].clone();
    house.kind = "house".into();
    house.wage_offers.insert("peasant_labour".into(), 9_000);
    place.buildings.push(house);
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
        pop.consumption.necessities_pm = 1000;
        pop.consumption.food_part_pm = 1000;
    }
    place.pops[1].kind = "clergy".into();
    let offer = |place: &mut PlaceState| {
        let quality = FarmlandQuality::uniform(rules.fertility_reference_pm);
        // The other building's offer stays as it is.
        let house = place.buildings[2].clone();
        wage_offers::commit_wage_offers(&rules, place, None, 1, &quality).unwrap();
        place.buildings[2] = house;
        place.buildings[1].wage_offers["peasant_labour"]
    };
    assert_eq!(offer(place), 6_000);
    // A household that starves asks for nothing, as before.
    place.pops[0].consumption.food_part_pm = 0;
    assert_eq!(offer(place), 4_000);
    // Beside monks alone the job offers its share.
    place.pops[0].consumption.food_part_pm = 1000;
    (place.pops[0].workers, place.pops[0].dependents) = (0, 0);
    assert_eq!(offer(place), 4_000);
}

#[test]
fn no_working_level_prices_the_best_available_method() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.herds.clear();
    let method = &mut def.methods[0];
    method.grows = true;
    method.resource = "none".into();
    method.annual_output = BTreeMap::from([("food".into(), 1200)]);
    method.jobs[0].pop_types = vec!["absent".into()];
    let mut better = method.clone();
    better.id = "better".into();
    better.annual_output.insert("food".into(), 2400);
    def.methods.push(better);
    let farm = &mut state.places[0].buildings[1];
    farm.levels = 0;
    farm.method_levels = vec![0, 0];
    farm.level_records.clear();
    farm.herds.fill(0);
    wage_offers::commit_wage_offers(
        &rules,
        &mut state.places[0],
        Some(&LandCounts::default()),
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    assert_eq!(
        state.places[0].buildings[1].wage_offers["peasant_labour"],
        8_000
    );
}

#[test]
fn zero_ground_building_commits_zero_for_every_job() {
    let (rules, mut state) = daily_accounting_fixture();
    let place = &mut state.places[0];
    let farm = &mut place.buildings[1];
    farm.units = 0;
    farm.levels = 0;
    farm.method_levels.fill(0);
    farm.level_records.clear();
    farm.herds.fill(0);
    wage_offers::commit_wage_offers(
        &rules,
        place,
        Some(&LandCounts::default()),
        1,
        &FarmlandQuality::uniform(0),
    )
    .unwrap();
    assert_eq!(
        place.buildings[1].wage_offers,
        BTreeMap::from([("peasant_labour".into(), 0)])
    );
}
