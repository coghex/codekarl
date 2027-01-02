//! Who takes, keeps and loses the jobs of one building, and what a collapse or a lost level does to them.

use std::{cmp::Ordering, collections::BTreeMap};

use ck_economy::{
    building_condition::{self, StructuralUpkeepOutcome},
    internal::{
        forecast::monthly_forecasts::monthly_forecast_values,
        stock_receipts::{receive_building, receive_storehouse},
        storage_capacity::volume_used,
    },
};
use ck_sim::exact_ratio::ExactRatio;

use crate::fixtures::{
    self, ranked_transfer_fixture, storehouse_after_a_peasant_farm, two_producers as fixture,
};
use crate::{
    forecast::monthly_forecasts::monthly_level_profit, lost_jobs::LostJobs,
    staffed_production::definition,
};
use crate::{job_ranking::*, structural_losses::*, vacated_jobs::*, worker_settlement::*, *};
use fixtures::level_farms::test_offers;

mod boilers;
mod collapse_storage;
mod distant_levels;
mod downsizing;
mod held_levels;
mod herds;
#[path = "building_tests/job_ranking.rs"]
mod job_ranking_tests;
mod level_staffing;
mod mills;
mod mixed_jobs;
mod structural_collapses;
