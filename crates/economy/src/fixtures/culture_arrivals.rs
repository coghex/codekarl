//! Goods that reach a culture (CK-463).

use crate::state_records::culture::{Arrival, ArrivalSource, ArrivalTime, CultureGood};

pub fn good(known: bool, factor_pm: u16) -> CultureGood {
    CultureGood {
        known,
        factor_pm,
        used_year: 0,
        wanted_year: 0,
        arrival: None,
        comparison: None,
        skipped_year: None,
    }
}

pub fn year(year: u16, source: ArrivalSource) -> Arrival {
    Arrival {
        time: ArrivalTime::Year(year),
        source,
    }
}
