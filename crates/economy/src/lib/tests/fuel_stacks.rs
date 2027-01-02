//! CK-686: wood and turf that nobody has room for stay stacked at their maker.

use super::*;
use crate::fixtures::good;

#[test]
fn a_stacks_rate_is_at_least_the_ordinary_one() {
    let mut rules = fixtures::shipped();
    let rate = |id| rules.goods[good(&rules, id)].stack_spoil_ppm;
    assert_eq!((rate("hardwood"), rate("peat")), (Some(1100), Some(1900)));
    assert_eq!(
        rules
            .goods
            .iter()
            .filter(|g| g.stack_spoil_ppm.is_some())
            .count(),
        2
    );
    let peat = good(&rules, "peat");
    for (wrong, right) in [(54, 55), (1_000_001, 1_000_000)] {
        rules.goods[peat].stack_spoil_ppm = Some(wrong);
        assert!(rules.validate("fixture").is_err());
        rules.goods[peat].stack_spoil_ppm = Some(right);
        rules.validate("fixture").unwrap();
    }
}
