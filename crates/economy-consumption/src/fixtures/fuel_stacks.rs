//! Turf and wood stacked at their maker (CK-686).

use crate::{PlaceState, Rules, route_daily_raw};
use ck_economy::fixtures;
use ck_economy::fixtures::fuel_stacks::ledger;

/// Route a day's own output of `units` and return what was lost.
pub fn make(rules: &Rules, place: &mut PlaceState, farm: usize, good: usize, units: u64) -> u64 {
    let mut ledger = ledger(rules, place);
    let mut output = vec![0; rules.goods.len()];
    output[good] = units;
    route_daily_raw(
        rules,
        place,
        farm,
        &output,
        fixtures::noon(768, 8, 1),
        &mut ledger,
    )
    .unwrap();
    assert_eq!(place.counters.current.losses, ledger.lost[good]);
    ledger.lost[good]
}
