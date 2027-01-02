//! The age of goods that an estate releases.

use ck_economy::internal::contracts::spoilage::Ages;
use ck_economy::validate_food_state;
use ck_economy_contracts::contracts::EstateHold;
use ck_economy_contracts::internal::testing::release_dead_pop;
use ck_economy_production::internal::spoilage::spoil_place;
use ck_economy_world::fixtures::{account, good, place, rules, storehouse};

#[test]
fn estate_release_takes_personal_spoilage_with_the_goods() {
    let rules = rules();
    let oats = good(&rules, "oats");
    let barley = good(&rules, "barley");
    let oats_key = u32::try_from(oats).unwrap();
    let barley_key = u32::try_from(barley).unwrap();
    let mut place = place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    place.pops[0].stock[oats] = 4;
    place.pops[0].stock[barley] = 6;
    let hold = EstateHold::capture(&place, 0, &[], &std::collections::BTreeMap::new()).unwrap();
    // Four barley lie outside the hold, so their share of the age must stay.
    place.pops[0].stock[barley] = 10;
    let ages = &mut place.pops[0].consumption.stock_spoilage;
    ages.set(oats_key, 800_000);
    ages.set(barley_key, 500_000);
    let (state, book) = release_dead_pop(&rules, place, hold);

    let (mut noon, mut noon_book) = (state.clone(), book);
    spoil_place(&rules, &mut noon.places[0], &mut noon_book).unwrap();
    validate_food_state(&rules, &state).unwrap();
    let [dead, living] = &state.places[0].pops[..] else {
        panic!("two pops expected");
    };
    assert_eq!((dead.stock[oats], dead.stock[barley]), (0, 4));
    assert_eq!(dead.consumption.stock_spoilage.get(oats_key), 0);
    assert_eq!(dead.consumption.stock_spoilage.get(barley_key), 200_000);
    assert_eq!((living.stock[oats], living.stock[barley]), (4, 6));
}

#[test]
fn estate_release_takes_account_spoilage_with_the_goods() {
    let rules = rules();
    let oats = good(&rules, "oats");
    let key = u32::try_from(oats).unwrap();
    let mut place = place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    place.pops[0].stock[oats] = 4;
    place.pops[0].consumption.stock_spoilage.set(key, 800_000);
    let house = storehouse(&rules, &mut place);
    account(&mut place, house, 0, oats, 3);
    let mut ages = Ages::default();
    ages.set(key, 900_000);
    place.buildings[house]
        .recipe_state
        .account_spoilage
        .insert(0, ages);
    let hold = EstateHold::capture(&place, 0, &[0], &std::collections::BTreeMap::new()).unwrap();
    let (state, book) = release_dead_pop(&rules, place, hold);

    let building = &state.places[0].buildings[house];
    assert_eq!(
        building.storehouse_accounts.as_ref().unwrap().pops[0][oats],
        0
    );
    assert_eq!(building.recipe_state.account_spoilage.get(&0), None);
    let (mut noon, mut noon_book) = (state.clone(), book);
    spoil_place(&rules, &mut noon.places[0], &mut noon_book).unwrap();
}
