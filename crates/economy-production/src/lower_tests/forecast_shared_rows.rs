//! Rows of monthly output that are made once (CK-620).

use crate::fixtures::mixed_rows::{dense_gross, mixed_fixture, projected};
use crate::fixtures::two_producers as fixture;
use crate::forecast::joint_projection::{look_month_output, raw_gross, sparse_output};
use ck_economy::bigint::Big;
use ck_economy::fractions::Fraction;
use ck_economy::internal::hiring::staffed_production::definition;
use ck_economy::internal::missing_data;
use ck_economy::{FarmlandQuality, level_job_pools, working_method_levels};
use ck_sim::exact_ratio::ExactRatio;

#[test]
fn ck620_exact_raw_rows_preserve_price_indices() {
    let zero = Fraction::integer(0);
    let big = Fraction::new(Big::new(u128::MAX).mul(&Big::new(u128::MAX)), Big::new(3));
    let row = vec![
        zero.clone(),
        big,
        zero.clone(),
        Fraction::ratio(2, 3),
        Fraction::ratio(7, 5),
        zero.clone(),
    ];
    let prices = [99, 11, 88, 7, 0, 3];
    let full = dense_gross(&row, &prices);
    let short = dense_gross(&row, &prices[..3]);
    assert_eq!(
        &full - &short,
        ExactRatio::from_integer(14.into()) / ExactRatio::from_integer(3.into())
    );
    let zeros = vec![zero; row.len()];
    let sparse = sparse_output(row);
    assert_eq!(
        sparse.iter().map(|(good, _)| *good).collect::<Vec<_>>(),
        [1, 3, 4]
    );
    assert_eq!(raw_gross(&sparse, &prices), full);
    assert_eq!(raw_gross(&sparse, &prices[..3]), short);
    assert_eq!(
        raw_gross(&sparse_output(zeros.clone()), &prices),
        ExactRatio::ZERO
    );
    assert_eq!(dense_gross(&zeros, &prices), ExactRatio::ZERO);
    assert_eq!(
        ck_sim::fnv1a(format!("{full:?}\n{short:?}").as_bytes()),
        0xbba4_15aa_e177_bad8
    );

    let (rules, place) = fixture(1200, "oats");
    let def = definition(&rules, &place.buildings[0]).unwrap();
    let pools = level_job_pools(def, &working_method_levels(&place.buildings[0]).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let mut paused = place.buildings[0].level_records[0].clone();
    paused.paused = true;
    let paused = look_month_output(
        &rules,
        &place,
        def,
        &paused,
        &pools,
        &staffed,
        1000,
        12,
        &FarmlandQuality::uniform(1000),
        13,
    )
    .unwrap();
    assert!(paused.iter().all(|amount| amount.numerator.is_zero()));
    assert_eq!(dense_gross(&paused, &place.prices_milli), ExactRatio::ZERO);
    assert_eq!(
        raw_gross(&sparse_output(paused), &place.prices_milli),
        ExactRatio::ZERO
    );
}

#[test]
fn ck620_missing_season_at_zero_count_precedes_later_error() {
    let (mut rules, mut place) = mixed_fixture();
    place.buildings[0].level_records[0].paydays = 0;
    let def = definition(&rules, &place.buildings[0]).unwrap();
    let pools = level_job_pools(def, &working_method_levels(&place.buildings[0]).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let row = look_month_output(
        &rules,
        &place,
        def,
        &place.buildings[0].level_records[0],
        &pools,
        &staffed,
        1000,
        12,
        &FarmlandQuality::uniform(1000),
        1,
    )
    .unwrap();
    assert!(row.iter().all(|amount| amount.numerator.is_zero()));
    let grain = rules.seasons.remove("grain").unwrap();
    // An unknown fixed by-product is evaluated after the ordinary output.
    // Restoring the first failing input exposes that unrelated later error.
    rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods[0]
        .byproducts
        .insert("unknown_ck620_good".into(), 1);
    let error = projected(&rules, &place).err().expect("missing season");
    assert_eq!(
        error,
        missing_data("look.upkeep".into(), "missing output season")
    );
    rules.seasons.insert("grain".into(), grain);
    let later = projected(&rules, &place).err().expect("unknown output");
    assert_eq!(later, missing_data("look.upkeep".into(), "unknown output"));
}
