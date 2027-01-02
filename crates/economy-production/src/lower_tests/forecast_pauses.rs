//! Values of paused and unpaused levels.

use crate::fixtures::two_producers as fixture;
use crate::forecast::monthly_forecasts::monthly_level_value;
use crate::wage_offers::commit_wage_offers;
use ck_economy::fractions::Fraction;
use ck_economy::{Employment, FarmlandQuality, LandCounts};

#[test]
fn fully_paused_level_prices_its_occupied_ground_without_spare_land() {
    let (rules, mut place) = fixture(100, "oats");
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.prices_milli.fill(1000);
    let building = &mut place.buildings[0];
    building.herds.fill(0);
    building.level_records[0].paused = true;
    building.employment.fill(Employment::default());
    commit_wage_offers(
        &rules,
        &mut place,
        Some(&LandCounts::default()),
        1,
        &FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert!(place.buildings[0].wage_offers["peasant_labour"] > 0);
}

#[test]
fn fishing_offer_uses_unconditional_local_catch_expectations() {
    let (rules, place) = fixture(100, "oats");
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let sea = farm.methods.iter().find(|m| m.id == "sea_fishing").unwrap();
    let prices = vec![1; rules.goods.len()];
    let mut waters = place.waters.clone();
    waters.rough_pm[6] = 100;
    let forecast = monthly_level_value(
        &rules,
        farm,
        &prices,
        sea,
        None,
        7,
        &FarmlandQuality::uniform(1000),
        &waters,
        None,
    )
    .unwrap();
    assert_eq!(forecast, Fraction::ratio(180_777, 25));
    waters.abundance_pm = 1500;
    let abundant = monthly_level_value(
        &rules,
        farm,
        &prices,
        sea,
        None,
        7,
        &FarmlandQuality::uniform(1000),
        &waters,
        None,
    )
    .unwrap();
    assert_eq!(abundant, Fraction::ratio(392_499, 50));
}
