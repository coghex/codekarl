//! Places and rules that the tests of more than one crate share (from `tests.rs`).

use crate::{PlaceProductionLedger, PlaceState, Rules};

pub fn ledger(rules: &Rules, place: &PlaceState) -> PlaceProductionLedger {
    PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len())
}
