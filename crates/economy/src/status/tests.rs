//! Exact status sampling and herd placement tests.

use super::{Component, Profile, ProfileComponent, Snapshot, place_targets, sample, value};
use super::{herd_plan, resolve, sample_place};
use crate::fractions::Fraction as F;
use ck_sim::{Canonical, Reader};
use std::collections::BTreeMap;

mod herds;
mod profiles;
mod sampling;
