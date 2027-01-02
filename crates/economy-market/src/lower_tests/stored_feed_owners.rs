//! Whose the opened feed is, what goes first, and what a save may hold (CK-887).

use super::*;
use crate::contracts::PlaceEstateLocks;
use crate::fixtures::open_feed::{all, herd, open, part, place_with};
use crate::fixtures::{add_building, own};
use crate::stored_feed::parts_of;
use ck_economy::fixtures::good;
use ck_economy::internal::market_tests::open_feed_valid_in;
use ck_economy::stored_feed::{Eater, Holder, Home};
use ck_economy_consumption::fixtures::open_feed::serve;
use ck_sim::Canonical;

#[test]
fn ck887_each_owner_opens_only_the_whole_trusses_that_are_its_own() {
    let (rules, mut place) = place_with(&[], &[]);
    own(&mut place, 0, 1, 1);
    let other = add_building(&rules, &mut place, "farm", 1);
    own(&mut place, other, 0, 1);
    let straw = good(&rules, "straw");
    let parts = |place: &PlaceState| {
        [0, 1].map(|pop| open(&rules, &part(place, 0, Holder::Share(pop)), "straw"))
    };
    let sealed = |place: &PlaceState| {
        let farm = &place.buildings[0];
        parts_of(farm, straw, farm.stock[straw].into(), &[1, 1]).unwrap()
    };
    let cow = |building, heads| vec![herd(&rules, building, "cattle", heads, 0)];
    // Both households own the farm with the two trusses. Only the first has another farm, whose cow eats 6.25 kg.
    place.buildings[0].stock[straw] = 2;
    let start = place.clone();
    let used = serve(&rules, &mut place, cow(other, 1), all);
    assert_eq!((used.opened[straw], parts(&place)), (1, [18_750, 0]));
    // Whoever divides the stock again that noon finds the second household's truss, and the first has none any more.
    assert_eq!(sealed(&place), [0, 1]);
    let (prices, locks) = (place.prices_milli.clone(), PlaceEstateLocks::default());
    let food = food_lots::PlaceFood::now(&rules, &place, &prices, None).unwrap();
    let market =
        swap::BuildingParts::whole(&rules, &place, &place, &prices, 0, &locks, food).unwrap();
    assert_eq!([0, 1].map(|pop| market.spare[0][pop][straw]), [0, 1]);
    // The open part is saved, and goes first the next day. Nobody divides it.
    let saved = place.buildings[0].recipe_state.to_bytes().unwrap();
    place.buildings[0].recipe_state = RecipeState::from_bytes(&saved).unwrap();
    assert!(open_feed_valid_in(
        &rules,
        place.pops.len(),
        &place.buildings[0]
    ));
    let used = serve(&rules, &mut place, cow(other, 2), all);
    assert_eq!((used.opened[straw], parts(&place)), (0, [6250, 0]));

    // A single truss goes to the first of equal owners, and the other's animals have none of it.
    let mut one = start.clone();
    one.buildings[0].stock[straw] = 1;
    let lot = vec![Eater {
        home: Home::Lot { job: 0, pop: 1 },
        ..cow(0, 1)[0].clone()
    }];
    let used = serve(&rules, &mut one, lot, all);
    assert_eq!((used.opened[straw], used.meals.len()), (0, 0));

    // The farm's own herd eats first, of as few trusses as it needs. What it leaves open feeds the owner's other herd.
    let mut both = start.clone();
    let eaters = [cow(0, 1), cow(other, 1)].concat();
    let used = serve(&rules, &mut both, eaters, all);
    assert_eq!((used.opened[straw], parts(&both)), (1, [12_500, 0]));
    let mut six = start.clone();
    let used = serve(&rules, &mut six, cow(0, 6), all);
    assert_eq!((used.opened[straw], parts(&six)), (2, [0, 12_500]));
    // If three of six are left by then, they need one truss.
    let mut three = start;
    let used = serve(&rules, &mut three, cow(0, 6), |_| 3);
    assert_eq!((used.opened[straw], parts(&three)), (1, [6250, 0]));
}
