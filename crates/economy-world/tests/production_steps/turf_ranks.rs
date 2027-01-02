//! The rank of jobs beside the forecast that orders them.

use ck_economy::FarmlandQuality;
use ck_economy::internal::hiring::staffed_production::definition;
use ck_economy_hiring::fixtures::turf_levels::{ranks, two_turf_levels};
use ck_economy_production::internal::forecast::monthly_forecasts::monthly_forecast_values;
use ck_sim::exact_ratio::ExactRatio;

#[test]
fn a_distant_turf_level_without_tools_keeps_its_rank_over_a_poorer_one() {
    // Of 8,000 loads in the month at its place the far level brings home 3,600, and half of that without tools: 1,800. The
    // near one makes 1,600, so 800. With the loss of the full 8,000 the far one would make nothing.
    let (rules, place) = two_turf_levels(450, 3_200);
    let def = definition(&rules, &place.buildings[0]).unwrap();
    let quality = FarmlandQuality::uniform(1000);
    let forecast = monthly_forecast_values(&rules, &place, 0, def, 8, 31, &quality).unwrap();
    let loss = |loads: i128| ExactRatio::from_signed(-loads * 1000, 1);
    assert_eq!(forecast, [loss(1_800), loss(800)]);
    assert_eq!(ranks(&rules, &place, Some(&forecast)), ["far", "near"]);
}
