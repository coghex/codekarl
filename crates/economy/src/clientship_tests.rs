//! The winter meals that clients owe (CK-475).

use std::collections::BTreeMap;

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, Date, GameTime};

use crate::{
    EconomyState, Rules,
    clientship::{self, hospitality_groups},
    contracts::{self, ContractBook, Credit},
    fixtures,
    population::{Population, Sex},
};

mod hospitality;

use crate::fixtures::clientship_world::{
    add_base_clientship, add_building, date, good_index, make_building, set_pop_people,
};
