//! Levels on free ground, and what distance costs them (CK-740).

use crate::fixtures::camps::{camp, camp_without_tools};
use crate::forecast::monthly_forecasts::monthly_forecast_values;
use crate::wage_offers::{commit_wage_offers, commit_wage_offers_for_days};
use ck_economy::FarmlandQuality;
use ck_economy::internal::hiring::staffed_production::definition;
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

const HAND: usize = 2;

#[test]
fn the_offer_does_not_read_the_distance() {
    let offers = |factor| {
        let (rules, mut place) = camp(HAND, factor);
        let quality = FarmlandQuality::uniform(1000);
        commit_wage_offers(&rules, &mut place, None, 11, &quality).unwrap();
        place.buildings[0].wage_offers.clone()
    };
    // Two fifths of the month at the place itself, for each of the ten.
    assert_eq!(offers(1000), BTreeMap::from([("fellers".into(), 40)]));
    assert_eq!(offers(500), offers(1000));
}

#[test]
fn the_offer_of_a_camp_without_tools_keeps_the_full_loss() {
    let quality = FarmlandQuality::uniform(1000);
    let payday = |factor, stands_paused| {
        let (rules, mut place) = camp_without_tools(HAND, factor);
        place.buildings[0].level_records[0].paused = stands_paused;
        let forecasts =
            commit_wage_offers_for_days(&rules, &mut place, None, 11, 30, &quality).unwrap();
        let def = definition(&rules, &place.buildings[0]).unwrap();
        // The pause decision reads the same from payday as when it reckons for itself.
        let own = monthly_forecast_values(&rules, &place, 0, def, 11, 30, &quality).unwrap();
        assert_eq!(forecasts[0], own);
        (place.buildings[0].wage_offers["fellers"], forecasts)
    };
    let half = |part: i128| vec![vec![ExactRatio::from_signed(-part, 1)]];
    for stands_paused in [false, true] {
        assert_eq!(payday(1000, stands_paused), (20, half(500)));
        assert_eq!(payday(400, stands_paused), (20, half(200)));
    }
}
