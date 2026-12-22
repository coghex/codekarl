//! Shared itinerary edge fixture.

use super::{ExactRatio, ItineraryEdge};

pub(super) fn edge(
    from: u64,
    to: u64,
    id: u64,
    hours: (i64, i64),
    legs: &[u64],
    water: bool,
) -> ItineraryEdge {
    ItineraryEdge {
        from,
        to,
        id,
        hours: ExactRatio::from_signed(i128::from(hours.0), i128::from(hours.1)),
        leg_ids: legs.to_vec(),
        water_step: water,
    }
}
