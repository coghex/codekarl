//! Comprehensive unit and integration tests for CK-475 (Irish free and base clientship).

use std::collections::BTreeMap;

use ck_sim::{Canonical, Date, GameTime};

use crate::{
    BuildingState, EconomyState, Employment, NearbyPlace, OpeningContract, PlaceState, Rules,
    ScenarioEconomy,
    clientship::{self, build_render_bundle},
    contracts::{
        self, BundleItem, Contract, ContractBook, Credit, Direction, OrderedBundle, Period,
        Resource, Schedule, WorldAssets,
    },
    fixtures,
    population::Sex,
};

mod obligations;
mod opening_fiefs;
mod part_fiefs;
mod term_end;

use ck_economy_test_support::clientship_world::{
    add_building, date, good_index, make_building, set_pop_people, set_security, species_index,
};
