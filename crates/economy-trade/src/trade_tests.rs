//! CK-431 (trade part B): vehicles and jobs.
//!
//! The cases are the spec's coverage for B (section 12): a build from a given order, the timed build and its ownership; hired hands
//! paid in goods at the start and fed that noon; an animal got by a swap and the order of wants; a given-up job's animal; hands held;
//! two jobs competing for a hand a build frees at noon, and saves. Each runs on the swap tests' fixture place and its rules (cattle the
//! only herd, a standard level of 7 of 10). Nothing sleeps and nothing reads a counter added for it.

use ck_sim::{Canonical, GameTime, Reader};

use super::fixtures::{
    CLERGY, PEASANT, THIRD, add_building, capacity, cattle_farm, good, head, herd_rules,
    leave_nobody, own, place, set_price, settle_the_rest, spare, stock, want,
};
use super::*;

mod ageing_and_delivery;
mod animal_method_jobs;
mod completed_build;
mod crew_attendance;
mod death_plans;
mod disease_disability;
mod disease_imports;
mod disease_onsets;
mod fuel_stacks;
mod group_movement;
mod hiring_transactions;
mod hourly_world;
mod household_movement;
mod job_animals;
mod mixed_jobs;
mod monthly_hiring;
mod movement_recruitment;
mod noon_hiring;
mod orders;
mod own_animals;
mod owners_back;
mod population_accounting;
mod quitter_selection;
mod save_validation;
mod support;
mod teams;
mod vehicle_builds;

use fixtures::expeditions::{
    activate_farm, at, farm_workers, hours, kind, only_workers, state_of, wood,
};
use orders::{saved_trade_state, workers};
use support::demography_fixture_rules;
