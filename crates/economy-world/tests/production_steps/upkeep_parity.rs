//! Upkeep against a second way to reckon it.

use ck_economy::fuel::class_ranking;
use ck_economy::internal::production_tests::ledger_ops::{fraction_value, split_fraction};
use ck_economy::internal::production_tests::rules_data::missing_data;
use ck_economy::{BuildingState, DataError, RecipeFraction, Rules};
use ck_economy_herds_upkeep::internal::production_tests::upkeep::{
    Allocation, Need, allocate, allocate_building, need_order,
};
use ck_economy_production::fixtures::{
    flatten_pasture, generic_test_wood_tool, shipped_production_fixture,
};
use ck_economy_production::recipe::draw_class;
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;
use std::collections::BTreeMap;
use std::path::Path;

fn q(n: i64, d: i64) -> ExactRatio {
    ExactRatio::from_signed(i128::from(n), i128::from(d))
}

fn oracle_allocate(
    rules: &Rules,
    prices: &[u64],
    stock: &mut [ExactRatio],
    needs: &[Need],
) -> Result<Vec<Allocation>, DataError> {
    let zero = ExactRatio::ZERO;
    if stock.len() != rules.goods.len() || stock.iter().any(|n| n < &zero) {
        return Err(missing_data("upkeep.stock".into(), "invalid stock"));
    }
    let order = need_order(needs)?;
    let mut result = vec![
        Allocation {
            drawn: vec![zero.clone(); rules.goods.len()],
            opened: vec![0; rules.goods.len()],
            supplied: zero.clone(),
            factor: ExactRatio::ONE,
        };
        needs.len()
    ];
    for index in order {
        let need = &needs[index];
        if need.amount == zero {
            continue;
        }
        let mut available = stock
            .iter()
            .map(|amount| ExactRatio::new((amount * BigInt::from(1000)).to_integer(), 1000.into()))
            .collect::<Vec<_>>();
        let exact = draw_class(
            rules,
            prices,
            &mut available,
            &need.class,
            &BTreeMap::new(),
            &need.amount,
        )?;
        let supplied = exact
            .iter()
            .zip(&rules.goods)
            .fold(zero.clone(), |sum, (amount, good)| {
                sum + amount
                    * ExactRatio::from_unsigned(good.category_supplied(&need.class, 1), 1000)
            });
        for (good, amount) in exact.iter().enumerate() {
            let debit = ExactRatio::new(
                (amount * BigInt::from(1000)).ceil().to_integer(),
                1000.into(),
            );
            stock[good] -= &debit;
            result[index].drawn[good] = debit;
        }
        result[index].supplied = supplied.clone();
        let factor = (supplied / &need.amount).max(ExactRatio::from_signed(4, 5));
        result[index].factor =
            ExactRatio::new((factor * BigInt::from(1000)).to_integer(), 1000.into());
    }
    Ok(result)
}

fn oracle_allocate_building(
    rules: &Rules,
    prices: &[u64],
    building: &mut BuildingState,
    reserved: &[u64],
    needs: &[Need],
) -> Result<Vec<Allocation>, DataError> {
    if building.stock.len() != rules.goods.len() || reserved.len() != rules.goods.len() {
        return Err(missing_data(
            "upkeep.stock".into(),
            "invalid stock dimensions",
        ));
    }
    let mut available = Vec::with_capacity(rules.goods.len());
    for (index, good) in rules.goods.iter().enumerate() {
        let whole = building.stock[index]
            .checked_sub(reserved[index])
            .ok_or_else(|| missing_data("upkeep.stock".into(), "survival reserve exceeds stock"))?;
        let pantry = building
            .recipe_state
            .pantry_milli
            .get(&good.id)
            .copied()
            .unwrap_or(0);
        let fraction = fraction_value(building.recipe_state.pantry_fractions.get(&good.id))?;
        available.push(
            ExactRatio::from(whole) + (ExactRatio::from(pantry) + fraction) / BigInt::from(1000),
        );
    }
    let mut allocations = oracle_allocate(rules, prices, &mut available, needs)?;
    for allocation_index in need_order(needs)? {
        for (index, good) in rules.goods.iter().enumerate() {
            let debit = &allocations[allocation_index].drawn[index] * BigInt::from(1000);
            if debit == ExactRatio::ZERO {
                continue;
            }
            let old = ExactRatio::from_integer(
                building
                    .recipe_state
                    .pantry_milli
                    .get(&good.id)
                    .copied()
                    .unwrap_or(0)
                    .into(),
            ) + fraction_value(building.recipe_state.pantry_fractions.get(&good.id))?;
            let from_stock = (debit.clone() - old.clone()).max(ExactRatio::ZERO);
            let units = u64::try_from((from_stock / BigInt::from(1000)).ceil().to_integer())
                .map_err(|_| missing_data("upkeep.stock".into(), "opening overflow"))?;
            building.stock[index] = building.stock[index]
                .checked_sub(units)
                .ok_or_else(|| missing_data("upkeep.stock".into(), "stock underflow"))?;
            allocations[allocation_index].opened[index] = units;
            let remainder = old + BigInt::from(units) * 1000 - debit;
            let (milli, fraction) = split_fraction(&remainder)?;
            building
                .recipe_state
                .pantry_milli
                .insert(good.id.clone(), milli);
            if let Some(fraction) = fraction {
                building
                    .recipe_state
                    .pantry_fractions
                    .insert(good.id.clone(), fraction);
            } else {
                building.recipe_state.pantry_fractions.remove(&good.id);
            }
        }
    }
    Ok(allocations)
}

#[test]
fn allocate_preserves_canonical_stock_and_zero_need_price_deferral() {
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let wood = rules
        .goods
        .iter()
        .position(|good| good.id == "hardwood")
        .unwrap();
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    assert_ne!(wood, oats);

    // Zero-only needs defer price validation and leave stock untouched.
    let mut stock_zero = vec![q(0, 1); rules.goods.len()];
    stock_zero[oats] = ExactRatio::from_signed(2, 4);
    let mut oracle_zero = stock_zero.clone();
    let zero_needs = [Need {
        level: 0,
        class: "tools".into(),
        amount: q(0, 1),
    }];
    let bad_prices = Vec::new();
    let got_zero = allocate(&rules, &bad_prices, &mut stock_zero, &zero_needs).unwrap();
    let exp_zero = oracle_allocate(&rules, &bad_prices, &mut oracle_zero, &zero_needs).unwrap();
    assert_eq!(got_zero, exp_zero);
    assert_eq!(stock_zero[oats].numer(), oracle_zero[oats].numer());
    assert_eq!(stock_zero[oats].denom(), oracle_zero[oats].denom());

    // A positive need preserves the reduced parts of undrawn stock.
    let mut stock_pos = vec![q(0, 1); rules.goods.len()];
    stock_pos[wood] = q(1, 1);
    stock_pos[oats] = ExactRatio::from_signed(2, 4);
    let mut oracle_pos = stock_pos.clone();
    let pos_needs = [Need {
        level: 0,
        class: "tools".into(),
        amount: q(1, 4),
    }];
    let got_pos = allocate(&rules, &prices, &mut stock_pos, &pos_needs).unwrap();
    let exp_pos = oracle_allocate(&rules, &prices, &mut oracle_pos, &pos_needs).unwrap();
    assert_eq!(got_pos, exp_pos);
    assert_eq!(stock_pos[oats].numer(), BigInt::from(1));
    assert_eq!(stock_pos[oats].denom(), BigInt::from(2));
    assert_eq!(stock_pos[oats].numer(), oracle_pos[oats].numer());
    assert_eq!(stock_pos[oats].denom(), oracle_pos[oats].denom());
}

#[test]
fn allocate_overflow_and_non_micro_fallbacks_match_oracle_without_double_debit() {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    generic_test_wood_tool(&mut rules);
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let ranking = class_ranking(&rules, &prices, "tools", &BTreeMap::new(), false).unwrap();
    assert!(ranking.len() >= 2);
    let first = ranking[0];
    let second = ranking[1];

    // Case 1: non-micro denominators (1/7, 1/3) across multiple goods and needs.
    let mut stock_a = vec![q(0, 1); rules.goods.len()];
    stock_a[first] = ExactRatio::from_signed(150, 1000);
    stock_a[second] = ExactRatio::from_signed(2000, 1000);
    let mut stock_b = stock_a.clone();
    let needs = [
        Need {
            level: 0,
            class: "tools".into(),
            amount: q(1, 7),
        },
        Need {
            level: 1,
            class: "tools".into(),
            amount: q(1, 3),
        },
        Need {
            level: 0,
            class: "tools".into(),
            amount: q(1, 2000),
        },
    ];
    let got = allocate(&rules, &prices, &mut stock_a, &needs).unwrap();
    let exp = oracle_allocate(&rules, &prices, &mut stock_b, &needs).unwrap();
    assert_eq!(got, exp);
    assert_eq!(stock_a, stock_b);

    // Case 2: stock and need fit u128, but intermediate avail_milli * eff_pm overflows u128
    // AFTER drawing from `first` in the same need, proving no speculative debit is applied twice.
    let mut over_a = vec![q(0, 1); rules.goods.len()];
    over_a[first] = q(1, 1); // drawn first in fast path before `second` overflows!
    over_a[second] = ExactRatio::from_unsigned(u128::MAX / 100, 1000);
    let mut over_b = over_a.clone();
    let over_needs = [
        Need {
            level: 0,
            class: "tools".into(),
            amount: ExactRatio::from_unsigned(u128::MAX / 500_000_000, 1000),
        },
        Need {
            level: 1,
            class: "tools".into(),
            amount: q(3, 10),
        },
    ];
    let got_over = allocate(&rules, &prices, &mut over_a, &over_needs).unwrap();
    let exp_over = oracle_allocate(&rules, &prices, &mut over_b, &over_needs).unwrap();
    assert_eq!(got_over, exp_over);
    assert_eq!(over_a, over_b);

    // Case 3: supplied_micro * 1000 overflows u128 while avail_milli * eff_pm fits u128.
    let mut mul_a = vec![q(0, 1); rules.goods.len()];
    let near_supply = u128::MAX / 500; // micro-supply fits u128, * 1000 overflows u128
    let eff_first = rules.goods[first].category_supplied("tools", 1);
    mul_a[first] = ExactRatio::from_unsigned(near_supply / eff_first, 1000);
    let mut mul_b = mul_a.clone();
    let mul_needs = [Need {
        level: 0,
        class: "tools".into(),
        amount: ExactRatio::from_unsigned(near_supply, 1_000_000),
    }];
    let got_mul = allocate(&rules, &prices, &mut mul_a, &mul_needs).unwrap();
    let exp_mul = oracle_allocate(&rules, &prices, &mut mul_b, &mul_needs).unwrap();
    assert_eq!(got_mul, exp_mul);
    assert_eq!(mul_a, mul_b);
}

#[test]
fn allocate_building_oracle_pantry_fractions() {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    flatten_pasture(&mut rules);
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let ranking = class_ranking(&rules, &prices, "tools", &BTreeMap::new(), false).unwrap();
    let tool = ranking[0];
    let tool_id = rules.goods[tool].id.clone();

    // Fractional pantry remainders across debit <= pantry, deficit = 1, 1000, 1001, and 1/7 fallback.
    let half = RecipeFraction {
        numerator: vec![1],
        denominator: vec![2],
    };
    for (pantry, need_amount) in [
        (500_u64, q(300, 1000)),  // debit <= pantry
        (500_u64, q(501, 1000)),  // deficit = 1
        (500_u64, q(1500, 1000)), // deficit = 1000
        (500_u64, q(1501, 1000)), // deficit = 1001
        (0_u64, q(1, 7)),         // non-micro fallback with stored sub-milli fraction
    ] {
        let mut b1 = shipped_production_fixture(&rules)
            .places
            .remove(0)
            .buildings
            .remove(0);
        b1.stock.fill(0);
        b1.stock[tool] = 5;
        b1.recipe_state.pantry_milli.clear();
        b1.recipe_state.pantry_fractions.clear();
        if pantry > 0 {
            b1.recipe_state.pantry_milli.insert(tool_id.clone(), pantry);
        }
        b1.recipe_state
            .pantry_fractions
            .insert(tool_id.clone(), half.clone());
        // Unknown key outside rules.goods is ignored by allocate_building.
        b1.recipe_state.pantry_fractions.insert(
            "not_a_real_good".into(),
            RecipeFraction {
                numerator: vec![0],
                denominator: vec![0],
            },
        );
        let mut b2 = b1.clone();
        let reserved = vec![0; rules.goods.len()];
        let needs = [Need {
            level: 0,
            class: "tools".into(),
            amount: need_amount,
        }];
        let got = allocate_building(&rules, &prices, &mut b1, &reserved, &needs).unwrap();
        let exp = oracle_allocate_building(&rules, &prices, &mut b2, &reserved, &needs).unwrap();
        assert_eq!(got, exp);
        assert_eq!(b1.stock, b2.stock);
        assert_eq!(b1.recipe_state.pantry_milli, b2.recipe_state.pantry_milli);
        assert_eq!(
            b1.recipe_state.pantry_fractions,
            b2.recipe_state.pantry_fractions
        );
    }
}

#[test]
fn allocate_building_validation_scope_and_error_order() {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    flatten_pasture(&mut rules);
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let ranking = class_ranking(&rules, &prices, "tools", &BTreeMap::new(), false).unwrap();
    let tool = ranking[0];
    let other = (0..rules.goods.len()).find(|&i| i != tool).unwrap();
    let other_id = rules.goods[other].id.clone();

    // Validation scope & first-error order: malformed fraction on undrawn known good is refused,
    // and reserve error precedes fraction error on the same or earlier good.
    let bad_frac = RecipeFraction {
        numerator: vec![2],
        denominator: vec![4], // unreduced
    };
    let mut b_bad = shipped_production_fixture(&rules)
        .places
        .remove(0)
        .buildings
        .remove(0);
    b_bad.stock.fill(1);
    b_bad.recipe_state.pantry_fractions.clear();
    b_bad
        .recipe_state
        .pantry_fractions
        .insert(other_id.clone(), bad_frac);
    let zero_needs = [Need {
        level: 0,
        class: "tools".into(),
        amount: q(0, 1),
    }];
    let err_frac = allocate_building(
        &rules,
        &[],
        &mut b_bad.clone(),
        &vec![0; rules.goods.len()],
        &zero_needs,
    )
    .unwrap_err();
    let exp_frac = oracle_allocate_building(
        &rules,
        &[],
        &mut b_bad.clone(),
        &vec![0; rules.goods.len()],
        &zero_needs,
    )
    .unwrap_err();
    assert_eq!(err_frac.to_string(), exp_frac.to_string());

    let mut res_bad = vec![0; rules.goods.len()];
    res_bad[other] = 2; // reserve exceeds stock on the same good as bad_frac
    let err_res =
        allocate_building(&rules, &[], &mut b_bad.clone(), &res_bad, &zero_needs).unwrap_err();
    let exp_res =
        oracle_allocate_building(&rules, &[], &mut b_bad, &res_bad, &zero_needs).unwrap_err();
    assert_eq!(err_res.to_string(), exp_res.to_string());

    // Zero-only needs with valid building defer price validation.
    let mut b_ok = shipped_production_fixture(&rules)
        .places
        .remove(0)
        .buildings
        .remove(0);
    b_ok.stock.fill(1);
    b_ok.recipe_state.pantry_fractions.clear();
    assert!(
        allocate_building(
            &rules,
            &[],
            &mut b_ok,
            &vec![0; rules.goods.len()],
            &zero_needs
        )
        .is_ok()
    );
}
