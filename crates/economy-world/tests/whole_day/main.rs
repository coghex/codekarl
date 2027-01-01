//! Tests that run whole days through the public interface and the shared fixtures: each topic keeps the name that it has in the tests of
//! `ck-economy`, where the cases that read private parts stay (CK-913).

use std::{collections::BTreeMap, path::Path};

use ck_economy_world::fixtures::*;
use ck_economy_world::*;
use ck_sim::{Canonical, Date};

mod daily_ledger;
mod dairy_spoilage;
mod economy_save;
mod herd_opening;
mod herd_products;
mod herd_seeding;
mod herd_work;
mod level_look;
mod level_paydays;
mod opening_wages;
mod owner_shares;
mod population_state;
mod production_staffing;
mod recipe_credit;
mod seasonal_levels;
mod step_errors;
mod wages;
mod water_and_extraction;
