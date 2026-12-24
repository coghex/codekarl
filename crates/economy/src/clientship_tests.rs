//! Comprehensive unit and integration tests for CK-475 (Irish free and base clientship).

use std::collections::BTreeMap;

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, Date, GameTime, Reader};

use crate::{
    BuildingState, DataError, EconomyState, Employment, NearbyPlace, OpeningContract, PlaceState,
    Rules, ScenarioEconomy, StartLocation,
    clientship::{self, build_render_bundle, hospitality_groups},
    contracts::{
        self, BundleItem, Contract, ContractBook, Credit, Direction, OrderedBundle, Period,
        Resource, Schedule, WorldAssets,
    },
    fixtures,
    population::{Population, Sex, Stage},
    security,
};

mod harvest_labour;
mod hospitality;
mod obligations;
mod opening;
mod opening_fiefs;
mod part_fiefs;
mod support;
mod term_end;

use support::{
    add_base_clientship, add_building, date, good_index, init_disease_and_conditions,
    make_building, set_pop_people, set_security, species_index,
};
