//! Whole-second routing tests and shared fixtures.

use super::*;
use crate::travel::{EdgeIndex, itinerary_search, itinerary_search_indexed, itinerary_search_to};
use support::edge;

mod bounds;
mod parity;
mod support;
