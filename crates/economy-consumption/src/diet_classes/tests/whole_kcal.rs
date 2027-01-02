//! The whole-kcal test and its held food, meal and order cases.

use super::*;
use crate::diet_classes::orders::as_ranked;

fn ck518_daily_use_assigns_trials_to_their_entries() {
    assert_eq!(split_trial_units(5, &[1, 1]), Some(vec![3, 2]));
    assert_eq!(split_trial_units(7, &[1, 2]), Some(vec![2, 5]));
    let known = Knowledge {
        known: true,
        present: true,
        factor_pm: 1000,
    };
    let unknown = Knowledge {
        known: false,
        present: true,
        factor_pm: 1000,
    };
    let class = WeightEntry {
        share_pm: 500,
        class: true,
        members: vec![1, 2],
    };
    let entries = vec![
        WeightEntry {
            share_pm: 500,
            class: false,
            members: vec![0],
        },
        class.clone(),
    ];
    assert_eq!(
        daily_entry_use(1000, &entries, &[known, unknown, unknown], 100, 1000),
        Some(vec![950, 50])
    );
    let all_unknown = vec![WeightEntry {
        share_pm: 1000,
        ..class
    }];
    assert_eq!(
        daily_entry_use(1000, &all_unknown, &[known, unknown, unknown], 100, 1000),
        Some(vec![100])
    );
}

fn ck518_trial_row_shares_each_entrys_remaining_keep_room() {
    let entries = vec![
        Entry {
            shortfall: 0,
            share_ppm: 0,
            members: vec![],
        },
        Entry {
            shortfall: 8_000,
            share_ppm: 1_000_000,
            members: vec![0],
        },
    ];
    let trials = vec![Trial {
        good: 1,
        shortfall: 2_000,
    }];
    let prepared = PreparedDiet {
        weights: vec![
            WeightEntry {
                share_pm: 500,
                class: false,
                members: vec![1],
            },
            WeightEntry {
                share_pm: 1000,
                class: true,
                members: vec![0, 1],
            },
        ],
        targets: GroupTargets {
            entries: vec![0, 8_000],
            shares_ppm: vec![0, 1_000_000],
            trials: trials.clone(),
        },
        entries: entries.clone(),
    };
    let total = 12_000;
    let other = vec![0, 0];
    let limits = [100, 100];
    let kcal = [1_000, 1_000];
    let rates = [300_000, 300_000];
    let daily = [2_000, 4_000];
    for (stock, expected) in [(7, vec![0, 2]), (8, vec![0, 1])] {
        let held = [stock, 0];
        let input = FoodConversion {
            total,
            kcal: &kcal,
            held: &held,
            other_kcal: &other,
            person_limits: &limits,
            entries: &entries,
            buying: &as_ranked(&entries),
            trials: &trials,
        };
        assert_eq!(
            trial_orders_with_keep_days(
                &input,
                &prepared,
                KeepRoom {
                    rates: &rates,
                    daily: &daily
                }
            )
            .map(|food| food.orders),
            Some(expected)
        );
    }
}

fn ck518_fish_entry_orders_fresh_then_preserved_within_keep_days() {
    let entries = vec![Entry {
        shortfall: 88_800,
        share_ppm: 1_000_000,
        members: vec![0, 1],
    }];
    let kcal = [370, 1_000];
    let assigned = assign_held(&kcal, &[0, 0], &[1_000, 1_000], &entries).unwrap();
    assert_eq!(
        orders_with_keep_days(
            &kcal,
            &[300_000, 1_015],
            &assigned.limits,
            &[1_480],
            &assigned
        ),
        Some(vec![8, 86])
    );
}

fn ck518_ten_daily_gallons_of_milk_target_ten() {
    let entries = vec![Entry {
        shortfall: 7_200_000,
        share_ppm: 1_000_000,
        members: vec![0],
    }];
    let kcal = [3_000];
    let assigned = assign_held(&kcal, &[0], &[10_000], &entries).unwrap();
    assert_eq!(
        orders_with_keep_days(&kcal, &[500_000], &assigned.limits, &[30_000], &assigned),
        Some(vec![10])
    );
}

fn ck518_mixed_diet_members_share_keep_time_in_kcal() {
    let entries = vec![Entry {
        shortfall: 240_000,
        share_ppm: 1_000_000,
        members: vec![0, 1, 2],
    }];
    let kcal = [1_000, 500, 1_500];
    let rates = [300_000, 130_000, 0];
    let limits = [1_000, 1_000, 1_000];
    let assigned = assign_held(&kcal, &[0, 0, 0], &limits, &entries).unwrap();
    assert_eq!(
        orders_with_keep_days(&kcal, &rates, &assigned.limits, &[4_000], &assigned),
        Some(vec![8, 24, 147])
    );
    let assigned = assign_held(&kcal, &[10, 0, 0], &limits, &entries).unwrap();
    let orders =
        orders_with_keep_days(&kcal, &rates, &assigned.limits, &[4_000], &assigned).unwrap();
    assert_eq!(
        orders[0], 0,
        "stock above its cap is kept and stops further orders"
    );
}

fn held_direct_milk_is_not_reused_by_overlapping_classes() {
    let entries = vec![
        Entry {
            shortfall: 3000,
            share_ppm: 333_334,
            members: vec![0],
        },
        Entry {
            shortfall: 3000,
            share_ppm: 333_333,
            members: vec![0, 1],
        },
        Entry {
            shortfall: 3000,
            share_ppm: 333_333,
            members: vec![0, 1],
        },
    ];
    let result = assign_held(&[3000, 1850], &[1, 0], &[10, 10], &entries).unwrap();
    assert_eq!(result.assigned, vec![vec![1, 0], vec![0, 0], vec![0, 0]]);
    assert_eq!(
        result
            .entries
            .iter()
            .map(|entry| entry.shortfall)
            .collect::<Vec<_>>(),
        vec![0, 3000, 3000]
    );
    assert_eq!(result.limits, vec![9, 10]);
    assert_eq!(
        orders_without_trials(&[3000, 1850], &result.limits, &result.entries),
        Some(vec![2, 0])
    );
}

fn pantry_energy_is_not_reused_across_overlapping_entries() {
    let entries = vec![
        Entry {
            shortfall: 100,
            share_ppm: 500_000,
            members: vec![0],
        },
        Entry {
            shortfall: 100,
            share_ppm: 500_000,
            members: vec![0],
        },
    ];
    let result = assign_held_with_other(&[100], &[0], &[150], &[10], &entries, None).unwrap();
    assert_eq!(result.assigned_other, vec![vec![100], vec![50]]);
    assert_eq!(result.entries[0].shortfall, 0);
    assert_eq!(result.entries[1].shortfall, 50);
}

fn conversion_shares_room_between_known_class_and_one_trial() {
    let total = 1000;
    let kcal = [100, 100];
    let held = [0, 0];
    let other = [0, 0];
    let limits = [20, 20];
    let entries = [Entry {
        shortfall: 960,
        share_ppm: 1_000_000,
        members: vec![0],
    }];
    let trials = [Trial {
        good: 1,
        shortfall: 40,
    }];
    let input = FoodConversion {
        total,
        kcal: &kcal,
        held: &held,
        other_kcal: &other,
        person_limits: &limits,
        entries: &entries,
        buying: &as_ranked(&entries),
        trials: &trials,
    };
    assert_eq!(
        convert_food(&input).map(|food| food.orders),
        Some(vec![9, 1])
    );
    let held_trial = [0, 1];
    let input_with_trial = FoodConversion {
        held: &held_trial,
        ..input
    };
    assert_eq!(
        convert_food(&input_with_trial).map(|food| food.orders),
        Some(vec![9, 0])
    );
}

fn price_per_taste_weighted_kcal_is_compared_exactly_at_the_largest_inputs() {
    let member = |good: usize, price: u64, kcal: u64, factor_pm: u16| Member {
        good,
        price,
        kcal,
        factor_pm,
        known: true,
    };
    // Both prices and kcal at the top of their words and the factor at 1,000: a product of 2^144.
    let dear = member(0, u64::MAX, 1, 1000);
    let cheap = member(1, u64::MAX, u64::MAX, 1000);
    assert_eq!(rank_members(&[dear, cheap]), Some(vec![1, 0]));
    // The same cost per kcal ties by good order.
    assert_eq!(
        rank_members(&[
            member(3, u64::MAX, u64::MAX, 1000),
            member(2, u64::MAX, u64::MAX, 1000)
        ]),
        Some(vec![2, 3])
    );
    // A taste factor of 2,000 halves the cost per kcal.
    assert_eq!(
        rank_members(&[member(0, 100, 1, 1000), member(1, 150, 1, 2000)]),
        Some(vec![1, 0])
    );
}

fn all_unknown_group_leaves_the_nontrial_target_unassigned() {
    let entries = [WeightEntry {
        share_pm: 1000,
        class: true,
        members: vec![0, 1],
    }];
    let goods = [Knowledge {
        known: false,
        present: true,
        factor_pm: 0,
    }; 2];
    let result = group_targets(1000, &entries, &goods, 100, 1000).unwrap();
    assert_eq!(result.entries, vec![0]);
    assert_eq!(
        result
            .trials
            .iter()
            .map(|trial| trial.shortfall)
            .collect::<Vec<_>>(),
        vec![50, 50]
    );
    assert_eq!(
        known_wanted_milli(&entries, &goods, &[100, 100], &result),
        Some(vec![0, 0])
    );
    let no_trials = group_targets(1000, &entries, &goods, 0, 1000).unwrap();
    assert!(no_trials.trials.is_empty());
}

fn class_wanted_history_splits_kcal_equally_not_units() {
    let entries = [WeightEntry {
        share_pm: 1000,
        class: true,
        members: vec![0, 1],
    }];
    let goods = [Knowledge {
        known: true,
        present: true,
        factor_pm: 1000,
    }; 2];
    let targets = group_targets(8000, &entries, &goods, 100, 1000).unwrap();
    assert_eq!(
        known_wanted_milli(&entries, &goods, &[1000, 2000], &targets),
        Some(vec![4000, 2000])
    );
}

fn meal_closes_largest_deficit_then_eats_unassigned_food() {
    let eaten = meal_distribution(
        100,
        &[60, 40],
        &[vec![100, 0, 0], vec![0, 20, 0]],
        &[vec![0], vec![1]],
        &[0, 0, 100],
    )
    .unwrap();
    assert_eq!(eaten, vec![60, 20, 20]);
}

fn unassigned_seaweed_and_two_equal_foods_feed_the_rest() {
    let eaten = meal_distribution(100, &[100], &[vec![0, 0]], &[vec![0]], &[100, 100]).unwrap();
    assert_eq!(eaten, vec![50, 50]);
    let seaweed = meal_distribution(100, &[100], &[vec![0, 0]], &[vec![0]], &[0, 100]).unwrap();
    assert_eq!(seaweed, vec![0, 100]);
}

fn meal_trial_portion_eats_unassigned_before_entry_surplus() {
    let eaten = meal_distribution(1000, &[900], &[vec![1000, 0]], &[vec![0]], &[0, 100]).unwrap();
    assert_eq!(eaten, vec![900, 100]);
}

fn meal_uses_assigned_surplus_after_unassigned_food_is_exhausted() {
    let eaten = meal_distribution(
        100,
        &[50, 50],
        &[vec![90, 0, 0], vec![0, 0, 0]],
        &[vec![0], vec![1]],
        &[0, 0, 10],
    )
    .unwrap();
    assert_eq!(eaten, vec![90, 0, 10]);
}

fn unknown_class_trials_leave_the_remainder_to_known_entries() {
    let entries = [
        WeightEntry {
            share_pm: 500,
            class: false,
            members: vec![0],
        },
        WeightEntry {
            share_pm: 500,
            class: true,
            members: vec![1, 2],
        },
    ];
    let goods = [
        Knowledge {
            known: true,
            present: true,
            factor_pm: 1000,
        },
        Knowledge {
            known: false,
            present: true,
            factor_pm: 1000,
        },
        Knowledge {
            known: false,
            present: true,
            factor_pm: 1000,
        },
    ];
    let targets = group_targets(1000, &entries, &goods, 100, 1000).unwrap();
    assert_eq!(targets.entries, [950, 0]);
    assert_eq!(targets.shares_ppm, [1_000_000, 0]);
    assert_eq!(
        targets
            .trials
            .iter()
            .map(|trial| (trial.good, trial.shortfall))
            .collect::<Vec<_>>(),
        [(1, 25), (2, 25)]
    );
    assert_eq!(
        known_wanted_milli(&entries, &goods, &[100, 100, 100], &targets),
        Some(vec![9500, 0, 0])
    );
    let mut unknown = goods;
    unknown[0].known = false;
    unknown[0].present = false;
    let all_unknown = group_targets(1000, &entries, &unknown, 100, 1000).unwrap();
    assert_eq!(all_unknown.entries, [0, 0]);
}

fn overlapping_entries_make_one_combined_trial() {
    let entries = [
        WeightEntry {
            share_pm: 600,
            class: false,
            members: vec![0],
        },
        WeightEntry {
            share_pm: 100,
            class: false,
            members: vec![1],
        },
        WeightEntry {
            share_pm: 100,
            class: true,
            members: vec![1, 2],
        },
        WeightEntry {
            share_pm: 200,
            class: true,
            members: vec![1, 2, 3, 4, 5, 6],
        },
    ];
    let mut goods = vec![
        Knowledge {
            known: true,
            present: true,
            factor_pm: 1000
        };
        7
    ];
    goods[1].known = false;
    let targets = group_targets(10_000, &entries, &goods, 100, 1000).unwrap();
    assert_eq!(targets.trials.len(), 1);
    assert_eq!(
        (targets.trials[0].good, targets.trials[0].shortfall),
        (1, 169)
    );
    let mut held = vec![0; 7];
    held[1] = 3000;
    assert_eq!(
        trial_shortfalls(&targets.trials, &held).unwrap()[0].shortfall,
        0
    );
    assert_eq!(targets.entries.iter().copied().sum::<u128>(), 9831);
}

fn diet_order_puts_direct_goods_before_canonical_class_keys() {
    let rules = ck_economy::fixtures::shipped();
    let profile = BTreeMap::from([
        ("fish".into(), 10),
        ("oats".into(), 10),
        ("dairy".into(), 10),
        ("cow_milk".into(), 10),
    ]);
    let ordered = profile_order(&rules, &profile).unwrap();
    assert_eq!(
        ordered
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>(),
        ["oats", "cow_milk", "dairy", "fish"]
    );
}

fn rules_accept_diet_food_classes_and_reject_unknown_entries() {
    let mut rules = ck_economy::fixtures::shipped();
    let milk_share = rules.diet_profiles["peasant"]["dairy"];
    rules.validate("fixture").unwrap();
    let profile = rules.diet_profiles.get_mut("peasant").unwrap();
    profile.remove("dairy");
    profile.insert("missing_food".into(), milk_share);
    assert!(rules.validate("fixture").is_err());
}

fn prepared_diet_ranks_known_dairy_and_excludes_unknown_members() {
    let rules = ck_economy::fixtures::shipped();
    let profile = BTreeMap::from([("dairy".into(), 1000)]);
    let mut knowledge = vec![
        Knowledge {
            known: true,
            present: true,
            factor_pm: 1000
        };
        rules.goods.len()
    ];
    let mut prices = vec![10_000; rules.goods.len()];
    let cow = rules
        .goods
        .iter()
        .position(|good| good.id == "cow_milk")
        .unwrap();
    let butter = rules
        .goods
        .iter()
        .position(|good| good.id == "butter")
        .unwrap();
    let buttermilk = rules
        .goods
        .iter()
        .position(|good| good.id == "buttermilk")
        .unwrap();
    prices[cow] = 60;
    prices[buttermilk] = 20;
    prices[butter] = 1;
    knowledge[butter].known = false;
    let prepared = prepare_diet(&rules, &profile, &knowledge, &prices, 9000, 100, 1000).unwrap();
    assert_eq!(prepared.entries[0].members[0], buttermilk);
    assert!(!prepared.entries[0].members.contains(&butter));
    assert_eq!(prepared.targets.trials.len(), 1);
    assert_eq!(prepared.targets.trials[0].good, butter);
    let wanted = wanted_members(&prepared.weights, &knowledge, 100).unwrap();
    assert!(wanted[cow] && wanted[buttermilk] && wanted[butter]);
    let no_trials = wanted_members(&prepared.weights, &knowledge, 0).unwrap();
    assert!(!no_trials[butter]);
}

fn dairy_orders_five_buttermilk_when_milk_is_dearer_per_kcal() {
    let rules = ck_economy::fixtures::shipped();
    let profile = BTreeMap::from([("dairy".into(), 1000)]);
    let knowledge = vec![
        Knowledge {
            known: true,
            present: true,
            factor_pm: 1000
        };
        rules.goods.len()
    ];
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let total = 9000;
    let prepared = prepare_diet(&rules, &profile, &knowledge, &prices, total, 100, 1000).unwrap();
    let kcal = rules.goods.iter().map(|good| good.kcal).collect::<Vec<_>>();
    let held = vec![0_u128; rules.goods.len()];
    let other = vec![0; rules.goods.len()];
    let limits = vec![10_u128; rules.goods.len()];
    let orders = convert_food(&FoodConversion {
        total,
        kcal: &kcal,
        held: &held,
        other_kcal: &other,
        person_limits: &limits,
        entries: &prepared.entries,
        buying: &as_ranked(&prepared.entries),
        trials: &prepared.targets.trials,
    })
    .unwrap()
    .orders;
    let buttermilk = rules
        .goods
        .iter()
        .position(|good| good.id == "buttermilk")
        .unwrap();
    assert_eq!(orders[buttermilk], 5);
    assert_eq!(orders.iter().sum::<u128>(), 5);
}

fn prepared_overlapping_diet_orders_one_trial_and_counts_held_once() {
    let rules = ck_economy::fixtures::shipped();
    let profile = BTreeMap::from([
        ("oats".into(), 600),
        ("cow_milk".into(), 100),
        ("milk".into(), 100),
        ("dairy".into(), 200),
    ]);
    let mut knowledge = vec![
        Knowledge {
            known: true,
            present: true,
            factor_pm: 1000
        };
        rules.goods.len()
    ];
    let cow = rules
        .goods
        .iter()
        .position(|good| good.id == "cow_milk")
        .unwrap();
    knowledge[cow].known = false;
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let total = 10_000;
    let prepared = prepare_diet(&rules, &profile, &knowledge, &prices, total, 100, 1000).unwrap();
    assert_eq!(prepared.targets.trials[0].shortfall, 169);
    let kcal = rules.goods.iter().map(|good| good.kcal).collect::<Vec<_>>();
    let mut held = vec![0_u128; rules.goods.len()];
    let other = vec![0; rules.goods.len()];
    let limits = vec![100_u128; rules.goods.len()];
    let make_orders = |held: &[u128]| {
        convert_food(&FoodConversion {
            total,
            kcal: &kcal,
            held,
            other_kcal: &other,
            person_limits: &limits,
            entries: &prepared.entries,
            buying: &as_ranked(&prepared.entries),
            trials: &prepared.targets.trials,
        })
        .unwrap()
        .orders
    };
    assert_eq!(make_orders(&held)[cow], 1);
    held[cow] = 1;
    assert_eq!(make_orders(&held)[cow], 0);
}

fn taste_can_reorder_known_dairy_without_ordering_unknowns() {
    let mut members = [
        Member {
            good: 0,
            price: 90,
            kcal: 1800,
            factor_pm: 1000,
            known: true,
        },
        Member {
            good: 1,
            price: 250,
            kcal: 3250,
            factor_pm: 1000,
            known: true,
        },
        Member {
            good: 2,
            price: 1,
            kcal: 1000,
            factor_pm: 1000,
            known: false,
        },
    ];
    assert_eq!(rank_members(&members), Some(vec![0, 1]));
    members[1].factor_pm = 2000;
    assert_eq!(rank_members(&members), Some(vec![1, 0]));
}

fn trial_and_known_class_share_the_same_room() {
    let trials = [Trial {
        good: 1,
        shortfall: 40,
    }];
    let entries = [Entry {
        shortfall: 960,
        share_ppm: 1_000_000,
        members: vec![0],
    }];
    assert_eq!(
        joint_orders(1000, &[100, 100], &[20, 20], &trials, &entries),
        Some(vec![9, 1])
    );
}

fn no_trials_round_each_entry_up_without_reusing_a_limit() {
    let entries = [
        Entry {
            shortfall: 301,
            share_ppm: 0,
            members: vec![0],
        },
        Entry {
            shortfall: 300,
            share_ppm: 0,
            members: vec![0, 1],
        },
    ];
    assert_eq!(
        orders_without_trials(&[300, 200], &[2, 3], &entries),
        Some(vec![2, 2])
    );
}

fn known_entries_use_a_fixed_budget_and_the_remainder_fits() {
    let entries = [
        Entry {
            shortfall: 480,
            share_ppm: 500_000,
            members: vec![0],
        },
        Entry {
            shortfall: 480,
            share_ppm: 500_000,
            members: vec![1],
        },
    ];
    assert_eq!(
        joint_orders(900, &[250, 150], &[20, 20], &[], &entries),
        Some(vec![1, 4])
    );
}

fn class_chooses_a_lower_ranked_member_that_fits_and_shares_limits() {
    let entries = [Entry {
        shortfall: 200,
        share_ppm: 1_000_000,
        members: vec![0, 1],
    }];
    assert_eq!(
        joint_orders(100, &[200, 100], &[1, 1], &[], &entries),
        Some(vec![0, 1])
    );
    let entries = [
        Entry {
            shortfall: 100,
            share_ppm: 500_000,
            members: vec![0],
        },
        Entry {
            shortfall: 100,
            share_ppm: 500_000,
            members: vec![0],
        },
    ];
    assert_eq!(
        joint_orders(200, &[100], &[1], &[], &entries),
        Some(vec![1])
    );
}

/// The wanting of food in whole kcal, kept in one test to stay under the harness table cap.
#[test]
fn the_wanting_of_food_works_in_whole_kcal() {
    ck518_daily_use_assigns_trials_to_their_entries();
    ck518_trial_row_shares_each_entrys_remaining_keep_room();
    ck518_fish_entry_orders_fresh_then_preserved_within_keep_days();
    ck518_ten_daily_gallons_of_milk_target_ten();
    ck518_mixed_diet_members_share_keep_time_in_kcal();
    held_direct_milk_is_not_reused_by_overlapping_classes();
    pantry_energy_is_not_reused_across_overlapping_entries();
    conversion_shares_room_between_known_class_and_one_trial();
    price_per_taste_weighted_kcal_is_compared_exactly_at_the_largest_inputs();
    all_unknown_group_leaves_the_nontrial_target_unassigned();
    class_wanted_history_splits_kcal_equally_not_units();
    meal_closes_largest_deficit_then_eats_unassigned_food();
    unassigned_seaweed_and_two_equal_foods_feed_the_rest();
    meal_trial_portion_eats_unassigned_before_entry_surplus();
    meal_uses_assigned_surplus_after_unassigned_food_is_exhausted();
    unknown_class_trials_leave_the_remainder_to_known_entries();
    overlapping_entries_make_one_combined_trial();
    diet_order_puts_direct_goods_before_canonical_class_keys();
    rules_accept_diet_food_classes_and_reject_unknown_entries();
    prepared_diet_ranks_known_dairy_and_excludes_unknown_members();
    dairy_orders_five_buttermilk_when_milk_is_dearer_per_kcal();
    prepared_overlapping_diet_orders_one_trial_and_counts_held_once();
    taste_can_reorder_known_dairy_without_ordering_unknowns();
    trial_and_known_class_share_the_same_room();
    no_trials_round_each_entry_up_without_reusing_a_limit();
    known_entries_use_a_fixed_budget_and_the_remainder_fits();
    class_chooses_a_lower_ranked_member_that_fits_and_shares_limits();
    fresh_food_counts_for_the_days_it_keeps();
    overlapping_entries_count_fresh_food_once_each_within_its_own_days();
    the_last_fresh_unit_earns_no_more_than_the_days_it_keeps();
    ck874_calories_are_bought_by_price_alone();
    ck874_what_is_held_goes_by_taste_and_what_is_bought_by_price();
    ck874_a_class_is_ordered_again_by_what_is_on_offer();
    ck874_a_second_order_keeps_the_trial_and_its_room();
    ck874_a_second_order_keeps_to_the_days_that_food_keeps();
}

/// A thousand kcal of a class whose first member keeps two days at 100 kcal a day, and whose second is grain.
fn two_day_class(shortfall: u128) -> Entry {
    Entry {
        shortfall,
        share_ppm: 1_000_000,
        members: vec![0, 1],
    }
}

fn fresh_food_counts_for_the_days_it_keeps() {
    let kcal = [100, 100, 100];
    let rates = [300_000, 0, 0];
    let limits = [1_000; 3];
    let daily = [100_u128];
    let keep = KeepRoom {
        rates: &rates,
        daily: &daily,
    };
    let entries = [two_day_class(1_000)];
    // Five fresh units in the barn, or two there and three at home: two days of either, and grain for the rest.
    for (held, other, units) in [([0, 0, 0], [500, 0, 0], 0), ([5, 0, 0], [0, 0, 0], 2)] {
        let input = FoodConversion {
            total: 1_000,
            kcal: &kcal,
            held: &held,
            other_kcal: &other,
            person_limits: &limits,
            entries: &entries,
            buying: &as_ranked(&entries),
            trials: &[],
        };
        let food = food_without_trials(&input, keep).unwrap();
        assert_eq!(food.orders, [0, 8, 0]);
        assert_eq!(food.units[0], units);
        assert_eq!(food.other[0], 200 - 100 * units);

        // With a trial of 100 kcal the excess still earns nothing: one unit of it is tried, and 700 is grain.
        let trials = [Trial {
            good: 2,
            shortfall: 100,
        }];
        let entries = [two_day_class(900)];
        let prepared = PreparedDiet {
            weights: vec![WeightEntry {
                share_pm: 1000,
                class: true,
                members: vec![0, 1, 2],
            }],
            targets: GroupTargets {
                entries: vec![900],
                shares_ppm: vec![1_000_000],
                trials: trials.to_vec(),
            },
            entries: entries.to_vec(),
        };
        let tried = FoodConversion {
            entries: &entries,
            buying: &as_ranked(&entries),
            trials: &trials,
            ..input
        };
        let food = trial_orders_with_keep_days(&tried, &prepared, keep).unwrap();
        assert_eq!(food.orders, [0, 7, 1]);
        assert_eq!(food.other[0] + 100 * food.units[0], 200);
    }
}

/// Two fresh units of 100 kcal are kept for two days of 75; they earn 150, and 850 is grain of 50 kcal a unit.
fn the_last_fresh_unit_earns_no_more_than_the_days_it_keeps() {
    let kcal = [100, 50, 50];
    let rates = [300_000, 0, 0];
    let daily = [75_u128];
    let keep = KeepRoom {
        rates: &rates,
        daily: &daily,
    };
    let entries = [two_day_class(1_000)];
    let input = FoodConversion {
        total: 1_000,
        kcal: &kcal,
        held: &[5, 0, 0],
        other_kcal: &[0, 0, 0],
        person_limits: &[1_000; 3],
        entries: &entries,
        buying: &as_ranked(&entries),
        trials: &[],
    };
    let food = food_without_trials(&input, keep).unwrap();
    assert_eq!((food.units[0], food.counted), (2, 150));
    assert_eq!(food.orders, [0, 17, 0]);

    // Beside a trial of 100 kcal the entry has 900: the same 150, 750 of grain and two units of the trial.
    let trials = [Trial {
        good: 2,
        shortfall: 100,
    }];
    let entries = [two_day_class(900)];
    let prepared = PreparedDiet {
        weights: vec![WeightEntry {
            share_pm: 1000,
            class: true,
            members: vec![0, 1, 2],
        }],
        targets: GroupTargets {
            entries: vec![900],
            shares_ppm: vec![1_000_000],
            trials: trials.to_vec(),
        },
        entries: entries.to_vec(),
    };
    let tried = FoodConversion {
        entries: &entries,
        buying: &as_ranked(&entries),
        trials: &trials,
        ..input
    };
    let food = trial_orders_with_keep_days(&tried, &prepared, keep).unwrap();
    assert_eq!((food.units[0], food.counted), (2, 150));
    assert_eq!(food.orders, [0, 15, 2]);
}

fn overlapping_entries_count_fresh_food_once_each_within_its_own_days() {
    let kcal = [100, 100];
    let rates = [300_000, 0];
    let daily = [100_u128, 50];
    let keep = KeepRoom {
        rates: &rates,
        daily: &daily,
    };
    let entries = [two_day_class(600), two_day_class(400)];
    for (units, counted) in [(2, 200), (3, 300), (9, 300)] {
        let input = FoodConversion {
            total: 1_000,
            kcal: &kcal,
            held: &[0, 0],
            other_kcal: &[100 * units, 0],
            person_limits: &[1_000; 2],
            entries: &entries,
            buying: &as_ranked(&entries),
            trials: &[],
        };
        let food = food_without_trials(&input, keep).unwrap();
        assert_eq!(food.other, [counted, 0]);
        // The second entry orders the fresh unit it still has room for.
        assert_eq!(food.orders, [u128::from(units == 2), 7]);
    }
}

fn ck874_calories_are_bought_by_price_alone() {
    let max = u64::MAX;
    let order = |kcal: &[u64], rates: &[u32], prices: &[u64]| {
        let known: Vec<_> = (0..kcal.len()).collect();
        buying_order(kcal, rates, prices, &known)
    };
    // Prices and calories at the top of their words are compared exactly.
    assert_eq!(order(&[1, max], &[0, 0], &[max, max]), Some(vec![1, 0]));
    assert_eq!(
        order(&[max, max - 1], &[0, 0], &[max, max]),
        Some(vec![0, 1])
    );
    // Of equal ones the first to spoil comes first, one that never spoils last, and then the earlier good.
    assert_eq!(
        order(
            &[200, 100, 300, 100],
            &[0, 1_000, 300_000, 0],
            &[4, 2, 6, 2]
        ),
        Some(vec![2, 1, 0, 3])
    );
    assert_eq!(order(&[0], &[0], &[1]), None);
}

/// A gives 200 kcal for 4 and B for 5, and B tastes twice as good.
fn ck874_what_is_held_goes_by_taste_and_what_is_bought_by_price() {
    let kcal = [200, 200];
    let rates = [0, 0];
    let prices = [4, 5];
    let member = |good: usize, factor_pm| Member {
        good,
        price: prices[good],
        kcal: 200,
        factor_pm,
        known: true,
    };
    let members = rank_members(&[member(0, 1000), member(1, 2000)]).unwrap();
    assert_eq!(members, [1, 0]);
    let buying = [Purchase {
        class: true,
        members: buying_order(&kcal, &rates, &prices, &members).unwrap(),
    }];
    let food = |held: [u128; 2], lacks| {
        let entries = [Entry {
            shortfall: lacks,
            share_ppm: 1_000_000,
            members: members.clone(),
        }];
        let input = FoodConversion {
            total: lacks,
            kcal: &kcal,
            held: &held,
            other_kcal: &[0, 0],
            person_limits: &[100; 2],
            entries: &entries,
            buying: &buying,
            trials: &[],
        };
        let keep = KeepRoom {
            rates: &rates,
            daily: &[10],
        };
        let food = food_without_trials(&input, keep).unwrap();
        (food.units, food.orders)
    };
    assert_eq!(food([1, 1], 200), (vec![0, 1], vec![0, 0]));
    assert_eq!(food([0, 0], 200), (vec![0, 0], vec![1, 0]));
    assert_eq!(food([1, 1], 1_000), (vec![1, 1], vec![3, 0]));
    assert_eq!(food([0, 0], 1_000), (vec![0, 0], vec![5, 0]));
}

fn class_order(class: usize, good: usize, units: u128) -> FoodOrder {
    let kind = FoodUseKind::Class(class);
    FoodOrder { kind, good, units }
}

/// The room of entries that lack this much, each with the goods it buys, and whether it is a class.
fn room_of(entries: &[(u128, u32, bool, &[usize])], daily: &[u128], limits: &[u128]) -> KnownRoom {
    let (mut lacking, mut buying) = (Vec::new(), Vec::new());
    for &(shortfall, share_ppm, class, members) in entries {
        let members = members.to_vec();
        buying.push(Purchase {
            class,
            members: members.clone(),
        });
        lacking.push(Entry {
            shortfall,
            share_ppm,
            members,
        });
    }
    let none = vec![0; entries.len()];
    KnownRoom::new(&lacking, &buying, daily, &none, limits).unwrap()
}

fn ck874_a_class_is_ordered_again_by_what_is_on_offer() {
    let room = room_of(&[(1_000, 0, true, &[0, 1])], &[10], &[100, 100]);
    let order = |mut offers: [u128; 2]| {
        let first = room.orders(&[200, 200], &[0, 0]).unwrap();
        assert_eq!(first, [class_order(0, 0, 5)]);
        let offer = OnOffer {
            units: &mut offers,
            first: &first,
        };
        room.orders_again(&[200, 200], &[0, 0], offer)
            .unwrap()
            .orders
    };
    let (a, b) = (
        |units| class_order(0, 0, units),
        |units| class_order(0, 1, units),
    );
    assert_eq!(order([2, 9]), [a(2), b(3)]);
    assert_eq!(order([1, 9]), [a(1), b(4)]);
    assert_eq!(order([0, 9]), [b(5)]);
    assert_eq!(order([1, 1]), [a(1), b(1)]);
    assert_eq!(order([0, 0]), []);

    // Two classes with a good in common count each unit of it once.
    let both = [(400, 0, true, &[0, 1][..]), (400, 0, true, &[0, 2])];
    let room = room_of(&both, &[10, 10], &[100; 3]);
    let kcal = [200; 3];
    let first = room.orders(&kcal, &[0; 3]).unwrap();
    assert_eq!(first, [class_order(0, 0, 2), class_order(1, 0, 2)]);
    let mut units = [3, 9, 9];
    let offer = OnOffer {
        units: &mut units,
        first: &first,
    };
    let again = room.orders_again(&kcal, &[0; 3], offer).unwrap().orders;
    assert_eq!(
        again,
        [
            class_order(0, 0, 2),
            class_order(1, 0, 1),
            class_order(1, 2, 1)
        ]
    );
    assert_eq!(units, [0, 9, 8]);
}

fn ck874_a_second_order_keeps_the_trial_and_its_room() {
    // Beside a trial, 900 kcal are left for a named good and a class of a cheap and a dear one, half each.
    let entries = [
        (450, 500_000, false, &[0][..]),
        (450, 500_000, true, &[1, 2]),
    ];
    let kcal = [150, 100, 200];
    let room = room_of(&entries, &[0, 0], &[50; 3]).beside_trials(900, false);
    let first = room.orders(&kcal, &[0; 3]).unwrap();
    let direct = FoodOrder {
        kind: FoodUseKind::Direct,
        good: 0,
        units: 3,
    };
    assert_eq!(first, [direct, class_order(1, 1, 4)]);
    // With one of the cheap on offer the rest is of the dear, and never above the room.
    let mut units = [0, 1, 9];
    let offer = OnOffer {
        units: &mut units,
        first: &first,
    };
    let again = room.orders_again(&kcal, &[0; 3], offer).unwrap().orders;
    assert_eq!(again, [direct, class_order(1, 1, 1), class_order(1, 2, 1)]);
}

fn ck874_a_second_order_keeps_to_the_days_that_food_keeps() {
    // The cheap one keeps a year, the next two days at 100 kcal a day, and the last a year.
    let rates = [0, 300_000, 0];
    let room = room_of(&[(1_000, 0, true, &[0, 1, 2])], &[100], &[100; 3]);
    let kcal = [100; 3];
    let first = room.orders(&kcal, &rates).unwrap();
    assert_eq!(first, [class_order(0, 0, 10)]);
    let mut units = [3, 9, 9];
    let offer = OnOffer {
        units: &mut units,
        first: &first,
    };
    let again = room.orders_again(&kcal, &rates, offer).unwrap().orders;
    let expected = [(0, 3), (1, 2), (2, 5)].map(|(good, units)| class_order(0, good, units));
    assert_eq!(again, expected);
}
