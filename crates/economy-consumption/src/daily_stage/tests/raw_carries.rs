//! Raw skip decisions, weight by-products, and saved fractional carries.

use crate::daily_stage::raw_place::{RawBuildingDay, raw_unstaffed_and_idle};
use ck_economy_production::daily_production;
use std::collections::BTreeMap;

#[test]
fn ck519_raw_skip_reads_attendance_and_saved_carry_after_reload() {
    use ck_sim::Canonical;
    let rules = ck_economy::fixtures::rules();
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| {
            !method.jobs.is_empty()
                && method.herding.is_none()
                && method.recipes.iter().all(|recipe| {
                    !matches!(
                        recipe.input,
                        crate::RecipeInput::Milk(_) | crate::RecipeInput::Shear(_)
                    )
                })
        })
        .unwrap();
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels[method] = 1;
    ck_economy::fixtures::sync_levels(&rules, &mut place.buildings[farm]);
    let farm_id = u32::try_from(farm).unwrap();
    let empty = BTreeMap::new();
    assert!(raw_unstaffed_and_idle(
        definition,
        &place.buildings[farm],
        farm_id,
        &empty
    ));
    let mut state = ck_economy::fixtures::world(vec![place]);
    state.places[0].buildings[farm].production_carries[method][0] = 1;
    let state = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert!(!raw_unstaffed_and_idle(
        definition,
        &state.places[0].buildings[farm],
        farm_id,
        &empty
    ));
    let mut staffed = BTreeMap::new();
    staffed.insert(
        (farm_id, 0, definition.methods[method].jobs[0].id.clone()),
        1,
    );
    let mut building = state.places[0].buildings[farm].clone();
    building.production_carries[method][0] = 0;
    building.level_records[0].byproduct_carries.insert(
        "straw".into(),
        crate::RecipeFraction {
            numerator: vec![1],
            denominator: vec![2],
        },
    );
    assert!(!raw_unstaffed_and_idle(
        definition, &building, farm_id, &empty
    ));
    building.level_records[0].byproduct_carries.clear();
    assert!(!raw_unstaffed_and_idle(
        definition, &building, farm_id, &staffed
    ));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture traces the complete weight-byproduct path."
)]
fn ck519_bog_weight_byproduct_uses_the_carried_ore_factor() {
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::BigInt;
    let mut rules = ck_economy::fixtures::shipped();
    rules.seasons.insert("bog_ore".into(), vec![1000; 12]);
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "bog_ore_digging")
        .unwrap();
    rules.buildings[kind].methods[method].weight_byproducts = vec![ck_economy::WeightByproduct {
        good: "straw".into(),
        // A known source that this method does not produce contributes zero.
        from: vec!["bog_ore".into(), "oats".into()],
        ratio_pm: 1000,
    }];
    let definition = &rules.buildings[kind];
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 5);
    place.buildings[farm].method_levels[method] = 1;
    ck_economy::fixtures::sync_levels(&rules, &mut place.buildings[farm]);
    let pools =
        ck_economy::level_job_pools(definition, &place.buildings[farm].method_levels).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| pool.places * 1_000_000)
        .collect::<Vec<_>>();
    let zero = vec![0; rules.goods.len()];
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let waters = crate::PlaceWaters::default();
    let today = BTreeMap::new();
    let locks = vec![daily_production::HoldSplit::default(); rules.goods.len()];
    let stage = RawBuildingDay {
        rules: &rules,
        definition,
        waters: &waters,
        seed: 42,
        place: "fixture",
        building_index: farm,
        date: ck_sim::Date {
            year: 768,
            month: 7,
            day: 1,
            hour: 0,
        },
        quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &prices,
        today: &today,
        scales: &[],
        reserved_stock: &zero,
        reserved_pantry_milli: &zero,
        locks: &locks,
    };
    let straw = ck_economy::fixtures::good(&rules, "straw");
    let run = |factor, condition, share: Option<ExactRatio>, tools: Option<ExactRatio>| {
        let mut building = place.buildings[farm].clone();
        building.level_records[0].ore_factor_pm = factor;
        building.condition.value = condition;
        let mut output = zero.clone();
        let exact = share.map(|share| {
            pools
                .iter()
                .map(|pool| &share * BigInt::from(pool.places))
                .collect::<Vec<_>>()
        });
        stage
            .accrue_weight_byproducts_with_tools(
                &mut building,
                &pools,
                &staffed,
                1000,
                &[1000],
                &mut output,
                exact.as_deref(),
                tools.as_ref().map(std::slice::from_ref),
            )
            .unwrap();
        let amount = ExactRatio::from(output[straw])
            + ck_economy::internal::testing::fraction_value(
                building.level_records[0].byproduct_carries.get("straw"),
            )
            .unwrap();
        (amount, building.condition.production_value.current_milli)
    };
    let (local, value) = run(1000, 60_000, None, None);
    assert!(local > ExactRatio::ZERO);
    assert_eq!(
        run(400, 60_000, None, None).0,
        local.clone() * ExactRatio::from_signed(2, 5)
    );
    let (worn, worn_value) = run(1000, 30_000, None, None);
    assert_eq!(worn, local.clone() * ExactRatio::from_signed(1, 2));
    assert_eq!(worn_value, value);
    let share = ExactRatio::from_signed(27, 50);
    let (reduced, reduced_value) = run(1000, 60_000, Some(share.clone()), None);
    assert_eq!(reduced, local.clone() * &share);
    assert_eq!(reduced_value, value.clone() * share);
    let tools = ExactRatio::from_signed(2, 3);
    let (tooled, tooled_value) = run(1000, 60_000, None, Some(tools.clone()));
    assert_eq!(tooled, local * &tools);
    assert_eq!(tooled_value, value * tools);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness keeps the daily, reloaded and monthly calculations together."
)]
fn ck519_straw_accumulates_exact_level_yield_across_reload() {
    use ck_sim::Canonical;
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::BigInt;
    let mut rules = ck_economy::fixtures::shipped();
    ck_economy::fixtures::flatten_pasture(&mut rules);
    rules.seasons.insert("grain".into(), vec![1000; 12]);
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "mixed_farming")
        .unwrap();
    rules.buildings[kind].methods[method].annual_output = BTreeMap::from([("oats".into(), 310)]);
    rules.buildings[kind].methods[method].weight_byproducts = vec![ck_economy::WeightByproduct {
        good: "straw".into(),
        from: vec!["oats".into()],
        ratio_pm: 333,
    }];
    let definition = &rules.buildings[kind];
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels[method] = 1;
    ck_economy::fixtures::sync_levels(&rules, &mut place.buildings[farm]);
    let pools =
        ck_economy::level_job_pools(definition, &place.buildings[farm].method_levels).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| pool.places * 1_000_000)
        .collect::<Vec<_>>();
    let zeros = vec![0; rules.goods.len()];
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let waters = crate::PlaceWaters::default();
    let today = BTreeMap::new();
    let locks = vec![daily_production::HoldSplit::default(); rules.goods.len()];
    let straw = ck_economy::fixtures::good(&rules, "straw");
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let mut original = ck_economy::fixtures::world(vec![place]);
    let mut restored = original.clone();
    let mut two_levels = original.clone();
    let two = &mut two_levels.places[0].buildings[farm];
    two.levels = 2;
    two.method_levels[method] = 2;
    ck_economy::fixtures::sync_levels(&rules, two);
    two.level_records[1].byproduct_carries.insert(
        "straw".into(),
        crate::RecipeFraction {
            numerator: vec![1],
            denominator: vec![2],
        },
    );
    let two_pools = ck_economy::level_job_pools(definition, &two.method_levels).unwrap();
    let two_staffed = two_pools
        .iter()
        .map(|pool| pool.places * 1_000_000)
        .collect::<Vec<_>>();
    let mut total = [0_u64; 2];
    for day in 1..=31 {
        let stage = RawBuildingDay {
            rules: &rules,
            definition,
            waters: &waters,
            seed: 42,
            place: "fixture",
            building_index: farm,
            date: ck_sim::Date {
                year: 768,
                month: 3,
                day,
                hour: 0,
            },
            quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            prices: &prices,
            today: &today,
            scales: &[],
            reserved_stock: &zeros,
            reserved_pantry_milli: &zeros,
            locks: &locks,
        };
        if day == 1 {
            let mut output = zeros.clone();
            stage
                .accrue_weight_byproducts_with_tools(
                    two,
                    &two_pools,
                    &two_staffed,
                    1000,
                    &[1000, 1000],
                    &mut output,
                    None,
                    None,
                )
                .unwrap();
            let daily = ExactRatio::new(
                BigInt::from(10_u64)
                    * BigInt::from(rules.goods[oats].weight_g)
                    * BigInt::from(333_u64),
                BigInt::from(1000_u64) * BigInt::from(rules.goods[straw].weight_g),
            );
            let (a, a_fraction) =
                ck_economy::internal::consumption_tests::ledger_ops::split_fraction(&daily)
                    .unwrap();
            let (b, b_fraction) =
                ck_economy::internal::consumption_tests::ledger_ops::split_fraction(
                    &(daily + ExactRatio::from_signed(1, 2)),
                )
                .unwrap();
            assert_eq!(output[straw], a + b);
            assert_eq!(
                two.level_records[0].byproduct_carries.get("straw"),
                a_fraction.as_ref()
            );
            assert_eq!(
                two.level_records[1].byproduct_carries.get("straw"),
                b_fraction.as_ref()
            );
        }
        for (slot, state) in [&mut original, &mut restored].into_iter().enumerate() {
            let mut output = zeros.clone();
            stage
                .accrue_weight_byproducts_with_tools(
                    &mut state.places[0].buildings[farm],
                    &pools,
                    &staffed,
                    1000,
                    &[1000],
                    &mut output,
                    None,
                    None,
                )
                .unwrap();
            total[slot] += output[straw];
        }
        if day == 15 {
            restored = crate::EconomyState::from_bytes(&restored.to_bytes().unwrap()).unwrap();
        }
    }
    let expected = ExactRatio::new(
        BigInt::from(310_u64) * BigInt::from(rules.goods[oats].weight_g) * BigInt::from(333_u64),
        BigInt::from(1000_u64) * BigInt::from(rules.goods[straw].weight_g),
    );
    let (whole, fraction) =
        ck_economy::internal::consumption_tests::ledger_ops::split_fraction(&expected).unwrap();
    assert_eq!(total, [whole, whole]);
    for state in [&original, &restored] {
        assert_eq!(
            state.places[0].buildings[farm].level_records[0]
                .byproduct_carries
                .get("straw"),
            fraction.as_ref()
        );
    }
}
