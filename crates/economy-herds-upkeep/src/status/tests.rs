//! Exact status sampling and herd placement tests.

use super::{Component, Profile, ProfileComponent, Snapshot, place_targets, sample, value};
use super::{herd_plan, sample_place};
use crate::fractions::Fraction as F;
use ck_sim::{Canonical, Reader};
use std::collections::BTreeMap;

mod herds;
mod sampling;

#[test]
fn noble_example_and_one_final_floor() {
    let component = |share, held, full| Component { share, held, full };
    let components = [
        component(400, F::integer(40), F::integer(160)),
        component(300, F::integer(0), F::integer(20)),
        component(200, F::integer(2), F::ratio(5, 2)),
        component(100, F::ratio(1, 2), F::integer(1)),
    ];
    assert_eq!(value(20, &components), Some(310));
    assert_eq!(value(0, &components), Some(0));
    let thirds = vec![component(2, F::integer(1), F::integer(3)); 2];
    assert_eq!(value(1, &thirds), Some(1));
}
