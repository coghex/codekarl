//! Tests for downsizing unprofitable buildings (CK-541 §3).

use super::standing_and_decision::Signs;
use super::valuation::{
    ClassNeed, development, largest_remainder, less_other_use, pick_class_needs, ratio,
    settle_values, spare_units, value_by_good, zero,
};
use super::*;
use ck_sim::{Canonical, Date, Reader};
use support::*;

mod bounds_and_cases;
mod decision_and_order;
mod pooled_and_class_picks;
mod support;
mod valuation_and_look;
