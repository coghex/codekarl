//! Farms with levels that are alike.

use ck_economy::fixtures::{farm_with, level, two_producers as fixture};
use ck_economy::{EconomyState, PlaceState, Rules};

pub fn repeated_fixture() -> (Rules, PlaceState) {
    let (mut rules, place) = fixture(1200, "oats");
    rules
        .seasons
        .insert("grain".into(), vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000]);
    let mut economy = EconomyState {
        places: vec![place],
        ..Default::default()
    };
    farm_with(
        &rules,
        &mut economy,
        vec![
            level(0, 0, Some("pasture"), 2),
            level(1, 0, Some("pasture"), 2),
            level(2, 0, Some("pasture"), 13),
        ],
    );
    let mut place = economy.places.remove(0);
    place.buildings[0].stock.fill(0);
    place.buildings[0].recipe_state.pantry_milli.clear();
    (rules, place)
}
