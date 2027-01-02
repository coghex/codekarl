//! Hiring, moves between households and places, and the hour's births and deaths, each run alone on the fixture place and its rules.

use std::collections::BTreeMap;

use ck_economy::internal::trade_tests::{ensure_pop, leave_allowance};
use ck_economy::{deaths, place_disease};
use ck_economy_herds_upkeep::building_condition;
use ck_sim::{Canonical, GameTime};

use crate::fixtures::{
    self, CLERGY, PEASANT, THIRD, add_building, demography_fixture_rules, good, herd_rules, place,
};
use crate::*;

use fixtures::expeditions::{at, hours, state_of, workers};

mod animal_method_jobs;
mod death_plans;
mod deliveries;
mod group_movement;
mod hiring_transactions;
mod hourly_world;
mod household_movement;
mod mixed_jobs;
mod monthly_hiring;
mod movement_recruitment;
mod owners_back;
mod quitter_selection;
