//! Tests for storehouse fees.

use super::*;
use ck_economy_consumption::internal::testing::move_open_positions_with_floors;

#[test]
fn ck519_new_year_resets_the_previous_upkeep_schedule_before_daily_work() {
    let (rules, mut carried) = daily_storehouse_fee_state();
    let mut year = upkeep::YearToDate::default();
    year.add_day_micro(365_000_000).unwrap();
    year.schedule(100_000, 1, 365).unwrap();
    carried.places[0].buildings[0].level_records[0]
        .upkeep_year
        .insert("tools".into(), year);
    let mut fresh = carried.clone();
    fresh.places[0].buildings[0].level_records[0]
        .upkeep_year
        .clear();
    let jan = Date {
        year: 772,
        month: 1,
        day: 1,
        hour: 12,
    };
    let carried_ledger = run_daily_economy(&rules, &mut carried, jan).unwrap();
    let fresh_ledger = run_daily_economy(&rules, &mut fresh, jan).unwrap();
    assert_eq!(carried_ledger, fresh_ledger);
    assert_eq!(carried, fresh);
}

#[test]
fn first_of_month_storehouse_fee_uses_staff_hired_that_day() {
    let (mut rules, mut state) = daily_storehouse_fee_state();
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    rules.goods[oats].hunger_centi = 0;
    rules.goods[oats].spoil_ppm = 0;
    // This witness isolates storehouse fees from food draws, of people and of animals.
    rules.goods[oats].kcal = 0;
    rules.animal_feed = stored_feed::AnimalFeed::default();
    // The isolated non-food fixture must not retain oats as a diet entry.
    for profile in rules.diet_profiles.values_mut() {
        if let Some(share) = profile.remove("oats") {
            *profile.values_mut().next().unwrap() += share;
        }
    }
    let place = &mut state.places[0];
    let storehouse_index = place
        .buildings
        .iter()
        .position(|building| building.kind == "storehouse")
        .unwrap();
    let storehouse = &mut place.buildings[storehouse_index];
    storehouse.employment[0].workers = 0;
    storehouse.stock[oats] = 1_000;
    storehouse
        .recipe_state
        .communal_spoilage
        .set(u32::try_from(oats).unwrap(), 500_000);
    let accounts = storehouse.storehouse_accounts.as_mut().unwrap();
    for account in &mut accounts.pops {
        account[oats] = 0;
    }
    accounts.communal[oats] = 1_000;
    place.pops[0].employment[storehouse_index].workers = 0;

    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let place = &state.places[0];
    let storehouse = &place.buildings[storehouse_index];
    assert_eq!(storehouse.employment[0].workers, 1);
    assert_eq!(
        storehouse.storehouse_accounts.as_ref().unwrap().communal[oats],
        990
    );
    assert_eq!(
        storehouse
            .recipe_state
            .communal_spoilage
            .get(u32::try_from(oats).unwrap()),
        495_000
    );
    assert_eq!(fee_spoilage(storehouse, u32::try_from(oats).unwrap()), 0);
    assert_eq!(
        place.pops[0]
            .consumption
            .stock_spoilage
            .get(u32::try_from(oats).unwrap()),
        5_000
    );
    assert_eq!(storehouse.wage_history[0], 1_000_000);
    assert_eq!(storehouse.paid_history[0], 1);
    assert_eq!(storehouse.paid_years[0], 768);
    assert_eq!(ledger.lost[oats], 0);
    let monthly = ledger.places[0]
        .daily
        .as_ref()
        .unwrap()
        .segments
        .iter()
        .find(|segment| segment.phase == ck_economy_world::daily_ledger::Phase::Monthly)
        .unwrap();
    assert_eq!(monthly.left["fees paid"][oats], 10);
    assert_eq!(monthly.entered["fees received"][oats], 10);
    assert!(monthly.reconciles());
}

#[test]
fn ck518_seeded_fee_ages_before_keeper_payday() {
    let (mut rules, mut state) = daily_storehouse_fee_state();
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    rules.goods[oats].hunger_centi = 0;
    rules.goods[oats].kcal = 0;
    rules.goods[oats].spoil_ppm = 105;
    rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "storehouse")
        .unwrap()
        .spoil_pm = SpoilageModifiers::default();
    for profile in rules.diet_profiles.values_mut() {
        if let Some(share) = profile.remove("oats") {
            *profile.values_mut().next().unwrap() += share;
        }
    }
    let place = &mut state.places[0];
    for pop in &mut place.pops {
        pop.stock[oats] = 0;
    }
    for building in &mut place.buildings {
        building.stock[oats] = 0;
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.communal[oats] = 0;
            for account in &mut accounts.pops {
                account[oats] = 0;
            }
        }
    }
    let slot = place
        .buildings
        .iter()
        .position(|building| building.kind == "storehouse")
        .unwrap();
    place.buildings[slot].employment[0].workers = 0;
    place.pops[0].employment[slot].workers = 0;
    place.buildings[slot].fee_pending[oats] = 2;
    set_fee_spoilage(
        &mut place.buildings[slot],
        u32::try_from(oats).unwrap(),
        500_000,
    );
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let place = &state.places[0];
    assert_eq!(place.buildings[slot].fee_pending[oats], 0);
    assert_eq!(
        fee_spoilage(&place.buildings[slot], u32::try_from(oats).unwrap()),
        0
    );
    assert_eq!(place.pops[0].stock[oats], 2);
    assert_eq!(
        place.pops[0]
            .consumption
            .stock_spoilage
            .get(u32::try_from(oats).unwrap()),
        500_210
    );
    assert_eq!(ledger.unpaid_wages[oats], 0);
}

#[test]
fn first_of_month_fee_with_no_staff_keeps_the_fee_and_wage_slot() {
    let (mut rules, mut state) = daily_storehouse_fee_state();
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    rules.goods[oats].hunger_centi = 0;
    rules.goods[oats].spoil_ppm = 0;
    // This witness isolates storehouse fees from food draws, of people and of animals.
    rules.goods[oats].kcal = 0;
    rules.animal_feed = stored_feed::AnimalFeed::default();
    // The isolated non-food fixture must not retain oats as a diet entry.
    for profile in rules.diet_profiles.values_mut() {
        if let Some(share) = profile.remove("oats") {
            *profile.values_mut().next().unwrap() += share;
        }
    }
    let place = &mut state.places[0];
    let storehouse_index = 2;
    let storehouse = &mut place.buildings[storehouse_index];
    storehouse.levels = 0;
    storehouse.employment.fill(Employment::default());
    storehouse.wage_history[0] = 777;
    storehouse.paid_history[0] = 9;
    storehouse.paid_years[0] = 767;
    storehouse.stock[oats] = 100;
    storehouse
        .recipe_state
        .communal_spoilage
        .set(u32::try_from(oats).unwrap(), 500_000);
    storehouse.storehouse_accounts.as_mut().unwrap().communal[oats] = 100;
    for employment in &mut place.pops {
        employment.employment[storehouse_index] = Employment::default();
    }

    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let storehouse = &state.places[0].buildings[storehouse_index];
    assert_eq!(storehouse.wage_history[0], 777);
    assert_eq!(storehouse.paid_history[0], 9);
    assert_eq!(storehouse.paid_years[0], 767);
    assert_eq!(storehouse.fee_pending[oats], 1);
    assert_eq!(
        fee_spoilage(storehouse, u32::try_from(oats).unwrap()),
        5_000
    );
    assert_eq!(
        storehouse
            .recipe_state
            .communal_spoilage
            .get(u32::try_from(oats).unwrap()),
        495_000
    );
    assert_eq!(
        storehouse.storehouse_accounts.as_ref().unwrap().communal[oats],
        99
    );
    assert_eq!(ledger.unpaid_wages[oats], 1);
    assert_eq!(ledger.places[0].unpaid_wages[oats], 1);
}

#[test]
fn emergency_supper_receipt_does_not_fund_the_earlier_noon_fee() {
    let (mut rules, mut state) = daily_storehouse_fee_state();
    let beef = rules
        .goods
        .iter()
        .position(|good| good.id == "beef")
        .unwrap();
    rules.hire_pm = 0;
    rules.goods[beef].pop_limit_milli = 2_000;
    let place = &mut state.places[0];
    place.pops[0].consumption.necessities_pm = 0;
    place.buildings[0].herds.fill(0);
    place.buildings[0].herds[0] = 1;
    place.buildings[2].levels = 0;
    place.buildings[2].employment.fill(Employment::default());
    for pop in &mut place.pops {
        pop.employment[2] = Employment::default();
    }
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let entry = &ledger.places[0];
    assert_eq!(entry.production_stock_after[beef], 0);
    assert!(ledger.supper_consumption.as_ref().unwrap().butchered[beef] > 0);
    assert_eq!(entry.intervening_stock_change[beef], 0);
    assert_eq!(entry.settlement_stock_change[beef], 0);
    let supper = ledger
        .supper_segments
        .iter()
        .find(|segment| segment.phase == ck_economy_world::daily_ledger::Phase::Supper)
        .unwrap();
    assert!(supper.reconciles());
    assert_eq!(supper.opening[beef], entry.stock_after[beef]);
    // The hungry then eat what of the meat would spoil overnight (CK-832).
    let helpings = ledger
        .supper_segments
        .iter()
        .find(|segment| segment.phase == ck_economy_world::daily_ledger::Phase::Helpings)
        .unwrap();
    assert!(helpings.reconciles());
    assert_eq!(
        supper.closing[beef] - helpings.left["eaten before spoilage"][beef],
        total_stored_goods(&rules, &state.places[0]).unwrap()[beef]
    );
    assert_eq!(
        i128::from(entry.production_stock_after[beef])
            + entry.intervening_stock_change[beef]
            + entry.settlement_stock_change[beef],
        i128::from(entry.stock_after[beef])
    );
    assert_eq!(ledger.stock_after, entry.stock_after);
}

#[test]
fn first_of_month_movement_reads_the_old_storehouse_wage_before_fee_posting() {
    let (mut rules, mut state) = daily_storehouse_fee_state();
    rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == "labourer")
        .unwrap()
        .min_wage_pm = 0;
    rules.pop_types[0].births_pm_year = 0;
    rules.pop_types[0].worker_deaths_pm_year = 0;
    rules.pop_types[0].dependent_deaths_pm_year = 0;
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    rules.goods[oats].pop_limit_milli = 1_000_000_000;
    rules.goods[oats].volume_ml = 1;
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.pops[0].workers = 20;
    place.pops[0].dependents = 0;
    place.pops[0].employment = vec![Employment::default(); place.buildings.len()];
    place.pops[0].stock[oats] = 10_000;
    place.buildings[0].employment.truncate(1);
    place.buildings[0].employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
        workers: 1,
        labour: BTreeMap::new(),
    };
    place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
    place.buildings[0].wage_history.fill(0);
    place.buildings[1].employment.truncate(1);
    place.buildings[1].wage_offers.insert("fishers".into(), 11);
    place.buildings[2].employment.truncate(1);
    place.buildings[2].employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("keepers".into(), 2)]),
        workers: 2,
        labour: BTreeMap::new(),
    };
    place.pops[0].employment[2] = place.buildings[2].employment[0].clone();
    place.buildings[2].wage_history.fill(0);
    place.buildings[2].wage_history[0] = 1_200;
    let storehouse = &mut place.buildings[2];
    storehouse
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .pops
        .truncate(1);
    storehouse.storehouse_accounts.as_mut().unwrap().pops[0][oats] = 0;
    storehouse.storehouse_accounts.as_mut().unwrap().communal[oats] = 100;
    storehouse.fee_carries.truncate(2);
    storehouse.stock[oats] = 100;
    prepare_test_people(place);
    assert_eq!(place.buildings[1].wage_offers["fishers"], 11);
    assert_eq!(pop_wage_per_head(&rules, place, 0).unwrap(), 10);
    assert!(source_can_fill(&place.pops[0], "labourer", 11, 10));
    let mut local_place = place.clone();
    let allowance = fill_monthly_hiring(&rules, &mut local_place).unwrap();
    assert!(allowance[1].iter().any(|budget| places_left(budget) > 0));
    let local_movement = move_open_positions_with_floors(
        &rules,
        std::slice::from_mut(&mut local_place),
        &BTreeMap::new(),
        &[allowance],
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(local_movement[0].iter().sum::<u64>(), 1);

    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let place = &state.places[0];
    // The primary and its proportional household move while hiring still reads the previous wage.
    assert_eq!(ledger.movement_by_pop[0].iter().sum::<u64>(), 2);
    assert_eq!(place.buildings[2].wage_history[0], 50_000);
    assert_eq!(
        place.buildings[2]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .communal[oats],
        99,
        "the communal 100-oat account is unchanged by movement and pays a one-oat fee"
    );
}
