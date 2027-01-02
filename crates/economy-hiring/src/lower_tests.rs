//! Tests of hiring, moves and deaths over the rules of the modules below.

use std::collections::BTreeMap;

use ck_sim::{Canonical, GameTime, Reader};

use crate::{
    EconomyState, Rules,
    contracts::{ContractBook, Credit},
    fixtures,
    population::{Population, Sex},
};

mod harvest_labour;
mod idle_households;
mod owner_shares;
mod structural_month;
mod workshop_owners;
