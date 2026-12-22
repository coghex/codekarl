//! Oracle parity, fallback, validation-order, and forestry own-wood tests.

use super::*;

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
        let exact = recipe::draw_class(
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
        let fraction =
            recipe::fraction_value(building.recipe_state.pantry_fractions.get(&good.id))?;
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
            let old =
                ExactRatio::from_integer(
                    building
                        .recipe_state
                        .pantry_milli
                        .get(&good.id)
                        .copied()
                        .unwrap_or(0)
                        .into(),
                ) + recipe::fraction_value(building.recipe_state.pantry_fractions.get(&good.id))?;
            let from_stock = (debit.clone() - old.clone()).max(ExactRatio::ZERO);
            let units = u64::try_from((from_stock / BigInt::from(1000)).ceil().to_integer())
                .map_err(|_| missing_data("upkeep.stock".into(), "opening overflow"))?;
            building.stock[index] = building.stock[index]
                .checked_sub(units)
                .ok_or_else(|| missing_data("upkeep.stock".into(), "stock underflow"))?;
            allocations[allocation_index].opened[index] = units;
            let remainder = old + BigInt::from(units) * 1000 - debit;
            let (milli, fraction) = recipe::split_fraction(&remainder)?;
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

fn oracle_forestry_own_wood(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    nominal: &[Vec<ExactRatio>],
    needs: &mut [Need],
) -> Result<Vec<Vec<ExactRatio>>, DataError> {
    let zero = ExactRatio::ZERO;
    if nominal.len() != building.level_records.len()
        || nominal.iter().any(|goods| goods.len() != rules.goods.len())
    {
        return Err(missing_data(
            "upkeep.forestry".into(),
            "level dimensions differ",
        ));
    }
    let mut used = vec![vec![zero.clone(); rules.goods.len()]; nominal.len()];
    if nominal.iter().flatten().all(|amount| amount == &zero) {
        return Ok(used);
    }
    for need in needs.iter_mut().filter(|need| need.class == "tools") {
        let record = building
            .level_records
            .get(need.level)
            .ok_or_else(|| missing_data("upkeep.forestry".into(), "unknown level"))?;
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(|| missing_data("upkeep.forestry".into(), "unknown method"))?;
        if record.paused {
            continue;
        }
        for tools_good in crate::tools_goods(rules, method) {
            if need.amount == zero {
                break;
            }
            let effective = ExactRatio::new(
                rules.goods[tools_good].category_supplied("tools", 1).into(),
                1000.into(),
            );
            let left = &nominal[need.level][tools_good] - &used[need.level][tools_good];
            let stock_milli = (left * BigInt::from(1000)).to_integer();
            let required_milli = (&need.amount / &effective * BigInt::from(1000))
                .ceil()
                .to_integer();
            let taken = ExactRatio::new(
                stock_milli.min(required_milli).max(BigInt::from(0)),
                1000.into(),
            );
            need.amount = (need.amount.clone() - &taken * &effective).max(zero.clone());
            used[need.level][tools_good] += taken;
        }
    }
    Ok(used)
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
    let ranking =
        crate::fuel::class_ranking(&rules, &prices, "tools", &BTreeMap::new(), false).unwrap();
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
    crate::tests::flatten_pasture(&mut rules);
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let ranking =
        crate::fuel::class_ranking(&rules, &prices, "tools", &BTreeMap::new(), false).unwrap();
    let tool = ranking[0];
    let tool_id = rules.goods[tool].id.clone();

    // Fractional pantry remainders across debit <= pantry, deficit = 1, 1000, 1001, and 1/7 fallback.
    let half = crate::RecipeFraction {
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
        let mut b1 = crate::tests::shipped_production_fixture(&rules)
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
            crate::RecipeFraction {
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
    crate::tests::flatten_pasture(&mut rules);
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let ranking =
        crate::fuel::class_ranking(&rules, &prices, "tools", &BTreeMap::new(), false).unwrap();
    let tool = ranking[0];
    let other = (0..rules.goods.len()).find(|&i| i != tool).unwrap();
    let other_id = rules.goods[other].id.clone();

    // Validation scope & first-error order: malformed fraction on undrawn known good is refused,
    // and reserve error precedes fraction error on the same or earlier good.
    let bad_frac = crate::RecipeFraction {
        numerator: vec![2],
        denominator: vec![4], // unreduced
    };
    let mut b_bad = crate::tests::shipped_production_fixture(&rules)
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
    let mut b_ok = crate::tests::shipped_production_fixture(&rules)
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

#[test]
fn forestry_own_wood_and_factors_after_own_wood_match_oracle() {
    let mut rules = crate::fixtures::shipped();
    let wood = crate::fixtures::good(&rules, "hardwood");
    let brush = crate::fixtures::good(&rules, "brushwood");
    if !rules.goods[wood].tags.iter().any(|tag| tag == "tools") {
        rules.goods[wood].tags.push("tools".into());
    }
    if !rules.goods[brush].tags.iter().any(|tag| tag == "tools") {
        rules.goods[brush].tags.push("tools".into());
    }
    rules.goods[wood].supplies.insert("tools".into(), 1700);
    rules.goods[brush].supplies.insert("tools".into(), 1300);
    let mut place = crate::fixtures::place(&rules, 1);
    let camp = crate::swap_tests::add_building(&rules, &mut place, "lumber_camp", 1);
    let mut def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "lumber_camp")
        .unwrap()
        .clone();
    let method = def
        .methods
        .iter()
        .position(|method| method.id == "woodcutting")
        .unwrap();
    def.methods[method]
        .annual_output
        .insert("brushwood".into(), 3000);
    let building = &mut place.buildings[camp];
    building.method_levels[method] = 1;
    crate::tests::sync_levels(&rules, building);
    let building = building.clone();
    let eligible = crate::tools_goods(&rules, &def.methods[method]);
    assert!(
        eligible.len() >= 2,
        "expected multiple eligible tools goods"
    );
    let first_good = eligible[0];
    let second_good = eligible[1];

    // All-zero nominal output takes the shortcut identically.
    let zero_nominal = vec![vec![q(0, 1); rules.goods.len()]; building.level_records.len()];
    let mut n1 = vec![Need {
        level: 0,
        class: "tools".into(),
        amount: q(1, 2),
    }];
    let mut n2 = n1.clone();
    assert_eq!(
        forestry_own_wood(&rules, &def, &building, &zero_nominal, &mut n1).unwrap(),
        oracle_forestry_own_wood(&rules, &def, &building, &zero_nominal, &mut n2).unwrap()
    );
    assert_eq!(n1[0].amount, n2[0].amount);

    // Multi-good eligible output order, ceiling of physical milli-units, partial exhaustion
    // spilling from first_good into second_good, non-micro fallback, and >u128 fallback.
    let mut nominal = vec![vec![q(0, 1); rules.goods.len()]; building.level_records.len()];
    nominal[0][first_good] = q(3, 2000); // 1.5 milli -> floor 1 milli (partially satisfies need 0)
    nominal[0][second_good] = q(7, 3); // non-milli nominal output (satisfies remainder & later needs)
    let orig = vec![
        Need {
            level: 0,
            class: "tools".into(),
            amount: q(3, 1000), // spans first_good and spills into second_good with ceiling
        },
        Need {
            level: 0,
            class: "tools".into(),
            amount: q(1, 7), // non-micro fallback
        },
        Need {
            level: 0,
            class: "tools".into(),
            amount: ExactRatio::new(BigInt::from(u128::MAX) * 2, BigInt::from(1000)), // >u128 fallback
        },
    ];
    let mut rem1 = orig.clone();
    let mut rem2 = orig.clone();
    let u1 = forestry_own_wood(&rules, &def, &building, &nominal, &mut rem1).unwrap();
    let u2 = oracle_forestry_own_wood(&rules, &def, &building, &nominal, &mut rem2).unwrap();
    assert_eq!(u1, u2);
    for (a, b) in rem1.iter().zip(&rem2) {
        assert_eq!(a.amount, b.amount);
    }

    // factors_after_own_wood parity for both micro and fallback needs.
    let allocs = vec![
        Allocation {
            drawn: vec![q(0, 1); rules.goods.len()],
            opened: vec![0; rules.goods.len()],
            supplied: q(0, 1),
            factor: q(1, 1),
        };
        orig.len()
    ];
    let f_fast =
        factors_after_own_wood(building.level_records.len(), &orig, &rem1, &allocs).unwrap();
    let mut f_ref = vec![q(1, 1); building.level_records.len()];
    for ((n, r), a) in orig.iter().zip(&rem2).zip(&allocs) {
        if n.amount > q(0, 1) {
            let sup = &n.amount - &r.amount + &a.supplied;
            let fac = (sup / &n.amount).max(q(4, 5));
            let fac = ExactRatio::new((fac * BigInt::from(1000)).to_integer(), 1000.into());
            f_ref[n.level] = f_ref[n.level].clone().min(fac);
        }
    }
    assert_eq!(f_fast, f_ref);
}
