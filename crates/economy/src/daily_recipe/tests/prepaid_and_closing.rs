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
        basis.post_daily_fraction(0, u32::try_from(wood).unwrap(), &Fraction::ratio(2, 5)),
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
        .entry(crate::building_condition::RepairSource::Building)
        .or_default()
        .insert(
            u32::try_from(good).unwrap(),
            crate::building_condition::RepairReserveLot::new(1010, 10, 1).unwrap(),
        );
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let holds = crate::contracts::PlaceEstateLocks::snapshot(
        &place,
        &crate::contracts::ContractBook::default(),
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
    crate::tests::sync_levels(&rules, &mut place.buildings[index]);
    let building = &mut place.buildings[index];
    building.stock[oats] = 1;
    assert_eq!(
        building.recipe_state.post_daily_fraction(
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
    let locks = crate::contracts::PlaceEstateLocks::snapshot(
        &place,
        &crate::contracts::ContractBook::default(),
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
#[expect(
    clippy::too_many_lines,
    reason = "The witness covers the closing clip and its saved basis."
)]
fn ck519_closing_payday_clips_before_resetting_the_saved_basis() {
    use ck_sim::Canonical;
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    let sheep = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "sheep")
        .unwrap();
    rules.herd_species[sheep].births_pm_year = 0;
    rules.herd_species[sheep].deaths_pm_year = 0;
    let wool = crate::fixtures::good(&rules, "wool");
    let farm_rules = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let shear = farm_rules
        .methods
        .iter_mut()
        .find(|method| method.id == "shearing")
        .unwrap();
    shear.recipes[0].outputs_milli.insert("wool".into(), 5000);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let shearing = definition
        .methods
        .iter()
        .position(|method| method.id == "shearing")
        .unwrap();
    let herding = definition
        .methods
        .iter()
        .position(|method| method.id == "sheep_herding")
        .unwrap();
    let mut state = crate::tests::shipped_production_fixture(&rules);
    state.places[0]
        .market
        .enter(u32::try_from(wool).unwrap(), 1);
    crate::rehydrate_market_prices(&rules, &mut state).unwrap();
    state.places[0]
        .trade
        .worked_days_millionths
        .insert((0, 0, "peasant_labour".into()), 30_000_000);
    let building = state.places[0]
        .buildings
        .iter_mut()
        .find(|building| building.kind == "farm")
        .unwrap();
    building.wage_offers.insert("peasant_labour".into(), 10);
    building.stock[wool] = 1_000_000; // No source room for the clip.
    building.levels = 2;
    building.method_levels.fill(0);
    building.method_levels[shearing] = 1;
    building.method_levels[herding] = 1;
    crate::tests::sync_levels(&rules, building);
    building.herds.fill(0);
    building.herds[sheep] = 10;
    // The saved fleece would make 50 units at a full tools factor.
    building.recipe_state.fleece.insert("sheep".into(), 120_000);
    let record = building
        .level_records
        .iter_mut()
        .find(|record| record.method as usize == shearing)
        .unwrap();
    // Three fifths of the tools and nothing for the rest: the clip is four fifths.
    record
        .shear_month
        .exact_tools
        .add_day(
            &ExactRatio::ONE,
            &ExactRatio::from_signed(3, 5),
            &ExactRatio::ZERO,
        )
        .unwrap();
    record.shear_month.add_work(&Fraction::ratio(1, 2)).unwrap();
    let mut exact_clip = building.clone();
    exact_clip.condition.value = 30_000;
    let month = &mut exact_clip
        .level_records
        .iter_mut()
        .find(|record| record.method as usize == shearing)
        .unwrap()
        .shear_month;
    month.exact_tools = crate::upkeep::ShearTools::default();
    month
        .exact_tools
        .add_day(
            &ExactRatio::ONE,
            &ExactRatio::from_signed(1, 3),
            &ExactRatio::from_signed(2, 3),
        )
        .unwrap();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let output =
        shear_close_with_exact_tools(&rules, definition, &mut exact_clip, &prices, 6).unwrap();
    assert_eq!(output[wool], 20);
    assert_eq!(
        exact_clip.condition.production_value.current_milli,
        ExactRatio::from_signed(i128::from(250 * prices[wool]), 6)
    );
    crate::prepare_place_counters(&mut state.places[0].counters, rules.goods.len()).unwrap();
    let mut fully_supplied = state.clone();
    fully_supplied.places[0].buildings[0]
        .level_records
        .iter_mut()
        .find(|record| record.method as usize == shearing)
        .unwrap()
        .shear_month
        .exact_tools = crate::upkeep::ShearTools::default();
    let mut restored = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    crate::rehydrate_market_prices(&rules, &mut restored).unwrap();
    assert_eq!(state.places[0].counters, restored.places[0].counters);
    let closing_date = ck_sim::Date {
        year: 768,
        month: 7,
        day: 1,
        hour: 12,
    };
    let mut worn = fully_supplied.clone();
    worn.places[0].buildings[0].condition.value = 30_000;
    let opening_price = worn.places[0].prices_milli[wool];
    let worn_ledger = crate::run_closing_payday(&rules, &mut worn, closing_date).unwrap();
    assert_eq!(worn_ledger.produced[wool], 25);
    assert_eq!(
        worn.places[0].buildings[0]
            .condition
            .production_value
            .current_milli,
        ExactRatio::from(50 * opening_price)
    );
    let full_ledger = crate::run_closing_payday(&rules, &mut fully_supplied, closing_date).unwrap();
    assert_eq!(full_ledger.produced[wool], 50);
    let restored_ledger = crate::run_closing_payday(&rules, &mut restored, closing_date).unwrap();
    let ledger = crate::run_closing_payday(&rules, &mut state, closing_date).unwrap();
    assert_eq!(ledger, restored_ledger);
    assert_eq!(state, restored);
    assert_eq!(ledger.produced[wool], 40);
    let segment = crate::daily_ledger::payday_segment(&ledger.places[0]).unwrap();
    assert_eq!(segment.entered["closing-month clip"][wool], 40);
    assert_eq!(segment.left["wages allocated"][wool], 10);
    assert_eq!(segment.entered["wages routed"][wool], 10);
    assert!(segment.reconciles());
    assert!(state.places[0].pops[0].stock[wool] >= 10);
    let building = state.places[0]
        .buildings
        .iter()
        .find(|building| building.kind == "farm")
        .unwrap();
    assert_eq!(building.stock[wool], 1_000_000);
    let record = building
        .level_records
        .iter()
        .find(|record| record.method as usize == shearing)
        .unwrap();
    assert_eq!(record.shear_month.work(), Some(Fraction::integer(0)));
    assert_eq!(record.shear_month, crate::upkeep::ShearMonth::default());
}

#[test]
fn ck519_closing_payday_does_not_repeat_the_months_raw_output() {
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    crate::rehydrate_market_prices(&rules, &mut state).unwrap();
    for building in &mut state.places[0].buildings {
        building.herds.fill(0);
        building.recipe_state.fleece.clear();
    }
    let date = ck_sim::Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 12,
    };
    let mut made_raw = false;
    for day in 27..=31 {
        let daily = crate::run_daily_economy(
            &rules,
            &mut state,
            ck_sim::Date {
                month: 3,
                day,
                ..date
            },
        )
        .unwrap();
        made_raw |= daily.produced.iter().any(|&amount| amount > 0);
    }
    assert!(made_raw, "the daily fixture must produce before payday");
    let closing = crate::run_closing_payday(&rules, &mut state, date).unwrap();
    assert!(closing.produced.iter().all(|&amount| amount == 0));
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
    crate::tests::sync_levels(&rules, building);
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
        crate::upkeep::ShearMonth::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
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
