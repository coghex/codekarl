//! What clients do for their lords: the meals of winter and the work at harvest (CK-475). `ck-economy-contracts` makes and ends the contracts.

use ck_sim::Date;

pub use crate::contract_data::LabourShift;
pub use crate::harvest_labour::is_harvest_labour_month;
use crate::{
    EconomyState, PlaceState, PopState, Rules,
    contracts::{ContractBook, PlaceEstateLocks},
    food_energy,
};

mod hospitality;
pub(crate) use hospitality::feed_hospitality_lord;
pub use hospitality::{hospitality_clients, hospitality_groups, is_hospitality_day};
