//! A camp on the 1st of November (CK-748).

use ck_economy::{FarmlandQuality, PlaceState, Rules};

use crate::switching::monthly_pause::monthly_pause;

/// The home whose people are hired.
pub const HAND: usize = 2;

/// The 1st of November: whether the camp's level is paused after it.
pub fn paused(rules: &Rules, place: &mut PlaceState) -> bool {
    monthly_pause(rules, place, 11, &FarmlandQuality::uniform(1000)).unwrap();
    place.buildings[0].level_records[0].paused
}
