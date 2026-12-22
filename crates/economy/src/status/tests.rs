//! Exact status sampling and herd placement tests.

use super::{Component, Profile, ProfileComponent, Snapshot, place_targets, sample, value};
use super::{
    funded_status_rows, herd_plan, herd_plan_with_locks, owner_shares, resolve, sample_place,
};
use crate::switching::Fraction as F;
use ck_sim::{Canonical, Reader};
use std::collections::BTreeMap;

mod herds;
mod profiles;
mod sampling;
