//! CK-810: the barn keeps the food its owners count on, and one division of it serves the whole noon.

use super::*;
pub(crate) use crate::fixtures::food_lots::{eel_rules, farm};
use crate::swap::BuildingParts;
use crate::swap_tests::{account, storehouse};
pub(crate) use ck_economy_consumption::fixtures::food_lots::{eaters, lacks, read};

#[test]
fn a_farm_keeps_what_its_owner_counts_on_and_offers_the_rest() {
    let (rules, eels) = eel_rules();
    let mut place = eaters(&rules, eels, 1);
    // Of 1,250 kcal, 50 are open. The two farms hold the 1,200 and 400 more.
    lacks(&rules, &mut place, 0, eels, 1_200);
    let farms = [6, 10].map(|units| farm(&rules, &mut place, &[(0, 1)], eels, units));
    let house = storehouse(&rules, &mut place);
    place.pops[0].stock[eels] = 2;
    account(&mut place, house, 0, eels, 3);

    let food = read(&rules, &place);
    assert_eq!(farms.map(|farm| food.spare(farm, 0, eels)), [1, 3]);
    assert_eq!(food.home(0).unwrap().targets[eels], 0);
    let parts = |place: &PlaceState| {
        BuildingParts::new_with(&rules, place, &place.prices_milli, 0).unwrap()
    };
    let spare = |place: &PlaceState| farms.map(|farm| parts(place).spare[farm][0][eels]);
    assert_eq!(spare(&place), [1, 3]);
    // The five at home and in the account are to spare too.
    let orders = daily_market_orders(&rules, &place).unwrap();
    assert_eq!((orders.buy_units[eels], orders.sell_units[eels]), (0, 9));

    for (farm, units) in farms.into_iter().zip([6, 4]) {
        place.buildings[farm].stock[eels] = units;
    }
    assert_eq!(spare(&place), [0, 0]);
    assert_eq!(read(&rules, &place).home(0).unwrap().targets[eels], 2);
    let orders = daily_market_orders(&rules, &place).unwrap();
    assert_eq!((orders.buy_units[eels], orders.sell_units[eels]), (0, 3));

    farm(&rules, &mut place, &[(0, 1)], eels, 0);
    assert_eq!(spare(&place), [0, 0]);
    assert_eq!(daily_market_orders(&rules, &place).unwrap(), orders);
}
