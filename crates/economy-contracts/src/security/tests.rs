//! Security snapshot, protection, violence and lifecycle tests.

use super::*;

use crate::contracts::{
    ContractBook, ContractKind, Credit, MatchPolicy, Offer, Protection, WorldAssets,
    match_in_world, settle_pending_in_world,
};

use crate::deaths::{DayPlan, Ledger as DeathLedger};

use crate::population::{EmploymentChoice, PersonCell, Population, Sex, Stage};

use crate::{
    EconomyState, NearbyPlace, Rules, place_death_plan, place_hour, place_movement,
    satisfaction_equilibrium,
};

use ck_economy::internal::contract_tests::satisfaction_adjusted;
use ck_sim::exact_ratio::ExactRatio;

use ck_sim::{Canonical, Date, GameTime};

use std::path::Path;

mod lifecycle;
mod modifiers;
mod protection;
mod support;
use support::{
    basic_world, clientship_kind, date, make_contract, set_pop_people, shipped_rules, status_sample,
};
