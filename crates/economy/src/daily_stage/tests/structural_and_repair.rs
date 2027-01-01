//! Structural transitions, repair work, and reconciliation at payday.

use super::*;
use crate::structural_month::structural_month;

#[test]
fn ck499_structural_month_applies_unmet_upkeep_and_reconciles() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 5);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    place.buildings[farm].condition.value = 100_000;
    let prices = place.prices_milli.clone();
    let mut book = crate::contracts::ContractBook::default();
    let date = ck_sim::Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 0,
    };
    let month = structural_month(
        &rules,
        &mut place,
        &mut book,
        date,
        &prices,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        1,
    )
    .unwrap();
    assert_eq!(place.buildings[farm].condition.value, 97_600);
    assert!(month.segment.reconciles());
    assert_eq!(month.ledger.stock_before, month.ledger.stock_after);
    assert!(place.buildings[farm].condition.repair_intent.is_none());
}

#[test]
fn ck499_structural_month_removes_expired_empty_ruin_and_records_fractional_loss() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].units = 0;
    place.buildings[farm].condition.ruins_only = true;
    place.buildings[farm]
        .condition
        .ruins
        .push(crate::building_condition::Ruin {
            form: crate::BuildingForm::WattleClay,
            units: 1,
            year: 768,
            month: 4,
        });
    place.buildings[farm]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 300);
    let prices = place.prices_milli.clone();
    let mut book = crate::contracts::ContractBook::default();
    let date = ck_sim::Date {
        year: 773,
        month: 4,
        day: 1,
        hour: 0,
    };
    let month = structural_month(
        &rules,
        &mut place,
        &mut book,
        date,
        &prices,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        1,
    )
    .unwrap();
    assert!(place.buildings.is_empty());
    assert_eq!(place.counters.current.ruin_removed_milli["hardwood"], 300);
    assert!(month.segment.reconciles());
    assert_eq!(month.ledger.stock_before, month.ledger.stock_after);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness follows the repair quota into both recipe allocations."
)]
fn ck499_repair_quota_sizes_dairy_reservation_and_carcass() {
    use crate::building_condition::{RepairAmount, RepairIntent, RepairPlan};
    use ck_sim::exact_ratio::ExactRatio as R;
    let date = ck_sim::Date {
        year: 768,
        month: 4,
        day: 2,
        hour: 12,
    };
    let mut rules = crate::fixtures::shipped();
    let farm_kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let dairy = rules.buildings[farm_kind]
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let milk = crate::fixtures::good(&rules, "cow_milk");
    let salt = crate::fixtures::good(&rules, "sea_salt");
    // Milk that keeps is churned at noon, not in the evening (CK-792).
    rules.goods[milk].spoil_ppm = 0;
    let method = &mut rules.buildings[farm_kind].methods[dairy];
    method.jobs.truncate(1);
    method.jobs[0].places = 1;
    let job = method.jobs[0].id.clone();
    method.producer = Some(job.clone());
    method.recipes = vec![crate::Recipe {
        input: crate::RecipeInput::Good("cow_milk".into()),
        input_units: 100,
        input_denominator: 1,
        extra_inputs: vec![crate::RecipeIngredient {
            input: crate::RecipeInput::Good("sea_salt".into()),
            quantity: crate::ProductionRatio {
                numerator: 100,
                denominator: 1,
            },
        }],
        physical_byproducts: vec![],
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("butter".into(), 1000)]),
        season: None,
    }];
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    place.buildings[farm].method_levels[dairy] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].stock[milk] = 100;
    place.buildings[farm].stock[salt] = 100;
    let plan = |work: R| RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::new(),
        plan: Some(RepairPlan {
            progress: RepairAmount(R::ONE),
            work_days: RepairAmount(work),
            attended: RepairAmount(R::ZERO),
            needs: BTreeMap::new(),
            source_order: vec![],
        }),
    };
    place.buildings[farm].condition.repair_intent = Some(plan(R::from_signed(69, 5)));
    let def = &rules.buildings[farm_kind];
    let pools = crate::level_job_pools(def, &place.buildings[farm].method_levels).unwrap();
    let remaining = crate::building_condition::take_daily_repair_work(
        def,
        &mut place.buildings[farm],
        &pools,
        &[1_000_000],
        30,
    )
    .unwrap();
    assert_eq!(remaining, vec![R::from_signed(27, 50)]);
    let today = BTreeMap::from([((u32::try_from(farm).unwrap(), 0, job), 1_000_000)]);
    let prices = place.prices_milli.clone();
    let book = crate::contracts::ContractBook::default();
    let morning = plan_place_morning_with_exact(
        &rules,
        &place,
        &book,
        &prices,
        date,
        &today,
        &daily_production::PresentCrews::new(),
        Some(&[Some(remaining)]),
    )
    .unwrap();
    assert_eq!(
        (
            morning[farm].recipes.reservation.stock[milk],
            morning[farm].recipes.reservation.stock[salt]
        ),
        (54, 54)
    );

    // Two producer pools each give 0.46 to repair. The butcher's 0.54
    // still commits an eligible head and leaves 0.46 days of work in hand.
    let herding = rules.buildings[farm_kind]
        .methods
        .iter()
        .position(|method| method.id == "cattle_herding")
        .unwrap();
    let butcher = rules.buildings[farm_kind]
        .methods
        .iter()
        .position(|method| method.id == "butchering")
        .unwrap();
    for (index, id) in [(herding, "herder"), (butcher, "butcher")] {
        let method = &mut rules.buildings[farm_kind].methods[index];
        method.jobs.truncate(1);
        method.jobs[0].id = id.into();
        method.jobs[0].places = 1;
        method.producer = Some(id.into());
    }
    let method = &mut rules.buildings[farm_kind].methods[butcher];
    method.recipes.retain(
        |recipe| matches!(&recipe.input, crate::RecipeInput::Butcher(id) if id == "cattle"),
    );
    method.recipes[0].work_milli = 1000;
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let cattle_good = crate::fixtures::good(&rules, "cattle");
    let beef = crate::fixtures::good(&rules, "beef");
    let mut butcher_place = crate::fixtures::place(&rules, 1);
    butcher_place.pops[0].culture = "connachta".into();
    let farm = crate::swap_tests::add_building(&rules, &mut butcher_place, "farm", 2);
    crate::swap_tests::own(&mut butcher_place, farm, 0, 2);
    butcher_place.buildings[farm].employment[0].jobs =
        BTreeMap::from([("herder".into(), 1), ("butcher".into(), 1)]);
    butcher_place.buildings[farm].method_levels[herding] = 1;
    butcher_place.buildings[farm].method_levels[butcher] = 1;
    crate::tests::sync_levels(&rules, &mut butcher_place.buildings[farm]);
    butcher_place.buildings[farm].herds = vec![0; rules.herd_species.len()];
    // This herd has one head above the actual staffed breeding floor.
    butcher_place.buildings[farm].herds[cattle] = 15;
    butcher_place.buildings[farm].condition.repair_intent = Some(plan(R::from_signed(138, 5)));
    butcher_place.prices_milli[cattle_good] = 1;
    butcher_place.prices_milli[beef] = 1000;
    let def = &rules.buildings[farm_kind];
    let pools = crate::level_job_pools(def, &butcher_place.buildings[farm].method_levels).unwrap();
    let remaining = crate::building_condition::take_daily_repair_work(
        def,
        &mut butcher_place.buildings[farm],
        &pools,
        &[1_000_000, 1_000_000],
        30,
    )
    .unwrap();
    assert_eq!(remaining, vec![R::from_signed(27, 50); 2]);
    let today = BTreeMap::from([
        (
            (u32::try_from(farm).unwrap(), 0, "herder".into()),
            1_000_000,
        ),
        (
            (u32::try_from(farm).unwrap(), 0, "butcher".into()),
            1_000_000,
        ),
    ]);
    let prices = butcher_place.prices_milli.clone();
    let morning = plan_place_morning_with_exact(
        &rules,
        &butcher_place,
        &book,
        &prices,
        date,
        &today,
        &daily_production::PresentCrews::new(),
        Some(&[Some(remaining)]),
    )
    .unwrap();
    assert_eq!(morning[farm].slaughtered[cattle], 1);
    let butcher_level = butcher_place.buildings[farm]
        .level_records
        .iter()
        .find(|record| record.method as usize == butcher)
        .unwrap()
        .number;
    assert_eq!(
        morning[farm].herd_nominal[&butcher_level]["beef"],
        crate::fractions::Fraction::integer(118_800)
    );
    let preview = morning[farm].herd_preview.as_ref().unwrap();
    assert_eq!(preview.herds[cattle], 14);
    assert_eq!(
        preview.recipe_state.work_in_hand["butchering"].work_milli,
        460
    );
    let mut all_work = butcher_place.clone();
    let all_plan = all_work.buildings[farm]
        .condition
        .repair_intent
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap();
    all_plan.work_days = RepairAmount(R::from(60));
    all_plan.attended = RepairAmount(R::ZERO);
    let none = crate::building_condition::take_daily_repair_work(
        def,
        &mut all_work.buildings[farm],
        &pools,
        &[1_000_000, 1_000_000],
        30,
    )
    .unwrap();
    assert_eq!(none, vec![R::ZERO; 2]);
    let no_work = plan_place_morning_with_exact(
        &rules,
        &all_work,
        &book,
        &prices,
        date,
        &today,
        &daily_production::PresentCrews::new(),
        Some(&[Some(none)]),
    )
    .unwrap();
    assert_eq!(no_work[farm].slaughtered[cattle], 0);
}

#[test]
fn ck499_live_daily_repair_takes_work_before_raw_and_processing() {
    use crate::building_condition::{RepairAmount, RepairIntent, RepairPlan};
    use ck_sim::exact_ratio::ExactRatio as R;
    let (rules, mut repaired) = live_day_fixture();
    let mut baseline = repaired.clone();
    let mut snapshot = repaired.places[0].clone();
    let today = daily_production::sample_attendance(&mut snapshot, false).unwrap();
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let pools = crate::level_job_pools(
        definition,
        &crate::working_method_levels(&snapshot.buildings[0]).unwrap(),
    )
    .unwrap();
    let staffed = daily_production::pooled_effective_days(0, &pools, &today).unwrap();
    let work = R::new(staffed.iter().sum::<u64>().into(), 1_000_000.into());
    assert!(work > R::ZERO);
    let taken = &work * R::from_signed(23, 50);
    repaired.places[0].buildings[0].condition.value = 100_000;
    repaired.places[0].buildings[0].condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::new(),
        plan: Some(RepairPlan {
            progress: RepairAmount(R::from(3600)),
            work_days: RepairAmount(&taken * num_bigint::BigInt::from(31)),
            attended: RepairAmount(R::ZERO),
            needs: BTreeMap::new(),
            source_order: vec![],
        }),
    });
    let date = ck_sim::Date {
        year: 768,
        month: 3,
        day: 2,
        hour: 12,
    };
    let normal = crate::run_daily_economy(&rules, &mut baseline, date).unwrap();
    let ledger = crate::run_daily_economy(&rules, &mut repaired, date).unwrap();
    let plan = repaired.places[0].buildings[0]
        .condition
        .repair_intent
        .as_ref()
        .unwrap()
        .plan
        .as_ref()
        .unwrap();
    assert_eq!(plan.attended.0, taken);
    let oats = crate::fixtures::good(&rules, "oats");
    assert!(ledger.produced[oats] < normal.produced[oats]);
    assert!(ledger.places[0].daily.as_ref().unwrap().reconciles(false));
}

#[test]
fn ck519_live_first_day_closes_payday_before_raw() {
    let (rules, mut state) = live_day_fixture();
    let ledger = crate::run_daily_economy(
        &rules,
        &mut state,
        ck_sim::Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let oats = crate::fixtures::good(&rules, "oats");
    assert!(ledger.produced[oats] > 0);
    assert_eq!(
        ledger.supper_consumption.as_ref().unwrap().stock_after,
        crate::total_state_stored_goods(&rules, &state).unwrap()
    );
    assert!(
        ledger.places[0]
            .daily
            .as_ref()
            .expect("daily ledger is recorded")
            .reconciles(true)
    );
}

#[test]
fn ck499_live_payday_commits_repair_before_the_morning() {
    use crate::building_condition::{
        RepairAmount, RepairIntent, RepairPlan, RepairReserveLot, RepairSource,
    };
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| RepairAmount(R::from_signed(i128::from(n), i128::from(d)));
    let (rules, mut state) = live_day_fixture();
    let good = crate::fixtures::good(&rules, "hardwood");
    let building = &mut state.places[0].buildings[0];
    building.stock[good] = 3;
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 250);
    building.condition.value = 60_000;
    let key = u32::try_from(good).unwrap();
    building
        .condition
        .repair_reserve
        .entry(RepairSource::Building)
        .or_default()
        .insert(key, RepairReserveLot::new(1500, 250, 3).unwrap());
    building.condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::new(),
        plan: Some(RepairPlan {
            progress: q(3600, 1),
            work_days: q(12, 1),
            attended: q(4, 1),
            needs: BTreeMap::from([(key, q(3, 2))]),
            source_order: vec![RepairSource::Building],
        }),
    });
    let ledger = crate::run_daily_economy(
        &rules,
        &mut state,
        ck_sim::Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let daily = ledger.places[0].daily.as_ref().unwrap();
    let payday = daily
        .segments
        .iter()
        .find(|segment| segment.phase == crate::daily_ledger::Phase::Payday)
        .unwrap();
    assert_eq!(payday.left["repair materials and tools"][good], 1);
    // The 1,200 repair is followed by this fixture's partially unmet
    // structural upkeep (r27 §§3.7 and 4.2), which removes 2,366 units.
    assert_eq!(state.places[0].buildings[0].condition.value, 58_834);
    assert!(daily.reconciles(true));
}

#[test]
fn ck499_live_month_collapses_one_level_and_keeps_the_day_ledger_balanced() {
    let (rules, mut state) = live_day_fixture();
    state.places[0].buildings[0].units = 10;
    state.places[0].buildings[0].condition.value = 0;
    let ledger = crate::run_daily_economy(
        &rules,
        &mut state,
        ck_sim::Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let building = &state.places[0].buildings[0];
    assert_eq!(building.units, 5);
    assert_eq!(building.level_records.len(), 1);
    assert_eq!(building.condition.ruins.len(), 1);
    assert!(ledger.places[0].daily.as_ref().unwrap().reconciles(true));
}

/// CK-459 review 5: on a repair day a strong crew's strength-scaled production days may exceed the nominal places (up to the
/// body ceiling) without aborting the morning, and the raw reader and the recipe reader of one heavy job pool take the same
/// post-repair pool: the scaled pool floored once, times the same exact remaining fraction.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture traces one morning end to end"
)]
fn ck459_a_strong_crew_on_a_repair_day_keeps_raw_and_recipe_on_one_pool() {
    let mut rules = crate::fixtures::shipped();
    let farm_kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let butter = rules.buildings[farm_kind]
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let mixed = rules.buildings[farm_kind]
        .methods
        .iter()
        .position(|method| method.id == "mixed_farming")
        .unwrap();
    rules.buildings[farm_kind].methods[butter].recipes = vec![crate::Recipe {
        input: crate::RecipeInput::Good("hardwood".into()),
        input_units: 1,
        input_denominator: 1,
        extra_inputs: vec![],
        physical_byproducts: vec![],
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("oats".into(), 1000)]),
        season: None,
    }];
    // One heavy peasant_labour pool shared by the raw crop level and the recipe level.
    for index in [butter, mixed] {
        for job in &mut rules.buildings[farm_kind].methods[index].jobs {
            if job.id == "peasant_labour" {
                job.activity = 4;
            }
        }
    }
    let definition = &rules.buildings[farm_kind];
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].kind = "peasant".into();
    place.pops[0].genetics.mean[0] = 170_000;
    place.pops[0].genetics.mean[1] = 68_000;
    place.pops[0].genetics.mean[2] = 10_000;
    place.pops[0].cell_weights =
        crate::weight::CellWeights::at_genetics(&rules, &place.pops[0].genetics).unwrap();
    place.pops[0].cell_weights.strength_units = 12_000 * crate::weight::STRENGTH_UNITS;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    building.method_levels = vec![0; definition.methods.len()];
    building.method_levels[butter] = 1;
    building.method_levels[mixed] = 1;
    crate::tests::sync_levels(&rules, building);
    let wood = crate::fixtures::good(&rules, "hardwood");
    building.stock[wood] = 100;
    let pools =
        crate::level_job_pools(definition, &crate::working_method_levels(building).unwrap())
            .unwrap();
    let heavy = pools
        .iter()
        .position(|pool| pool.job.id == "peasant_labour")
        .unwrap();
    let places = pools[heavy].places;
    building.employment[0].workers = places;
    building.employment[0]
        .jobs
        .insert("peasant_labour".into(), places);
    building.employment[0].sex_jobs.insert(
        "peasant_labour".into(),
        crate::SexCounts {
            men: places,
            women: 0,
        },
    );
    let today = pools
        .iter()
        .map(|pool| {
            (
                (u32::try_from(farm).unwrap(), 0, pool.job.id.clone()),
                // One millionth-day short of full: the floor of the scaled pool then matters.
                pool.places * 1_000_000 - 1,
            )
        })
        .collect();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let date = ck_sim::Date {
        year: 768,
        month: 3,
        day: 1,
        hour: 12,
    };
    let book = crate::contracts::ContractBook::default();
    let strong = plan_place_morning_with_exact(
        &rules,
        &place,
        &book,
        &prices,
        date,
        &today,
        &daily_production::PresentCrews::new(),
        None,
    )
    .unwrap();
    // A repair that leaves 19/20 of every pool: scaled by 1.1 that is about 1.045 x the places, above the nominal places.
    let exact_days = pools
        .iter()
        .map(|pool| {
            ck_sim::exact_ratio::ExactRatio::from_signed(
                i128::from((pool.places * 1_000_000 - 1) * 19),
                i128::from(20 * 1_000_000),
            )
        })
        .collect::<Vec<_>>();
    let repaired = plan_place_morning_with_exact(
        &rules,
        &place,
        &book,
        &prices,
        date,
        &today,
        &daily_production::PresentCrews::new(),
        Some(&[Some(exact_days.clone())]),
    )
    .expect("a strong crew's scaled post-repair days above the nominal places are valid");
    let share = crate::fractions::Fraction::ratio(19, 20);
    assert_eq!(
        repaired[farm].level_work[butter][0].1,
        strong[farm].level_work[butter][0].1.mul(&share),
        "the recipe reader takes the scaled pool times the repair remainder"
    );
    // The raw reader of the same pool reads that same remainder of the same scaled pool.
    let staffed_micro = pools
        .iter()
        .map(|pool| pool.places * 1_000_000 - 1)
        .collect::<Vec<_>>();
    let raw_share = daily_production::remaining_raw_work_share(
        &definition.methods[mixed],
        "oats",
        &pools,
        &staffed_micro,
        &exact_days,
    )
    .unwrap();
    assert_eq!(
        raw_share,
        ck_sim::exact_ratio::ExactRatio::from_signed(19, 20)
    );
}

/// CK-459 review 6: the raw reader of a heavy job pool on a repair day accrues on the strength-scaled, floored pool times the
/// exact repair remainder. Through the live daily driver, with a raw crop level and a processing level sharing one
/// `peasant_labour` pool, the day's raw output and fractional carry are proportional to the scaled pool: 11/10 for a strength
/// of 12 on a baseline of 10, on a repair day (a regression to nominal attendance would lose the strength effect) and on a day
/// without repair, and the repair lowers them.
#[test]
fn ck459_a_strong_crew_on_a_repair_day_accrues_raw_output_on_the_same_post_repair_pool() {
    use crate::building_condition::{RepairAmount, RepairIntent, RepairPlan};
    use ck_sim::exact_ratio::ExactRatio as R;
    let run = |points: i64, repair: bool| -> u128 {
        let (mut rules, mut state) = live_day_fixture();
        let kind = rules
            .buildings
            .iter()
            .position(|item| item.id == "farm")
            .unwrap();
        let method = rules.buildings[kind]
            .methods
            .iter()
            .position(|item| item.id == "mixed_farming")
            .unwrap();
        // One heavy pool for the raw crop level and the processing level.
        for data in &mut rules.buildings[kind].methods {
            for job in &mut data.jobs {
                if job.id == "peasant_labour" {
                    job.activity = 4;
                }
            }
        }
        let place = &mut state.places[0];
        place.pops[0].genetics.mean[0] = 170_000;
        place.pops[0].genetics.mean[1] = 68_000;
        place.pops[0].genetics.mean[2] = 10_000;
        place.pops[0].cell_weights =
            crate::weight::CellWeights::at_genetics(&rules, &place.pops[0].genetics).unwrap();
        place.pops[0].cell_weights.strength_units = points * 1000 * crate::weight::STRENGTH_UNITS;
        let workers = place.buildings[0].employment[0].workers;
        let held = crate::SexCounts {
            men: workers,
            women: 0,
        };
        place.buildings[0].employment[0]
            .sex_jobs
            .insert("peasant_labour".into(), held.clone());
        place.pops[0].employment[0]
            .sex_jobs
            .insert("peasant_labour".into(), held);
        place.buildings[0].condition.value = 100_000;
        if repair {
            let mut snapshot = place.clone();
            let today = daily_production::sample_attendance(&mut snapshot, false).unwrap();
            let definition = &rules.buildings[kind];
            let pools = crate::level_job_pools(
                definition,
                &crate::working_method_levels(&snapshot.buildings[0]).unwrap(),
            )
            .unwrap();
            let staffed = daily_production::pooled_effective_days(0, &pools, &today).unwrap();
            let work = R::new(staffed.iter().sum::<u64>().into(), 1_000_000.into());
            // One day's repair takes a twentieth of the pool.
            let taken = &work / R::from(20);
            place.buildings[0].condition.repair_intent = Some(RepairIntent {
                target: 120_000,
                remaining_materials: BTreeMap::new(),
                plan: Some(RepairPlan {
                    progress: RepairAmount(R::from(3600)),
                    work_days: RepairAmount(&taken * num_bigint::BigInt::from(31)),
                    attended: RepairAmount(R::ZERO),
                    needs: BTreeMap::new(),
                    source_order: vec![],
                }),
            });
        }
        let date = ck_sim::Date {
            year: 768,
            month: 3,
            day: 2,
            hour: 12,
        };
        let ledger = crate::run_daily_economy(&rules, &mut state, date).unwrap();
        let oats = crate::fixtures::good(&rules, "oats");
        let carry = state.places[0].buildings[0].production_carries[method][oats];
        u128::from(ledger.produced[oats]) * daily_production::TICKS_PER_UNIT + carry
    };
    let (strong_repair, neutral_repair) = (run(12, true), run(10, true));
    let (strong_plain, neutral_plain) = (run(12, false), run(10, false));
    assert!(
        neutral_repair > 0 && neutral_plain > 0,
        "the raw level makes output"
    );
    // The raw accrual reads the scaled pool: eleven tenths of the neutral crew's, to a tick or two of flooring.
    let near = |left: u128, right: u128| left.abs_diff(right) <= 64;
    assert!(
        near(10 * strong_repair, 11 * neutral_repair),
        "on a repair day the raw output follows the strength-scaled pool"
    );
    assert!(
        near(10 * strong_plain, 11 * neutral_plain),
        "without repair the raw output follows the strength-scaled pool"
    );
    // The repair takes its share of the same pool.
    assert!(strong_repair < strong_plain && neutral_repair < neutral_plain);
}
