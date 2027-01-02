//! Tests for stock capacity.

use super::*;

#[test]
fn overflow_split_redistributes_full_buildings_in_order() {
    assert_eq!(
        split_with_caps(12, &[1, 1, 1], &[1, 20, 20]).unwrap(),
        vec![1, 6, 5]
    );
    assert_eq!(
        split_with_caps(2, &[1, 1, 1], &[10, 10, 10]).unwrap(),
        vec![1, 1, 0]
    );
    assert_eq!(split_with_caps(12, &[1, 1], &[1, 2]).unwrap(), vec![1, 2]);
}

#[test]
fn largest_remainder_is_deterministic_and_conserves_the_total() {
    assert_eq!(largest_remainder(7, &[1, 1, 1]), Ok(vec![3, 2, 2]));
    assert_eq!(largest_remainder(0, &[1, 2]), Ok(vec![0, 0]));
}
