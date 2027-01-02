//! The wood of a workshop that its owners burn.

use ck_economy::Employment;
use ck_economy::contracts::PlaceEstateLocks;
use ck_economy::fixtures::hearths::{homes, stock_of};
use ck_economy_consumption::fixtures::hearths::{fire, heat_rules, hold};
use ck_economy_world::fixtures::good as at;

#[test]
fn a_cold_home_takes_its_workshops_wood_before_the_manure_beside_it() {
    let rules = heat_rules(20);
    let mut place = homes(&rules, 1);
    let shop = ck_economy::craft_workshop(&rules, 1, "wright", 1, Some("gaelic".into())).unwrap();
    place.buildings.push(shop);
    place.pops[0].employment.push(Employment::default());
    place.buildings[0].opening_owner = Some(0);
    let wood = at(&rules, "hardwood");
    let mut view = place.clone();
    let want = ck_economy_production::supply::building_plan(
        &rules,
        &place,
        &mut view,
        0,
        &place.prices_milli,
    )
    .unwrap()
    .unwrap()
    .wants[wood];
    assert!(want > 0);
    // Three loads are part of the month's materials, so only the pass for a cold home reaches them; its near need is one load.
    place.buildings[0].stock[wood] = 3;
    assert_eq!(
        fire(&rules, &mut place, 0, 0, &mut PlaceEstateLocks::default()),
        [1, 0, 0]
    );
    let taken = 3 - place.buildings[0].stock[wood];
    assert_eq!(taken, 1);
    // With manure in the shop, which is nobody's material, the home takes its own limit of twenty and leaves the month alone.
    let mut both = homes(&rules, 1);
    both.buildings.push(place.buildings[0].clone());
    both.pops[0].employment.push(Employment::default());
    hold(&rules, &mut both.buildings[0].stock, [3, 80, 0]);
    fire(&rules, &mut both, 0, 0, &mut PlaceEstateLocks::default());
    assert_eq!(stock_of(&rules, &both.buildings[0].stock), [3, 60, 0]);
}
