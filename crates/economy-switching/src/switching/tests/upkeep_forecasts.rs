//! Upkeep forecasts.

use super::*;

#[test]
fn look_projection_charges_one_tool_opening_across_months() {
    let (rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let wood = rules
        .goods
        .iter()
        .position(|good| good.id == "hardwood")
        .unwrap();
    place.buildings[0].stock.fill(0);
    place.buildings[0].recipe_state.pantry_milli.clear();
    place.buildings[0].stock[wood] = 1;
    let mut opened = place.buildings[0].clone();
    opened.stock[wood] = 0;
    opened
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 1000);
    let pools = level_job_pools(def, &crate::working_method_levels(&opened).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let reserved = vec![0; rules.goods.len()];
    let context = LookUpkeep {
        place: &place,
        quality: &crate::FarmlandQuality::uniform(1000),
        reserved: &reserved,
        spare: &[],
        salting: None,
    };
    let stock = joint_projection_with_upkeep(
        &rules,
        &place.buildings[0],
        def,
        &pools,
        &staffed,
        1000,
        768,
        1,
        &place.prices_milli,
        Some(&context),
        None,
    )
    .unwrap();
    let pantry = joint_projection_with_upkeep(
        &rules,
        &opened,
        def,
        &pools,
        &staffed,
        1000,
        768,
        1,
        &place.prices_milli,
        Some(&context),
        None,
    )
    .unwrap();
    assert_eq!(
        stock.debit.saturating_sub(&pantry.debit),
        Fraction::integer(u128::from(place.prices_milli[wood]))
    );
    assert_eq!(stock.lost_mature, pantry.lost_mature);
}

#[test]
fn december_upkeep_loss_uses_decembers_growing_level_maturity() {
    let (mut rules, mut place) = fixture(1200, "oats");
    rules
        .seasons
        .insert("grain".into(), vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000]);
    let oats = crate::tests::good_at(&rules, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let building = &mut place.buildings[0];
    building.level_records[0].paydays = 1;
    building.stock.fill(0);
    building.recipe_state.pantry_milli.clear();
    let pools = level_job_pools(def, &crate::working_method_levels(building).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let reserved = vec![0; rules.goods.len()];
    let context = LookUpkeep {
        place: &place,
        quality: &crate::FarmlandQuality::uniform(1000),
        reserved: &reserved,
        spare: &[],
        salting: None,
    };
    let projection = joint_projection_with_upkeep(
        &rules,
        &place.buildings[0],
        def,
        &pools,
        &staffed,
        1000,
        768,
        12,
        &place.prices_milli,
        Some(&context),
        None,
    )
    .unwrap();
    assert_ne!(projection.lost_mature[oats], Fraction::integer(0));
    assert_eq!(
        projection.lost_ramped[oats].mul(&Fraction::integer(12)),
        projection.lost_mature[oats]
    );
}

/// The look's upkeep loss counts the by-products with the rest of a level's output (review 5 of CK-495): a tool-short winter level
/// loses its faggots and, at the harvest, its straw in the proportion its grain loses, and a level whose tools are supplied loses none.
#[test]
fn the_look_charges_an_upkeep_shortage_to_the_brushwood_and_the_straw() {
    let (mut rules, mut place) = fixture(1200, "oats");
    rules
        .seasons
        .insert("grain".into(), vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000]);
    let (oats, straw, brushwood, hardwood, hemp) = (
        crate::tests::good_at(&rules, "oats"),
        crate::tests::good_at(&rules, "straw"),
        crate::tests::good_at(&rules, "brushwood"),
        crate::tests::good_at(&rules, "hardwood"),
        crate::tests::good_at(&rules, "hemp"),
    );
    let def = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let building = &mut place.buildings[0];
    building.recipe_state.pantry_milli.clear();
    let pools = level_job_pools(def, &crate::working_method_levels(building).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let reserved = vec![0; rules.goods.len()];
    let project = |place: &PlaceState| {
        let context = LookUpkeep {
            place,
            quality: &crate::FarmlandQuality::uniform(1000),
            reserved: &reserved,
            spare: &[],
            salting: None,
        };
        joint_projection_with_upkeep(
            &rules,
            &place.buildings[0],
            def,
            &pools,
            &staffed,
            1000,
            768,
            12,
            &place.prices_milli,
            Some(&context),
            None,
        )
        .unwrap()
    };
    // Unsupplied tools: the level loses grain, straw and faggots alike.
    place.buildings[0].stock.fill(0);
    let short = project(&place);
    assert_ne!(short.lost_mature[oats], Fraction::integer(0));
    assert_ne!(short.lost_mature[brushwood], Fraction::integer(0));
    // The straw lost is the weight of the oats and the barley lost, at one and a half, in trusses of 25 kg.
    let barley = crate::tests::good_at(&rules, "barley");
    let truss = |grain: usize| {
        Fraction::ratio(
            u128::from(rules.goods[grain].weight_g) * 1500,
            1000 * u128::from(rules.goods[straw].weight_g),
        )
    };
    assert_eq!(
        short.lost_mature[straw],
        short.lost_mature[oats]
            .mul(&truss(oats))
            .add(&short.lost_mature[barley].mul(&truss(barley)))
    );
    // Supplied tools: nothing is lost of any of them.
    place.buildings[0].stock[hardwood] = 10_000;
    place.buildings[0].stock[hemp] = 10_000;
    place.buildings[0].stock[crate::tests::good_at(&rules, "iron_tools")] = 10_000;
    let full = project(&place);
    assert_eq!(full.lost_mature[brushwood], Fraction::integer(0));
    assert_eq!(full.lost_mature[straw], Fraction::integer(0));
    assert_eq!(full.lost_mature[oats], Fraction::integer(0));
}

/// A tool-short winter shore level on the look path (review 5 of CK-495): its 70 faggots a year are 17.5 a winter month at full
/// staffing, and the look's loss is the share of that its upkeep factor takes: the look values less than the nominal 17.5.
#[test]
fn the_look_values_a_tool_short_winter_shore_level_below_its_nominal_driftwood() {
    let (rules, mut place) = fixture(100, "oats");
    let brushwood = crate::tests::good_at(&rules, "brushwood");
    let def = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let shore = def
        .methods
        .iter()
        .position(|method| method.id == "shore_gathering")
        .unwrap();
    let building = &mut place.buildings[0];
    building.level_records[0].method = u32::try_from(shore).unwrap();
    building.level_records[0].ground = None;
    building.level_records[0].unpaid_work.clear();
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[shore] = 1;
    building.stock.fill(0);
    building.recipe_state.pantry_milli.clear();
    let pools = level_job_pools(def, &crate::working_method_levels(building).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let nominal = look_month_output(
        &rules,
        &place,
        def,
        &place.buildings[0].level_records[0],
        &pools,
        &staffed,
        1000,
        1,
        &crate::FarmlandQuality::uniform(1000),
        13,
    )
    .unwrap();
    assert_eq!(
        nominal[brushwood],
        Fraction::ratio(35, 2),
        "17.5 a winter month"
    );
    let reserved = vec![0; rules.goods.len()];
    let context = LookUpkeep {
        place: &place,
        quality: &crate::FarmlandQuality::uniform(1000),
        reserved: &reserved,
        spare: &[],
        salting: None,
    };
    let projection = joint_projection_with_upkeep(
        &rules,
        &place.buildings[0],
        def,
        &pools,
        &staffed,
        1000,
        768,
        1,
        &place.prices_milli,
        Some(&context),
        None,
    )
    .unwrap();
    let lost = &projection.lost_mature[brushwood];
    assert_ne!(*lost, Fraction::integer(0), "the shortage costs faggots");
    // The shortage takes part of the year's 70, never more.
    assert!(lost.cmp(&Fraction::integer(70)) == Ordering::Less);
}

#[test]
fn january_look_starts_a_new_upkeep_schedule() {
    let (mut rules, mut place) = fixture(100, "oats");
    rules
        .seasons
        .insert("grain".into(), vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let def = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    place.buildings[0].stock.fill(0);
    place.buildings[0].recipe_state.pantry_milli.clear();
    place.buildings[0]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 85);
    place.buildings[0].level_records[0].upkeep_year.insert(
        "tools".into(),
        crate::upkeep::YearToDate {
            worker_days_micro: 3_660_000_000,
            scheduled_milli: 1000,
            ..Default::default()
        },
    );
    let mut reset = place.buildings[0].clone();
    reset.level_records[0].upkeep_year.clear();
    let pools = level_job_pools(def, &crate::working_method_levels(&reset).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let reserved = vec![0; rules.goods.len()];
    let context = LookUpkeep {
        place: &place,
        quality: &crate::FarmlandQuality::uniform(1000),
        reserved: &reserved,
        spare: &[],
        salting: None,
    };
    let evaluate = |building: &BuildingState| {
        joint_projection_with_upkeep(
            &rules,
            building,
            def,
            &pools,
            &staffed,
            1000,
            769,
            1,
            &place.prices_milli,
            Some(&context),
            None,
        )
        .unwrap()
    };
    let from_old = evaluate(&place.buildings[0]);
    let from_reset = evaluate(&reset);
    assert_eq!(from_old.lost_mature, from_reset.lost_mature);
    assert_eq!(from_old.debit, from_reset.debit);
}

#[test]
fn business_forecast_charges_a_new_tool_once_across_months() {
    let (mut rules, mut place) = fixture(100, "oats");
    // CK-499 uses iron tools, and a productive farm keeps the reported value above zero.
    rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap()
        .methods[0]
        .annual_output
        .insert("oats".into(), 1_000_000);
    let iron = rules
        .goods
        .iter()
        .position(|good| good.id == "iron_tools")
        .unwrap();
    place.buildings[0].stock.fill(0);
    place.buildings[0].recipe_state.pantry_milli.clear();
    place.buildings[0].stock[iron] = 1;
    let mut opened = place.buildings[0].clone();
    opened.stock[iron] = 0;
    opened
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 1000);
    let date = Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 12,
    };
    let from_stock = business_value_at(
        &rules,
        &place,
        &place.buildings[0],
        0,
        &crate::FarmlandQuality::uniform(1000),
        date,
    )
    .unwrap();
    let from_pantry = business_value_at(
        &rules,
        &place,
        &opened,
        0,
        &crate::FarmlandQuality::uniform(1000),
        date,
    )
    .unwrap();
    assert_eq!(
        from_pantry - from_stock,
        rules.goods[iron].base_price * 1000
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness follows the structural and repair charges through insolvency."
)]
fn ck499_business_value_charges_structural_upkeep_and_one_repair_reserve() {
    use crate::building_condition::{
        RepairAmount, RepairIntent, RepairPlan, RepairReserveLot, RepairSource,
    };
    use ExactRatio as R;
    use num_bigint::BigInt;
    let (mut rules, mut place) = fixture(100, "oats");
    let definition = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    definition.methods[0].annual_output = BTreeMap::from([("oats".into(), 1_000_000)]);
    let straw = crate::fixtures::good(&rules, "straw");
    place.buildings[0].stock[straw] = 2;
    place.buildings[0].condition.value = 100_000;
    place.pops[0].workers = place.buildings[0].employment[0].workers;
    place.pops[1].workers = 1;
    // Insolvency resolves ownership before it reads business value.
    crate::resolve_owner_shares(&mut place, 0).unwrap();
    let date = Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 12,
    };
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let normal_cost = crate::building_condition::forecast_annual_maintenance_cost(
        &rules,
        def,
        &place.buildings[0],
        &prices,
    )
    .unwrap();
    let (no_reserve_value, reserve_value) = {
        let initial = business_value_at(
            &rules,
            &place,
            &place.buildings[0],
            0,
            &crate::FarmlandQuality::uniform(1000),
            date,
        )
        .unwrap();
        let mut bare = rules.clone();
        let cost = bare
            .building_costs
            .get_mut("farm")
            .unwrap()
            .get_mut(place.buildings[0].form.key())
            .unwrap();
        *cost = crate::BuildingCost {
            work_days: cost.work_days,
            ..crate::BuildingCost::default()
        };
        let bare_def = bare
            .buildings
            .iter()
            .find(|kind| kind.id == "farm")
            .unwrap();
        let bare_cost = crate::building_condition::forecast_annual_maintenance_cost(
            &bare,
            bare_def,
            &place.buildings[0],
            &prices,
        )
        .unwrap();
        let bare_value = business_value_at(
            &bare,
            &place,
            &place.buildings[0],
            0,
            &crate::FarmlandQuality::uniform(1000),
            date,
        )
        .unwrap();
        let expected = u64::try_from((&normal_cost - bare_cost).to_integer()).unwrap();
        assert!(expected > 0);
        assert!(bare_value.abs_diff(initial + expected) <= 1);
        place.buildings[0].condition.repair_intent = Some(RepairIntent {
            target: 120_000,
            remaining_materials: BTreeMap::new(),
            plan: None,
        });
        assert_eq!(
            business_value_at(
                &rules,
                &place,
                &place.buildings[0],
                0,
                &crate::FarmlandQuality::uniform(1000),
                date
            )
            .unwrap(),
            initial
        );
        let building = &mut place.buildings[0];
        building.condition.repair_intent = Some(RepairIntent {
            target: 120_000,
            remaining_materials: BTreeMap::new(),
            plan: Some(RepairPlan {
                progress: RepairAmount(R::ONE),
                work_days: RepairAmount(R::ONE),
                attended: RepairAmount(R::ZERO),
                needs: BTreeMap::from([(
                    u32::try_from(straw).unwrap(),
                    RepairAmount(R::from_signed(3, 2)),
                )]),
                source_order: vec![RepairSource::Building],
            }),
        });
        building
            .condition
            .repair_reserve
            .entry(RepairSource::Building)
            .or_default()
            .insert(
                u32::try_from(straw).unwrap(),
                RepairReserveLot::new(1500, 0, 2).unwrap(),
            );
        let charged = business_value_at(
            &rules,
            &place,
            &place.buildings[0],
            0,
            &crate::FarmlandQuality::uniform(1000),
            date,
        )
        .unwrap();
        (initial, charged)
    };
    let repair = R::new(BigInt::from(prices[straw]) * 3, 2.into());
    let reserved_cost = crate::building_condition::forecast_annual_maintenance_cost(
        &rules,
        def,
        &place.buildings[0],
        &prices,
    )
    .unwrap();
    assert_eq!(reserved_cost - normal_cost, repair);
    assert_eq!(no_reserve_value - reserve_value, prices[straw] * 3 / 2);
    assert!(reserve_value > 0);
    // CK-449 reads the charged business value at the actual liquidation
    // decision, so the same debt falls on different sides of the threshold.
    let debt = reserve_value + (no_reserve_value - reserve_value) / 2;
    for (with_reserve, expected_abandoned) in [(false, false), (true, true)] {
        let mut candidate = place.clone();
        if !with_reserve {
            candidate.buildings[0].condition.repair_intent = None;
            candidate.buildings[0].condition.repair_reserve.clear();
        }
        candidate.buildings[0].wage_arrears.insert(1, debt);
        let live_value = business_value_at(
            &rules,
            &candidate,
            &candidate.buildings[0],
            0,
            &crate::FarmlandQuality::uniform(1000),
            date,
        )
        .unwrap();
        assert_eq!(
            live_value < debt,
            expected_abandoned,
            "charged business value {live_value}, debt {debt}"
        );
        let locks = crate::contracts::PlaceEstateLocks::snapshot(
            &candidate,
            &crate::contracts::ContractBook::default(),
        )
        .unwrap();
        let mut ledger = crate::PlaceProductionLedger::new(
            &candidate.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        crate::liquidate_insolvent_with_locks(
            &rules,
            &mut candidate,
            0,
            &crate::FarmlandQuality::uniform(1000),
            &mut ledger,
            date,
            &locks,
        )
        .unwrap();
        assert_eq!(candidate.buildings[0].abandoned, expected_abandoned);
    }
}

#[test]
fn monthly_forecast_charges_an_opened_tool_once_at_its_price() {
    // CK-499 uses iron tools for a full-strength production supply.
    let (rules, mut unopened) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let iron = rules
        .goods
        .iter()
        .position(|good| good.id == "iron_tools")
        .unwrap();
    unopened.buildings[0].stock.fill(0);
    unopened.buildings[0].recipe_state.pantry_milli.clear();
    unopened.buildings[0].stock[iron] = 1;
    let mut open = unopened.clone();
    open.buildings[0].stock[iron] = 0;
    open.buildings[0]
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 1000);
    let from_stock = monthly_forecast_values(
        &rules,
        &unopened,
        0,
        def,
        1,
        31,
        &crate::FarmlandQuality::uniform(1000),
    )
    .unwrap();
    let from_pantry = monthly_forecast_values(
        &rules,
        &open,
        0,
        def,
        1,
        31,
        &crate::FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert_eq!(
        from_pantry[0].clone() - &from_stock[0],
        ExactRatio::from(unopened.prices_milli[iron])
    );
}

#[test]
fn paid_share_uses_pooled_owners_and_charges_missing_labour() {
    let (rules, mut place) = fixture(100, "oats");
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let job = &def.methods[0].jobs[0];
    let building = &mut place.buildings[0];
    for entry in &mut building.employment {
        *entry = crate::Employment::default();
    }
    building.employment[0].jobs.insert(job.id.clone(), 1);
    building.employment[1].jobs.insert(job.id.clone(), 1);
    assert_eq!(
        paid_share(&place.pops, building, job, &[1000, 0, 0]),
        Fraction::ratio(1, 2)
    );
    for entry in &mut building.employment {
        *entry = crate::Employment::default();
    }
    assert_eq!(
        paid_share(&place.pops, building, job, &[1000, 0, 0]),
        Fraction::integer(1)
    );
    place.pops[0].workers = 1;
    place.pops[0].kind = job.pop_types[0].clone();
    assert_eq!(
        paid_share(&place.pops, building, job, &[1000, 0, 0]),
        Fraction::integer(0)
    );
}
