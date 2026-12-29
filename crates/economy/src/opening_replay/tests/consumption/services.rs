//! The light of churches in the year before the start (CK-801).

use super::super::super::consumption::{
    comfort::consume,
    heat_and_clothing::{burn, fuel_ranking},
};
use super::*;

/// This many monks with a monastery that holds this much tallow, on days without cold.
fn church(rules: &Rules, monks: u64, tallow: u64) -> (PlaceState, usize) {
    let mut place = fixture(rules, 1);
    people(&mut place, 0, monks, 0);
    place.pops[0].kind = "clergy".into();
    place.pops[0].stock.fill(0);
    place.dh_months.fill(0);
    let b = owned(rules, &mut place, "monastery", 0);
    place.buildings[b].stock[good(rules, "tallow")] = tallow;
    (place, b)
}

#[test]
fn a_church_lights_its_lamps_from_its_own_store_and_make() {
    let rules = shipped();
    let g = good(&rules, "tallow");
    let (place, b) = church(&rules, 25, 3);
    let mut case = Case::new(&rules, place);
    case.make = made_and_kept(&rules, &case.place, &[(b, g, 3)]);
    for (stock, opened, light) in [(2, 1, 952), (2, 1, 904)] {
        let (mut draw, _) = case.draw(&rules);
        draw.light_services(4).unwrap();
        assert_eq!(draw.place.buildings[b].stock[g], stock);
        assert_eq!(draw.place.buildings[b].recipe_state.church_light, light);
        assert_eq!(draw.ledger.upkeep_opened[g], opened);
        // The pound was not made for others.
        assert_eq!((draw.make.kept[b][g], draw.make.made[b][g]), (2, 2));
    }
    case.finish(&rules);
}

#[test]
fn a_home_takes_the_churchs_month_only_while_it_is_short() {
    let rules = shipped();
    let (g, wood) = (good(&rules, "tallow"), good(&rules, "hardwood"));
    // Wood at home, tallow in the church, and what is left of both after a day's fire.
    for (at_home, tallow, left) in [(0, 2, (0, 0)), (9, 2, (8, 2)), (0, 0, (0, 0))] {
        let (mut place, b) = church(&rules, 25, tallow);
        place.pops[0].stock[wood] = at_home;
        let mut case = Case::new(&rules, place);
        let (mut draw, history) = case.draw(&rules);
        let ranking = fuel_ranking(&rules);
        burn(&mut draw, 0, &mut history.pops[0], 0, 365, &ranking).unwrap();
        let place = &draw.place;
        assert_eq!(
            (place.pops[0].stock[wood], place.buildings[b].stock[g]),
            left
        );
        assert_eq!(draw.ledger.household_opened[g], tallow - left.1);
        case.finish(&rules);
    }
    // 125 monks burn one of light a day. Their near store is thirty.
    for (at_home, left) in [(0, 5), (1, 5), (30, 6)] {
        let (mut place, b) = church(&rules, 125, 6);
        place.pops[0].stock[g] = at_home;
        let mut case = Case::new(&rules, place);
        let (mut draw, history) = case.draw(&rules);
        consume(&mut draw, 0, &mut history.pops[0]).unwrap();
        let expected = if at_home == 0 { left } else { 6 };
        assert_eq!(draw.place.buildings[b].stock[g], expected);
        assert_eq!(draw.ledger.household_opened[g], 1);
        case.finish(&rules);
    }
}

#[test]
fn a_church_keeps_its_month_from_payday_and_from_other_work() {
    let rules = shipped();
    let g = good(&rules, "tallow");
    let (place, b) = church(&rules, 25, 3);
    let stock = stock_rows(&place).unwrap();
    let protection = compute_protection(&rules, &place, &stock, 767, None).unwrap();
    assert_eq!(protection.free[&Holding::Building(b)][g], 1);
    assert_eq!(protection.reserved_light[&b][g], 2);
}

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
    let locks = crate::contracts::PlaceEstateLocks::default();
    let mut play = place.clone();
    crate::church_light::burn(&rules, &mut play, start, &prices, &locks, &mut opened).unwrap();
    assert_eq!(play.buildings[b].recipe_state.church_light, 968);
    assert_eq!((opened[g], play.buildings[b].stock[g]), (1, left - 1));
    // The first of the two years hands on its goods, and none of its opened light.
    let mut begun = structural;
    super::super::super::stage_a::carry_goods(&rules, &place, &mut begun);
    assert_eq!(begun.buildings[b].stock[g], left);
    assert_eq!(begun.buildings[b].recipe_state.church_light, 0);
}
