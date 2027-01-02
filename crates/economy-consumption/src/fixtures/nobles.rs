//! The start of a fort with a noble house, its demesne, and homes that pay rent.

use crate::rent_collection::collect_monthly_rent;
use crate::{PlaceProductionLedger, PlaceState, Rules, total_stored_goods};
use ck_economy::housing_fill;

/// Run the rent pass on a place once, as the monthly pass does after the housing fill.
pub fn pay_rent(
    rules: &Rules,
    place: &mut PlaceState,
    shelter: u64,
    days: u64,
) -> PlaceProductionLedger {
    let fill = housing_fill(rules, place, shelter).unwrap();
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    ledger.stock_after = total_stored_goods(rules, place).unwrap();
    collect_monthly_rent(rules, place, &fill, days, &mut ledger).unwrap();
    ledger
}
