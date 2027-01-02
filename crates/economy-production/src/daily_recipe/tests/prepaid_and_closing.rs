//! Tests for prepaid pooled inputs, priority ordering, and month-end closing clips.

use super::*;

#[test]
fn ck526_exact_three_days_of_smithing_do_not_lose_prepaid_rounding() {
    use ck_sim::Canonical;
    let rules = crate::fixtures::shipped();
    let oats = crate::fixtures::good(&rules, "oats");
    let wood = crate::fixtures::good(&rules, "hardwood");
    let method = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "wright")
        .unwrap()
        .methods[0]
        .clone();
    let mut recipe = method.recipes[0].clone();
    recipe.input = crate::RecipeInput::Good("oats".into());
    recipe.input_units = 6;
    recipe.input_denominator = 5;
    recipe.extra_inputs = vec![crate::RecipeIngredient {
        input: crate::RecipeInput::Good("hardwood".into()),
        quantity: crate::ProductionRatio {
            numerator: 1,
            denominator: 1,
        },
    }];
    recipe.work_milli = 600;
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    for (days, short, reload) in [
        (3, false, false),
        (3, false, true),
        (30, false, true),
        (30, true, true),
    ] {
        let mut available = vec![0; rules.goods.len()];
        available[oats] = days * 4000;
        available[wood] = days * 10_000 / 3 - u64::from(short);
        // Three days require ten units and thirty days a hundred.
        let mut basis = crate::RecipeState::default();
        let mut total = Fraction::integer(0);
        for day in 0..days {
            let (_, chosen) = plan_recipe_prepaid(
                &rules,
                &prices,
                &method,
                &recipe,
                &available,
                &Fraction::integer(2),
                &basis,
                0,
            )
            .unwrap();
            total = total.add(&chosen.batches);
            let debits = chosen.post_debits(&mut basis, 0).unwrap();
            for (stock, debit) in available.iter_mut().zip(debits) {
                assert!(debit <= *stock);
                *stock -= debit;
            }
            if reload && day == 0 {
                let mut bytes = Vec::new();
                basis.encode(&mut bytes).unwrap();
                basis = crate::RecipeState::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
            }
        }
        let expected = Fraction::ratio(u128::from(days) * 10, 3);
        if short {
            assert_eq!(total.cmp(&expected), Ordering::Less);
        } else {
            assert_eq!(total, expected);
            assert_eq!((available[oats], available[wood]), (0, 0));
        }
    }
}

#[test]
fn ck525_daily_competing_recipes_and_salt_season_use_live_planner() {
    let mut rules = crate::fixtures::shipped();
    let farm = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let butter = rules.buildings[farm]
        .methods
        .iter()
        .position(|m| m.id == "butter_making")
        .unwrap();
    let salt_method = rules.buildings[farm]
        .methods
        .iter()
        .position(|m| m.id == "salt_boiling")
        .unwrap();
    let mut contested = rules.buildings[farm].methods[butter].recipes[0].clone();
    contested.input = crate::RecipeInput::Good("oats".into());
    contested.input_units = 1;
    contested.input_denominator = 1;
    contested.extra_inputs.clear();
    contested.physical_byproducts.clear();
    contested.work_milli = 1000;
    contested.season = None;
    contested.outputs_milli = [("cow_milk".into(), 1000)].into_iter().collect();
    let mut higher = contested.clone();
    higher.outputs_milli = [("sheep_milk".into(), 1000)].into_iter().collect();
    rules.buildings[farm].methods[butter].recipes = vec![contested, higher];
    let definition = &rules.buildings[farm];
    let oats = crate::fixtures::good(&rules, "oats");
    let cow = crate::fixtures::good(&rules, "cow_milk");
    let sheep = crate::fixtures::good(&rules, "sheep_milk");
    let wood = crate::fixtures::good(&rules, "hardwood");
    let mut prices = vec![1; rules.goods.len()];
    prices[cow] = 60;
    prices[sheep] = 100;
    let mut place = crate::fixtures::place(&rules, 1);
    let index = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[index];
    building.stock.fill(0);
    building.stock[oats] = 1;
    let estate = vec![crate::daily_production::HoldSplit::default(); rules.goods.len()];
    let mut work = vec![Fraction::integer(0); definition.methods.len()];
    work[butter] = Fraction::integer(2);
    let plan = plan_morning(&rules, definition, building, &prices, 5, &estate, &work).unwrap();
    assert_eq!(plan.recipes.len(), 1);
    assert_eq!(
        (plan.recipes[0].method, plan.recipes[0].recipe),
        (butter, 1)
    );
    assert_eq!(plan.reservation.stock[oats], 1);
    building.stock[oats] = 0;
    building.stock[wood] = 1;
    work[butter] = Fraction::integer(0);
    work[salt_method] = Fraction::integer(100);
    let winter = plan_morning(&rules, definition, building, &prices, 1, &estate, &work).unwrap();
    assert!(winter.recipes.is_empty());
    assert_eq!(winter.reservation.stock[wood], 0);
    let summer = plan_morning(&rules, definition, building, &prices, 6, &estate, &work).unwrap();
    assert_eq!(summer.recipes.len(), 1);
    assert_eq!(summer.recipes[0].method, salt_method);
    assert_eq!(summer.reservation.stock[wood], 1);
}

#[test]
fn ck526_prepaid_good_is_shared_once_within_its_method_only() {
    let rules = crate::fixtures::shipped();
    let wood = crate::fixtures::good(&rules, "hardwood");
    let method = &rules
        .buildings
        .iter()
        .find(|kind| kind.id == "wright")
        .unwrap()
        .methods[0];
    let mut recipe = method.recipes[0].clone();
    recipe.input = crate::RecipeInput::Good("hardwood".into());
    recipe.input_units = 1;
    recipe.input_denominator = 2500; // 0.4 milliunit per batch.
    recipe.extra_inputs.clear();
    recipe.work_milli = 1000;
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let stock = vec![0; rules.goods.len()];
    let mut basis = crate::RecipeState::default();
    assert_eq!(
        ck_economy::internal::production_tests::daily_rounding::post_daily_fraction(
            &mut basis,
            0,
            u32::try_from(wood).unwrap(),
            &Fraction::ratio(2, 5)
        ),
        Some(1)
    );
    let (_, first) = plan_recipe_prepaid(
        &rules,
        &prices,
        method,
        &recipe,
        &stock,
        &Fraction::integer(1),
        &basis,
        0,
    )
    .unwrap();
    assert_eq!(first.batches, Fraction::integer(1));
    assert_eq!(first.post_debits(&mut basis, 0).unwrap()[wood], 0);
    let (_, second) = plan_recipe_prepaid(
        &rules,
        &prices,
        method,
        &recipe,
        &stock,
        &Fraction::integer(1),
        &basis,
        0,
    )
    .unwrap();
    assert_eq!(second.batches, Fraction::ratio(1, 2));
    assert_eq!(second.post_debits(&mut basis, 0).unwrap()[wood], 0);
    let (_, exhausted) = plan_recipe_prepaid(
        &rules,
        &prices,
        method,
        &recipe,
        &stock,
        &Fraction::integer(1),
        &basis,
        0,
    )
    .unwrap();
    let (_, other_pool) = plan_recipe_prepaid(
        &rules,
        &prices,
        method,
        &recipe,
        &stock,
        &Fraction::integer(1),
        &basis,
        1,
    )
    .unwrap();
    assert_eq!(exhausted.batches, Fraction::integer(0));
    assert_eq!(other_pool.batches, Fraction::integer(0));
}

#[test]
fn ck499_recipe_output_and_value_keep_an_exact_tool_factor() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::shipped();
    let straw = crate::fixtures::good(&rules, "straw");
    let outputs = BTreeMap::from([(
        0,
        BTreeMap::from([("straw".into(), Fraction::integer(1001))]),
    )]);
    let factors = BTreeMap::from([(0, Fraction::ratio(2, 3))]);
    let mut state = crate::RecipeState::default();
    let posted =
        round_level_outputs_exact(&rules, &mut state, &outputs, &factors, 120_000).unwrap();
    assert_eq!(posted[straw], 667);
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let prices = vec![1000; rules.goods.len()];
    record_full_condition_value_exact(
        &rules,
        &prices,
        &mut place.buildings[farm],
        &outputs,
        &factors,
    )
    .unwrap();
    assert_eq!(
        place.buildings[farm]
            .condition
            .production_value
            .current_milli,
        ExactRatio::from_signed(2002, 3)
    );
}

#[test]
fn ck499_recipe_planner_excludes_repair_stock_and_opened_pantry() {
    let mut rules = crate::fixtures::shipped();
    let good = crate::fixtures::good(&rules, "hardwood");
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "wright")
        .unwrap();
    let mut recipe = rules.buildings[kind].methods[0].recipes[0].clone();
    recipe.input = crate::RecipeInput::Good("hardwood".into());
    recipe.input_units = 1;
    recipe.input_denominator = 1;
    recipe.extra_inputs.clear();
    recipe.work_milli = 1000;
    rules.buildings[kind].methods[0].recipes = vec![recipe];
    let definition = &rules.buildings[kind];
    let mut place = crate::fixtures::place(&rules, 1);
    let index = crate::swap_tests::add_building(&rules, &mut place, "wright", 1);
    place.buildings[index].stock[good] = 1;
    place.buildings[index]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 10);
    place.buildings[index]
        .condition
        .repair_reserve
        .entry(ck_economy::building_condition::RepairSource::Building)
        .or_default()
        .insert(
            u32::try_from(good).unwrap(),
            ck_economy::building_condition::RepairReserveLot::new(1010, 10, 1).unwrap(),
        );
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let holds = ck_economy::contracts::PlaceEstateLocks::snapshot(
        &place,
        &ck_economy::contracts::ContractBook::default(),
    )
    .unwrap();
    let locks = (0..rules.goods.len())
        .map(|i| {
            holds
                .building_good_split(index, u32::try_from(i).unwrap())
                .unwrap()
        })
        .collect::<Vec<_>>();
    let work = vec![Fraction::integer(1); definition.methods.len()];
    let held = plan_morning(
        &rules,
        definition,
        &place.buildings[index],
        &prices,
        4,
        &locks,
        &work,
    )
    .unwrap();
    assert!(held.recipes.is_empty());
    let mut free = place.buildings[index].clone();
    free.condition.repair_reserve.clear();
    let no_locks = vec![crate::daily_production::HoldSplit::default(); rules.goods.len()];
    let unheld = plan_morning(&rules, definition, &free, &prices, 4, &no_locks, &work).unwrap();
    assert!(!unheld.recipes.is_empty());
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture compares direct and class recipes in both allocation paths."
)]
fn ck526_ranked_direct_and_class_recipes_share_one_prepaid_good() {
    let mut rules = crate::fixtures::shipped();
    let wood = crate::fixtures::good(&rules, "hardwood");
    let oats = crate::fixtures::good(&rules, "oats");
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "wright")
        .unwrap();
    let mut first = rules.buildings[kind].methods[0].clone();
    let mut direct = first.recipes[0].clone();
    direct.input = crate::RecipeInput::Good("hardwood".into());
    direct.input_units = 1;
    direct.input_denominator = 2500;
    direct.extra_inputs.clear();
    direct.work_milli = 1000;
    let mut class = direct.clone();
    class.input = crate::RecipeInput::Class("wood".into());
    class.input_units = 2;
    class.input_denominator = 5;
    direct.extra_inputs.push(crate::RecipeIngredient {
        input: crate::RecipeInput::Good("oats".into()),
        quantity: crate::ProductionRatio {
            numerator: 1,
            denominator: 1,
        },
    });
    first.recipes = vec![direct, class];
    let mut second = first.clone();
    second.id = "other_pool".into();
    rules.buildings[kind].methods = vec![first, second];
    let definition = &rules.buildings[kind];
    let mut place = crate::fixtures::place(&rules, 1);
    let index = crate::swap_tests::add_building(&rules, &mut place, "wright", 2);
    place.buildings[index].method_levels = vec![1, 1];
    crate::fixtures::sync_levels(&rules, &mut place.buildings[index]);
    let building = &mut place.buildings[index];
    building.stock[oats] = 1;
    assert_eq!(
        ck_economy::internal::production_tests::daily_rounding::post_daily_fraction(
            &mut building.recipe_state,
            0,
            u32::try_from(wood).unwrap(),
            &Fraction::ratio(2, 5)
        ),
        Some(1)
    );
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let estate = vec![crate::daily_production::HoldSplit::default(); rules.goods.len()];
    let planned = plan_morning(
        &rules,
        definition,
        building,
        &prices,
        4,
        &estate,
        &[Fraction::integer(2), Fraction::integer(1)],
    )
    .unwrap();
    assert_eq!(planned.recipes.len(), 2);
    assert_eq!(planned.recipes[0].method, 0);
    assert_eq!(planned.recipes[0].plan.batches, Fraction::integer(1));
    assert_eq!(planned.recipes[1].method, 0);
    assert_eq!(planned.recipes[1].plan.batches, Fraction::ratio(1, 2));
    assert_eq!(planned.reservation.stock[oats], 1);
    assert_eq!(planned.reservation.stock[wood], 0);
    assert!(
        planned
            .reservation
            .pantry_milli
            .iter()
            .all(|&amount| amount == 0)
    );
    let locks = ck_economy::contracts::PlaceEstateLocks::snapshot(
        &place,
        &ck_economy::contracts::ContractBook::default(),
    )
    .unwrap();
    let shared = allocate_shared_morning(
        &rules,
        definition,
        &place.buildings[index],
        index,
        &prices,
        ck_sim::Date {
            year: 769,
            month: 4,
            day: 2,
            hour: 12,
        },
        &estate,
        &locks,
        &vec![None; rules.herd_species.len()],
        &[
            vec![(0, Fraction::integer(2))],
            vec![(1, Fraction::integer(1))],
        ],
        None,
        &CuttingSpeeds::new(),
    )
    .unwrap();
    assert_eq!(shared.stock.recipes.len(), 2);
    assert_eq!(shared.stock.recipes[0].plan.batches, Fraction::integer(1));
    assert_eq!(shared.stock.recipes[1].plan.batches, Fraction::ratio(1, 2));
}

#[test]
fn ck519_closing_clip_uses_saved_work_and_month_tools_factor() {
    use ck_sim::Canonical;
    let rules = crate::fixtures::shipped();
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "shearing")
        .unwrap();
    let sheep = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "sheep")
        .unwrap();
    let wool = crate::fixtures::good(&rules, "wool");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    crate::fixtures::sync_levels(&rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[sheep] = 10;
    building.recipe_state.fleece.insert("sheep".into(), 120_000);
    building.level_records[0]
        .shear_month
        .add_day(10, 8000)
        .unwrap();
    building.level_records[0]
        .shear_month
        .add_work(&Fraction::ratio(1, 4))
        .unwrap();
    let mut bytes = Vec::new();
    building.level_records[0]
        .shear_month
        .encode(&mut bytes)
        .unwrap();
    building.level_records[0].shear_month =
        ck_economy::upkeep::ShearMonth::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let output = shear_close(&rules, definition, building, &prices, 6).unwrap();
    assert_eq!(output[wool], 6);
    assert_eq!(building.herds[sheep], 10);
    assert!(!building.recipe_state.fleece.contains_key("sheep"));
}
