//! CK-498: the lumber camp, woodcutting moved out of the farms.
//!
//! A camp is a building of its own with one method, `woodcutting`, whose fellers are hired by the ordinary hiring and whose owners are
//! the place's pops of the owner type it was placed with. The opening places camps first.

use crate::fixtures::lumber_camps::camp_row;
use crate::fixtures::lumber_camps::forest;
use crate::fixtures::lumber_camps::place;
use crate::fixtures::lumber_camps::shipped;

use super::noble_tests::start;
use super::*;
use crate::fixtures::nobles::{pasture, start_data};
use crate::fixtures::*;

mod camp_opening;
