//! The winter meals and the harvest work that clients owe (CK-475).

use std::collections::BTreeMap;

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, Date, GameTime, Reader};

use crate::{
    EconomyState, Rules,
    clientship::{self, hospitality_groups},
    contracts::{self, ContractBook, Credit},
    fixtures,
    population::{Population, Sex},
};

mod harvest_labour;
mod hospitality;

use crate::fixtures::clientship_world::{
    add_base_clientship, add_building, date, good_index, init_disease_and_conditions,
    make_building, set_pop_people,
};
