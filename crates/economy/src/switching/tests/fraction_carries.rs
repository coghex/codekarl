//! Exact arithmetic and fractional carries across paydays.

use super::*;

#[test]
fn ck499_exact_factor_conversion_preserves_large_rational_values() {
    use ExactRatio;
    use num_bigint::BigInt;
    let denominator = (BigInt::from(1) << 200) + 7;
    let exact = ExactRatio::new(BigInt::from(2), denominator);
    let factor = Fraction::from_nonnegative_rational(&exact).unwrap();
    assert_eq!(
        BigInt::from_bytes_le(num_bigint::Sign::Plus, &factor.numerator.to_le_bytes()),
        exact.numer()
    );
    assert_eq!(
        BigInt::from_bytes_le(num_bigint::Sign::Plus, &factor.denominator.to_le_bytes()),
        exact.denom()
    );
    assert_eq!(factor.to_exact_ratio(), exact);
    assert!(Fraction::from_nonnegative_rational(&ExactRatio::from(-1)).is_none());
}

#[test]
fn fractional_good_inputs_survive_across_paydays() {
    let (mut rules, mut place) = fixture(100, "oats");
    let input = rules
        .goods
        .iter()
        .position(|item| item.id == "oats")
        .unwrap();
    let output_good = rules
        .goods
        .iter()
        .position(|item| item.id == "beef")
        .unwrap();
    let index = rules
        .buildings
        .iter()
        .position(|item| item.id == "farm")
        .unwrap();
    let mut method = rules.buildings[index].methods[0].clone();
    method.id = "fractional_goods".into();
    method.resource = "none".into();
    method.annual_output.clear();
    method.score_share_pm.clear();
    method.producer = Some("peasant_labour".into());
    method.recipes = vec![crate::Recipe {
        input_units: 1,
        input_denominator: 1,
        extra_inputs: Vec::new(),
        physical_byproducts: Vec::new(),
        input: crate::RecipeInput::Good("oats".into()),
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("beef".into(), 1000)]),
        season: None,
    }];
    let method_index = rules.buildings[index].methods.len();
    rules.buildings[index].methods.push(method);
    let def = &rules.buildings[index];
    let building = &mut place.buildings[0];
    building.level_records[0].method = u32::try_from(method_index).unwrap();
    building.level_records[0].ground = None;
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[method_index] = 1;
    building.stock.fill(0);
    building.stock[input] = 1;
    let pools = building_job_pools(def, &building.method_levels).unwrap();
    let staff = vec![ExactRatio::from_signed(1, 3)];
    let mut prices = vec![0; rules.goods.len()];
    prices[output_good] = 1000;
    let mut output = vec![0; rules.goods.len()];
    let mut opened = output.clone();
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut head_months = vec![ExactRatio::ZERO; rules.herd_species.len()];
    let soft = vec![Some(0); rules.herd_species.len()];
    for month in 0..3 {
        crate::recipe::settle_all_exact(
            &rules,
            def,
            building,
            &pools,
            &staff,
            1,
            1,
            1000,
            1,
            &prices,
            &mut output,
            &mut opened,
            &mut slaughter,
            &mut head_months,
            &soft,
            None,
            None,
            None,
        )
        .unwrap();
        if month == 1 {
            let mut bytes = Vec::new();
            building.recipe_state.encode(&mut bytes).unwrap();
            building.recipe_state =
                crate::RecipeState::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
        }
    }
    assert_eq!(
        (opened[input], building.stock[input], output[output_good]),
        (1, 0, 1)
    );
}

#[test]
fn fractional_butcher_days_survive_across_paydays() {
    let (mut rules, mut place) = fixture(100, "oats");
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    let beef = rules
        .goods
        .iter()
        .position(|item| item.id == "beef")
        .unwrap();
    let index = rules
        .buildings
        .iter()
        .position(|item| item.id == "farm")
        .unwrap();
    let method = rules.buildings[index]
        .methods
        .iter()
        .position(|item| item.id == "butchering")
        .unwrap();
    let recipes = &mut rules.buildings[index].methods[method].recipes;
    recipes.retain(
        |item| matches!(&item.input, crate::RecipeInput::Butcher(species) if species == "cattle"),
    );
    let def = &rules.buildings[index];
    let building = &mut place.buildings[0];
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    building.herds.fill(0);
    building.herds[cattle] = 1;
    building.recipe_state.culture = Some("connachta".into());
    let pools = building_job_pools(def, &building.method_levels).unwrap();
    let staff = vec![ExactRatio::from_signed(1, 3)];
    let mut prices = vec![0; rules.goods.len()];
    prices[beef] = 1000;
    let mut output = vec![0; rules.goods.len()];
    let mut opened = output.clone();
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut head_months = vec![ExactRatio::ZERO; rules.herd_species.len()];
    let soft = vec![Some(0); rules.herd_species.len()];
    for month in 0..6 {
        crate::recipe::settle_all_exact(
            &rules,
            def,
            building,
            &pools,
            &staff,
            1,
            1,
            1000,
            1,
            &prices,
            &mut output,
            &mut opened,
            &mut slaughter,
            &mut head_months,
            &soft,
            None,
            None,
            None,
        )
        .unwrap();
        if month == 1 {
            let mut bytes = Vec::new();
            building.recipe_state.encode(&mut bytes).unwrap();
            building.recipe_state =
                crate::RecipeState::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
        }
    }
    assert_eq!(output[beef], 220);
    assert!(building.recipe_state.work_in_hand.is_empty());
}

#[test]
fn ck519_fixed_carry_is_valid_even_with_no_working_places() {
    let (rules, mut place) = fixture(100, "oats");
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let oats = crate::tests::good_at(&rules, "oats");
    let building = &mut place.buildings[0];
    for record in &mut building.level_records {
        record.paused = true;
    }
    building.production_carries[0][oats] = crate::daily_production::TICKS_PER_UNIT - 1;
    crate::check_production_carries(&rules, definition, building, 1000, "fixture").unwrap();
    building.production_carries[0][oats] += 1;
    assert!(
        crate::check_production_carries(&rules, definition, building, 1000, "fixture").is_err()
    );
}

#[test]
fn rational_arithmetic_reduces_and_compares_without_overflow() {
    let half = Fraction::ratio(1, 2);
    let third = Fraction::ratio(1, 3);
    assert_eq!(half.add(&third), Fraction::ratio(5, 6));
    assert_eq!(half.sub(&third), Some(Fraction::ratio(1, 6)));
    assert_eq!(
        SignedFraction::difference(&third, &half).magnitude,
        Fraction::ratio(1, 6)
    );
    let big = Fraction::new(Big::new(u128::MAX).mul(&Big::new(u128::MAX)), Big::new(3));
    assert_eq!(
        big.mul(&Fraction::ratio(3, 1)),
        Fraction::new(Big::new(u128::MAX).mul(&Big::new(u128::MAX)), Big::new(1))
    );
}

#[test]
fn fraction_u128_fast_paths_fallbacks_and_256bit_cmp() {
    let zero = Fraction::integer(0);
    // Valid zero always reduces to 0/1; negative subtraction returns None; empty amount is 1/1.
    assert_eq!(Fraction::ratio(0, 999), zero);
    assert_eq!(Fraction::new(Big::new(0), Big::new(u128::MAX)), zero);
    assert_eq!(zero.sub(&Fraction::ratio(1, 2)), None);
    assert_eq!(Fraction::ratio(1, 3).sub(&Fraction::ratio(1, 2)), None);
    assert_eq!(amount(&[], &[]), Fraction::integer(1));
    assert_eq!(amount(&[0, u128::MAX], &[7, 11]), zero);

    // 256-bit widening comparison near u128::MAX (products exceed 128 bits).
    let a = Fraction::ratio(u128::MAX - 2, u128::MAX - 1);
    let b = Fraction::ratio(u128::MAX - 1, u128::MAX);
    assert_eq!(a.cmp(&b), Ordering::Less);
    assert_eq!(b.cmp(&a), Ordering::Greater);
    assert_eq!(a.cmp(&a), Ordering::Equal);

    // Overflowing add/sub/mul/div fall back to Big and agree with exact arithmetic.
    let p = Fraction::ratio(u128::MAX, 2);
    let q = Fraction::ratio(u128::MAX, 3);
    let sum = p.add(&q);
    assert_eq!(
        sum,
        Fraction::new(Big::new(u128::MAX).mul(&Big::new(5)), Big::new(6))
    );
    assert_eq!(sum.sub(&q), Some(p.clone()));
    assert_eq!(
        p.mul(&q),
        Fraction::new(Big::new(u128::MAX).mul(&Big::new(u128::MAX)), Big::new(6))
    );
    assert_eq!(p.div(&q), Fraction::ratio(3, 2));
    // Overflowing amount falls back cleanly.
    assert_eq!(
        amount(&[u128::MAX, 6], &[3]),
        Fraction::new(Big::new(u128::MAX).mul(&Big::new(2)), Big::new(1))
    );
}

#[test]
#[should_panic(expected = "zero denominator")]
fn fraction_ratio_zero_denominator_still_panics() {
    let _ = Fraction::ratio(0, 0);
}

#[test]
#[should_panic(expected = "zero denominator")]
fn fraction_div_zero_by_zero_still_panics() {
    let z = Fraction::integer(0);
    let _ = z.div(&z);
}

#[test]
#[should_panic(expected = "zero denominator")]
fn amount_zero_num_with_zero_den_still_panics() {
    let _ = amount(&[0], &[0]);
}
