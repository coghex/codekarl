//! What clients do for their lords: the meals of winter (CK-475). `ck-economy-contracts` makes and ends the contracts.

use ck_sim::Date;

pub use crate::contract_data::LabourShift;
use crate::{
    EconomyState, PlaceState, PopState, Rules,
    contracts::{ContractBook, PlaceEstateLocks},
    food_energy,
};

pub(crate) mod draws;
pub(crate) mod hospitality;
pub use hospitality::{hospitality_clients, hospitality_groups, is_hospitality_day};
