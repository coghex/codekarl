//! The fixtures the import cases share: rules and places with the design's isolating conditions, a network of fixed hours, and a
//! hand-made handoff.

pub(crate) use crate::fixtures::imports::Table;
pub(crate) use crate::fixtures::imports::handoff;
pub(crate) use crate::fixtures::imports::ok;
pub(crate) use crate::fixtures::imports::run;
pub(crate) use crate::fixtures::imports::state;
pub(super) use ck_economy_production::fixtures::imported_goods::{
    add_workshop, place, recipe_of, rules,
};

pub(super) use crate::fixtures::good;
