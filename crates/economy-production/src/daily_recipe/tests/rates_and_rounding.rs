//! Tests for integer credit rates, producer work attribution, and pooled rounding.

use super::*;

#[test]
fn ck519_integer_recipe_credit_rates_match_accepted_for_every_shipped_kind() {
    let rules = crate::fixtures::shipped();
    for definition in &rules.buildings {
        let expected = ck_economy::internal::production_tests::food_credit::building_recipe_rates(
            &rules, definition,
        )
        .unwrap();
        let rates = recipe_credit_rates(&rules, definition).unwrap();
        assert_eq!(rates.len(), expected.len());
        for (actual, expected) in rates.iter().zip(expected) {
            assert_eq!(actual.as_ref().map(rational), expected, "{}", definition.id);
        }
    }
}

#[test]
fn ck519_recipe_work_uses_the_producer_pool_and_manager_factor() {
    let rules = crate::fixtures::shipped();
    let (definition, method) = rules
        .buildings
        .iter()
        .find_map(|definition| {
            definition
                .methods
                .iter()
                .position(|method| method.id == "butter_making")
                .map(|method| (definition, method))
        })
        .unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    let index = crate::swap_tests::add_building(&rules, &mut place, &definition.id, 1);
    let building = &mut place.buildings[index];
    building.method_levels[method] = 1;
    crate::fixtures::sync_levels(&rules, building);
    let pools = crate::level_job_pools(definition, &building.method_levels).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| pool.places * 1_000_000)
        .collect::<Vec<_>>();
    let work = level_work(definition, building, &pools, &staffed, 800).unwrap();
    let producer = definition.methods[method].producer.as_ref().unwrap();
    let places = definition.methods[method]
        .jobs
        .iter()
        .find(|job| &job.id == producer)
        .unwrap()
        .places;
    assert_eq!(work[method].len(), 1);
    assert_eq!(
        work[method][0].1,
        Fraction::ratio(u128::from(places) * 4, 5)
    );
    let remaining = pools
        .iter()
        .map(|pool| Fraction::ratio(u128::from(pool.places) * 27, 50))
        .collect::<Vec<_>>();
    let exact = level_work_exact(definition, building, &pools, &remaining, 800, 1000).unwrap();
    assert_eq!(
        exact[method][0].1,
        work[method][0].1.mul(&Fraction::ratio(27, 50))
    );
}

#[test]
fn ck519_morning_plan_reserves_without_changing_stock_or_rounding() {
    let rules = crate::fixtures::rules();
    let mut definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap()
        .clone();
    definition.methods.truncate(1);
    definition.methods[0].recipes = vec![crate::Recipe {
        input: crate::RecipeInput::Good("hardwood".into()),
        input_units: 1,
        input_denominator: 1,
        extra_inputs: vec![],
        physical_byproducts: vec![],
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("oats".into(), 1000)]),
        season: None,
    }];
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let wood = crate::fixtures::good(&rules, "hardwood");
    let building = &mut place.buildings[farm];
    building.stock[wood] = 2;
    let before = building.clone();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let locks = vec![crate::daily_production::HoldSplit::default(); rules.goods.len()];
    let result = plan_morning(
        &rules,
        &definition,
        building,
        &prices,
        3,
        &locks,
        &[Fraction::integer(1)],
    )
    .unwrap();
    assert_eq!(result.recipes.len(), 1);
    assert_eq!(result.reservation.stock[wood], 1);
    assert_eq!(result.remaining_work[0], Fraction::integer(0));
    let mut levels = vec![vec![(0, Fraction::integer(1))]];
    let output = result.attribute(&definition, &mut levels).unwrap();
    assert_eq!(output[&0]["oats"], Fraction::integer(1000));
    assert_eq!(levels[0][0].1, Fraction::integer(0));
    assert_eq!(*building, before);
    let mut splits = locks.clone();
    splits[wood] = crate::daily_production::HoldSplit { old: 1, made: 0 };
    building.stock[wood] += 1;
    let opened = result
        .consume(&rules, &definition, building, &splits, &locks)
        .unwrap();
    assert_eq!(opened[wood], 1);
    assert_eq!(building.stock[wood], 2);
    assert!(building.recipe_state.monthly_inputs.contains_key(&0));
}

#[test]
fn ck519_recipe_order_matches_the_exact_monthly_value_order() {
    let rules = crate::fixtures::shipped();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let method = rules
        .buildings
        .iter()
        .flat_map(|building| &building.methods)
        .find(|method| method.recipes.len() >= 2)
        .unwrap();
    let values = method
        .recipes
        .iter()
        .map(|recipe| {
            recipe
                .outputs_milli
                .iter()
                .map(|(id, units)| {
                    let good = rules.goods.iter().position(|good| good.id == *id).unwrap();
                    u128::from(*units) * u128::from(prices[good])
                })
                .sum::<u128>()
        })
        .collect::<Vec<_>>();
    let mut expected = (0..method.recipes.len()).collect::<Vec<_>>();
    expected.sort_by(|&a, &b| {
        (values[b] * u128::from(method.recipes[a].work_milli))
            .cmp(&(values[a] * u128::from(method.recipes[b].work_milli)))
    });
    assert_eq!(recipe_order(&rules, &prices, method).unwrap(), expected);
}

#[test]
fn ck519_container_need_retains_half_milli_each_day() {
    let rules = crate::fixtures::shipped();
    let (definition, method) = rules
        .buildings
        .iter()
        .find_map(|definition| {
            definition
                .methods
                .iter()
                .position(|method| method.containers_per_output.contains_key("cow_cheese"))
                .map(|method| (definition, method))
        })
        .unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    let index = crate::swap_tests::add_building(&rules, &mut place, &definition.id, 1);
    let building = &mut place.buildings[index];
    building.method_levels[method] = 1;
    crate::fixtures::sync_levels(&rules, building);
    let level = building.level_records[0].number;
    let outputs = BTreeMap::from([(
        level,
        BTreeMap::from([("cow_cheese".into(), Fraction::integer(1000))]),
    )]);
    let mut sum = 0;
    for day in 1..=30 {
        let needs = round_container_needs(
            &rules,
            definition,
            &building.level_records,
            &mut building.recipe_state,
            &outputs,
        )
        .unwrap();
        let debit = needs.get(&level).copied().unwrap_or(0);
        assert_eq!(debit, u64::from(day % 2 == 1));
        sum += debit;
    }
    assert_eq!(sum, 15);
}

#[test]
fn ck519_level_output_rounds_the_factored_month_to_date() {
    let rules = crate::fixtures::rules();
    let good = crate::fixtures::good(&rules, "hardwood");
    let outputs = BTreeMap::from([(
        3,
        BTreeMap::from([("hardwood".into(), Fraction::ratio(5, 8))]),
    )]);
    let factors = BTreeMap::from([(3, 800)]);
    let mut state = crate::RecipeState::default();
    assert_eq!(
        round_level_outputs(&rules, &mut state, &outputs, &factors, 120_000).unwrap()[good],
        0
    );
    assert_eq!(
        round_level_outputs(&rules, &mut state, &outputs, &factors, 120_000).unwrap()[good],
        1
    );
    let before = state.clone();
    assert!(round_level_outputs(&rules, &mut state, &outputs, &BTreeMap::new(), 120_000).is_none());
    assert_eq!(state, before);
}

#[test]
fn ck519_recipe_work_attributes_outputs_by_level_in_order() {
    let mut levels = vec![(3, Fraction::integer(1)), (9, Fraction::integer(4))];
    let output = BTreeMap::from([("cheese".into(), Fraction::integer(9))]);
    let assigned = attribute_outputs(&mut levels, &Fraction::integer(3), &output).unwrap();
    assert_eq!(assigned[&3]["cheese"], Fraction::integer(3));
    assert_eq!(assigned[&9]["cheese"], Fraction::integer(6));
    assert_eq!(levels[0].1, Fraction::integer(0));
    assert_eq!(levels[1].1, Fraction::integer(2));
    let before = levels.clone();
    assert!(attribute_outputs(&mut levels, &Fraction::integer(3), &output).is_none());
    assert_eq!(levels, before);
}

#[test]
fn ck519_recipe_output_uses_the_physical_class_members() {
    let input = Requirement {
        input: Input::Class {
            id: "milk".into(),
            quality: BTreeMap::new(),
        },
        per_batch: Fraction::integer(1),
    };
    let plan = Plan {
        batches: Fraction::integer(2),
        physical: vec![vec![Fraction::ratio(1, 2), Fraction::ratio(3, 2)]],
    };
    let recipe = crate::Recipe {
        input: crate::RecipeInput::Class("milk".into()),
        input_units: 1,
        input_denominator: 1,
        extra_inputs: vec![],
        physical_byproducts: vec![crate::PhysicalByproduct {
            input_class: "milk".into(),
            output_good: "whey".into(),
            quantity: crate::ProductionRatio {
                numerator: 1,
                denominator: 2,
            },
        }],
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("cheese".into(), 1000)]),
        season: None,
    };
    let output = plan.output_milli(&[input], &recipe).unwrap();
    assert_eq!(output["cheese"], Fraction::integer(2000));
    assert_eq!(output["whey"], Fraction::integer(1000));
}

#[test]
fn ck518_curing_three_disjoint_inputs_obey_the_scarcest() {
    let rules = crate::fixtures::shipped();
    let method = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
        .iter()
        .find(|m| m.id == "fish_curing")
        .unwrap();
    let fish = crate::fixtures::good(&rules, "white_fish");
    let salt = crate::fixtures::good(&rules, "sea_salt");
    let wood = crate::fixtures::good(&rules, "hardwood");
    let prices = rules
        .goods
        .iter()
        .map(|g| g.base_price * 1000)
        .collect::<Vec<_>>();
    let mut stock = vec![0; rules.goods.len()];
    stock[fish] = 3000;
    stock[salt] = 250;
    stock[wood] = 100_000;
    let (_, whole) = plan_recipe(
        &rules,
        &prices,
        method,
        &method.recipes[0],
        &stock,
        &Fraction::ratio(30, 1000),
    )
    .unwrap();
    assert_eq!(whole.batches, Fraction::integer(1));
    assert_eq!(whole.physical[0][fish], Fraction::ratio(100, 37));
    let mut basis = crate::RecipeState::default();
    let debits = whole.post_debits(&mut basis, 0).unwrap();
    assert_eq!((debits[fish], debits[salt]), (2703, 250));
    assert_eq!(
        basis.monthly_inputs[&0][&u32::try_from(fish).unwrap()].prepaid(),
        Some(Fraction::ratio(11, 37))
    );
    stock[salt] = 125;
    let (_, half) = plan_recipe(
        &rules,
        &prices,
        method,
        &method.recipes[0],
        &stock,
        &Fraction::ratio(30, 1000),
    )
    .unwrap();
    assert_eq!(half.batches, Fraction::ratio(1, 2));
    assert_eq!(half.physical[0][fish], Fraction::ratio(50, 37));
    let mut basis = crate::RecipeState::default();
    let debits = half.post_debits(&mut basis, 0).unwrap();
    assert_eq!((debits[fish], debits[salt]), (1352, 125));
    assert_eq!(
        basis.monthly_inputs[&0][&u32::try_from(fish).unwrap()].prepaid(),
        Some(Fraction::ratio(24, 37))
    );
}

#[test]
fn ck519_recipe_preview_and_post_share_month_to_date_rounding() {
    let half_milli = Plan {
        batches: Fraction::integer(1),
        physical: vec![vec![Fraction::ratio(1, 2000)]],
    };
    let mut state = crate::RecipeState::default();
    assert_eq!(half_milli.preview_debits(&state, 4), Some(vec![1]));
    assert_eq!(half_milli.post_debits(&mut state, 4), Some(vec![1]));
    assert_eq!(half_milli.preview_debits(&state, 4), Some(vec![0]));
    assert_eq!(half_milli.post_debits(&mut state, 4), Some(vec![0]));
}

#[test]
fn ck519_pooled_recipe_shares_an_overlapping_good_without_double_counting() {
    let rules = crate::fixtures::rules();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let wood = crate::fixtures::good(&rules, "hardwood");
    let inputs = vec![
        Requirement {
            input: Input::Good(wood),
            per_batch: Fraction::integer(1),
        },
        Requirement {
            input: Input::Good(wood),
            per_batch: Fraction::integer(1),
        },
    ];
    let mut stock = vec![0; rules.goods.len()];
    stock[wood] = 2000;
    let result = plan(&rules, &prices, &stock, &inputs, &Fraction::integer(3)).unwrap();
    assert_eq!(result.batches, Fraction::integer(1));
    assert_eq!(result.physical[0][wood], Fraction::integer(1));
    assert_eq!(result.physical[1][wood], Fraction::integer(1));
    let mut rounding = crate::RecipeState::default();
    let preview = result.preview_debits(&rounding, 0).unwrap();
    assert_eq!(preview[wood], 2000);
    assert_eq!(result.post_debits(&mut rounding, 0).unwrap(), preview);
}

#[test]
fn ck519_integer_recipe_plan_matches_pooled_monthly_allocation() {
    let rules = crate::fixtures::shipped();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let find = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
    let inputs = vec![
        Requirement {
            input: Input::Class {
                id: "milk".into(),
                quality: BTreeMap::from([("sheep_milk".into(), 1700)]),
            },
            per_batch: Fraction::ratio(5, 2),
        },
        Requirement {
            input: Input::Class {
                id: "salt".into(),
                quality: BTreeMap::new(),
            },
            per_batch: Fraction::ratio(1, 16),
        },
    ];
    let reference = inputs
        .iter()
        .map(|input| crate::recipe_batch::Requirement {
            input: input.input.clone(),
            per_batch: rational(&input.per_batch),
        })
        .collect::<Vec<_>>();
    let mut stock = vec![0; rules.goods.len()];
    stock[find("sheep_milk")] = 1000;
    stock[find("cow_milk")] = 800;
    stock[find("sea_salt")] = 125;
    let expected = crate::recipe_batch::plan(
        &rules,
        &prices,
        &stock,
        &reference,
        &ExactRatio::from_signed(1, 1),
    )
    .unwrap();
    let actual = plan(&rules, &prices, &stock, &inputs, &Fraction::integer(1)).unwrap();
    assert_eq!(rational(&actual.batches), expected.batches);
    assert_eq!(
        actual
            .preview_debits(&crate::RecipeState::default(), 0)
            .unwrap(),
        expected.debit_milli
    );
    for (actual, expected) in actual.physical.iter().zip(expected.physical) {
        for (actual, expected) in actual.iter().zip(expected) {
            assert_eq!(rational(actual), expected);
        }
    }
}
