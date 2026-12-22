//! Tests for character floor.

#[test]
fn mixed_recruitment_clips_workers_before_accounting() {
    assert_eq!(super::recruitable(2, 2, 2, 2), 1);
    assert_eq!(super::recruitable(2, 2, 2, 0), 0);
    assert_eq!(super::recruitable(2, 2, 2, 4), 2);
}
