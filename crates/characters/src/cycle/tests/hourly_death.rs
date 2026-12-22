//! Hourly death hit and cause selection.

use super::super::*;
#[test]
fn hit_and_cause_draws_use_the_combined_chance_and_weighted_shares() {
    let odds = vec![
        ("cold".into(), ExactRatio::from_signed(1, 8)),
        ("age".into(), ExactRatio::from_signed(3, 8)),
    ];
    assert_eq!(hourly_death_cause(&odds, u64::MAX, 0).unwrap(), None);
    assert_eq!(hourly_death_cause(&odds, 0, 0).unwrap(), Some("cold"));
    assert_eq!(hourly_death_cause(&odds, 0, u64::MAX).unwrap(), Some("age"));
    assert!(hourly_death_cause(&[("bad".into(), ExactRatio::from(-1))], 0, 0).is_err());
}

#[test]
fn rounded_up_hit_bound_falls_back_to_exact_chance_at_the_boundary() {
    let denominator = BigInt::from(1_u8) << 66_usize;
    let odds = vec![
        (
            "cold".into(),
            ExactRatio::new(1.into(), denominator.clone()),
        ),
        ("age".into(), ExactRatio::new(1.into(), denominator)),
    ];
    assert_eq!(hourly_death_cause(&odds, 0, 0).unwrap(), Some("cold"));
    assert_eq!(hourly_death_cause(&odds, 1, 0).unwrap(), None);
    assert_eq!(hourly_death_cause(&odds, 2, 0).unwrap(), None);
}
