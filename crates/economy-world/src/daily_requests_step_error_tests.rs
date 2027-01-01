//! The order of errors when the production of a place is replayed.

use crate::internal::missing_data;
use crate::step::daily_requests::{OrderedProduction, replay_ordered_production};
use crate::{PlaceProductionLedger, ProductionLedger};

#[test]
fn ck480_processing_replays_a_building_tally_before_a_later_building_error() {
    for threads in [1, 8] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| {
            let later = missing_data("production.building".into(), "later building is invalid");
            let mut earlier = PlaceProductionLedger::new("place", 1, 0);
            earlier.produced[0] = 1;
            let staged = || OrderedProduction::<()> {
                parts: vec![earlier.clone()],
                outcome: Err(later.clone()),
            };
            let mut ledger = ProductionLedger::new(1, 0);
            ledger
                .places
                .push(PlaceProductionLedger::new("place", 1, 0));
            ledger.produced[0] = u64::MAX;
            let error = replay_ordered_production(&mut ledger, 0, staged()).unwrap_err();
            assert_eq!(error.entry, "ledger.production");
            assert_eq!(error.problem, "daily total overflow or dimension mismatch");
            ledger.produced[0] = 0;
            assert_eq!(
                replay_ordered_production(&mut ledger, 0, staged()).unwrap_err(),
                later
            );
        });
    }
}
