//! Manure in the hearth, the extra fire and the market, in play.

use super::*;
use crate::budget::{self, Destination};
use crate::fixtures::hearths::{MANURE, only_fuels};
use ck_economy::fixtures::good as at;
use ck_economy_consumption::fixtures::hearths::cold_homes;

/// The heat that a household's orders ask for, against the cold and for extra fires, with the value set on each.
fn orders(rules: &Rules, place: &PlaceState) -> [(u128, u128); 2] {
    let rows = budget::orders(rules, place, &place.prices_milli).unwrap();
    [Destination::Fuel, Destination::ComfortFuel].map(|destination| {
        rows[0]
            .iter()
            .filter(|row| row.destination == destination)
            .fold((0, 0), |(units, value), row| {
                (units + row.units, value + row.value)
            })
    })
}

#[test]
fn manure_is_bought_against_the_cold_and_never_for_an_extra_fire() {
    let manure_only = only_fuels(&[MANURE]);
    let place = cold_homes(&manure_only, 1);
    assert_eq!(orders(&manure_only, &place), [(8240, 82_400), (0, 0)]);
    // Wood of dearer heat sets the value of the extra fire alone.
    let mut dear = only_fuels(&[MANURE, "hardwood"]);
    let wood = at(&dear, "hardwood");
    dear.goods[wood].base_price = 20;
    let place = cold_homes(&dear, 1);
    assert_eq!(orders(&dear, &place), [(8240, 82_400), (470, 9_400)]);
    let prices = &place.prices_milli;
    let price =
        |destination| budget::price_fuel_order(&dear, prices, destination, 1000, 100_000).unwrap();
    assert_eq!(price(Destination::Fuel), Some((at(&dear, MANURE), 10)));
    assert_eq!(price(Destination::ComfortFuel), Some((wood, 1)));
}
