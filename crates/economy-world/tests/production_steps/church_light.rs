//! Light that the opening year leaves open.

use ck_economy::contracts::PlaceEstateLocks;
use ck_economy_opening_replay::internal::carry_goods;
use ck_economy_opening_replay::replay_place;
use ck_economy_production::internal::replay_testing::church_light::burn;
use ck_economy_world::fixtures::churches::church;
use ck_economy_world::fixtures::replay::{date, land};
use ck_economy_world::fixtures::{good, shipped};

#[test]
fn the_light_that_the_year_leaves_open_burns_on_in_play() {
    let rules = shipped();
    let g = good(&rules, "tallow");
    let (mut place, b) = church(&rules, 25, 500);
    // Wood for the hearth, so that the monks do not burn the church's tallow on it.
    place.pops[0].stock[good(&rules, "hardwood")] = 5_000;
    place.buildings[b].recipe_state.culture = Some("ulaid".into());
    let structural = place.clone();
    let start = date(768, 10, 9, 12);
    let ledger = replay_place(&rules, &mut place, &land(1000), 530_000, start).unwrap();
    let used = [
        &ledger.upkeep_opened,
        &ledger.household_opened,
        &ledger.physical_loss,
    ]
    .map(|row| row[g]);
    assert_eq!(used[0], 22, "{used:?} {}", place.buildings[b].stock[g]);
    // Two lamps on 183 days of 48 and 183 of 72 burn 21,960 of 22 pounds.
    assert_eq!(place.buildings[b].recipe_state.church_light, 40);
    let left = place.buildings[b].stock[g];
    assert!(left > 0);
    // It is the game's from its first day: 40 of the 72 are there, and one pound more is opened.
    let mut opened = vec![0; rules.goods.len()];
    let prices = place.prices_milli.clone();
    let locks = PlaceEstateLocks::default();
    let mut play = place.clone();
    burn(&rules, &mut play, start, &prices, &locks, &mut opened).unwrap();
    assert_eq!(play.buildings[b].recipe_state.church_light, 968);
    assert_eq!((opened[g], play.buildings[b].stock[g]), (1, left - 1));
    // The first of the two years hands on its goods, and none of its opened light.
    let mut begun = structural;
    carry_goods(&rules, &place, &mut begun);
    assert_eq!(begun.buildings[b].stock[g], left);
    assert_eq!(begun.buildings[b].recipe_state.church_light, 0);
}
