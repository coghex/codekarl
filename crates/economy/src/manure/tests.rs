//! Tests for manure: its rates, gathering, drying, burning and trade (CK-739).

use super::*;
use crate::fixtures::{good as at, place as fixture_place, shipped, world};
use crate::{Date, EconomyState, PlaceState, fuel};
use std::collections::BTreeMap;

mod gathering;
mod hearth;
mod rates;
