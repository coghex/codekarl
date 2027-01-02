//! The replayed year sends goods that do not fit by the owner's order (CK-661).

use super::super::consumption::draw::DayDraw;
use super::consumption::no_keeper;
use super::*;
use crate::fixtures::owner_order::{
    account_units, full_pops, owned, owned_house, pop_room, unit_rules,
};

fn commit(rules: &Rules, receipts: Receipts, place: &mut PlaceState) -> MonthMake {
    let mut make = MonthMake::new(rules, place).unwrap();
    receipts.commit(rules, place, &mut make).unwrap();
    make
}

#[test]
fn outputs_of_one_day_share_a_storehouses_room() {
    let rules = unit_rules();
    let oats = good(&rules, "oats");
    let mut place = full_pops(&rules, &["peasant", "peasant", "labourer"]);
    pop_room(&rules, &mut place, 2, 3);
    let first = owned(&rules, &mut place, "farm", 0, 4);
    let second = owned(&rules, &mut place, "farm", 1, 0);
    let house = owned_house(&rules, &mut place, 0, 15);
    let before = place.clone();
    let mut receipts = Receipts::new(&rules, &place);
    let order = |receipts: &Receipts| receipts.historical_alms_order(&rules, &place).unwrap();
    assert_eq!(order(&receipts), [2, 0, 1]);
    // The first farm keeps 4 and its owner's account takes 10.
    assert_eq!(receipts.route(&rules, &place, first, oats, 14).unwrap(), 0);
    // The 10 waiting in the account are more than sixty days of food for the first owner.
    assert_eq!(order(&receipts), [2, 1]);
    // The storehouse has room for 5 of the second farm's 12, the labourer for 3, and 4 are lost.
    assert_eq!(receipts.route(&rules, &place, second, oats, 12).unwrap(), 4);
    // The day's recipes read the place, which has none of it yet.
    assert_eq!(place, before);
    let make = commit(&rules, receipts, &mut place);
    assert_eq!(account_units(&place, house, 0, oats), 10);
    assert_eq!(account_units(&place, house, 1, oats), 5);
    assert_eq!(place.buildings[house].stock[oats], 15);
    assert_eq!(place.pops[2].stock[oats], 3);
    // Only what the farm kept is in what it holds of the month's make. All it made is in the month's made.
    let of = |rows: &[Vec<u64>]| rows.iter().map(|row| row[oats]).collect::<Vec<_>>();
    assert_eq!(of(&make.kept), [4, 0, 0]);
    assert_eq!(of(&make.made), [14, 12, 0]);
    let state = &place.buildings[house].recipe_state;
    assert!(state.account_spoilage.is_empty() && state.communal_spoilage.is_empty());
}

#[test]
fn a_farms_output_fills_its_owners_barn_before_a_voucher() {
    let rules = unit_rules();
    let oats = good(&rules, "oats");
    for (room, stored, voucher) in [(100, 80, 0), (0, 0, 80)] {
        let mut place = full_pops(&rules, &["peasant", "clergy"]);
        let farm = owned(&rules, &mut place, "farm", 0, 0);
        let house = owned_house(&rules, &mut place, 1, 100);
        let barn = owned(&rules, &mut place, "barn", 0, room);
        let mut receipts = Receipts::new(&rules, &place);
        assert_eq!(receipts.route(&rules, &place, farm, oats, 80).unwrap(), 0);
        commit(&rules, receipts, &mut place);
        assert_eq!(place.buildings[barn].stock[oats], stored);
        assert_eq!(account_units(&place, house, 0, oats), voucher);
    }
}

#[test]
fn a_brewer_that_lacks_grain_takes_it_before_the_owners_barn() {
    let rules = unit_rules();
    let barley = good(&rules, "barley");
    let mut place = full_pops(&rules, &["peasant", "peasant"]);
    let source = owned(&rules, &mut place, "farm", 0, 0);
    let brewer = place.buildings.len();
    place
        .buildings
        .push(farm(&rules, &[("brewing", 1)], "pasture"));
    place.buildings[brewer].employment = vec![Employment::default(); 2];
    place.buildings[brewer].heir = Some(1);
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
    }
    let target = crate::building_target_cap(&rules, &place.buildings[brewer], barley).unwrap();
    place.buildings[brewer].stock[barley] = target - 5;
    let barn = owned(&rules, &mut place, "barn", 0, 100);
    let mut receipts = Receipts::new(&rules, &place);
    assert_eq!(
        receipts.route(&rules, &place, source, barley, 20).unwrap(),
        0
    );
    commit(&rules, receipts, &mut place);
    assert_eq!(place.buildings[brewer].stock[barley], target);
    assert_eq!(place.buildings[barn].stock[barley], 15);
}

#[test]
fn ck821_what_a_smithy_only_uses_counts_what_the_day_has_sent_it_already() {
    let rules = unit_rules();
    let [iron, bone, wood] = ["wrought_iron", "bone", "hardwood"].map(|id| good(&rules, id));
    let mut place = full_pops(&rules, &["peasant"]);
    let farm = owned(&rules, &mut place, "farm", 0, 0);
    let smithy = owned(&rules, &mut place, "smithy", 0, 0);
    // Two places have 200 litres beside the room for the tools, and 500 pounds of iron take 100 of them. The handles are cut from the wood
    // outside, so the smithy lacks no bone.
    let building = &mut place.buildings[smithy];
    building.units = 2;
    building.method_levels[0] = 1;
    sync_levels(&rules, building);
    building.stock.fill(0);
    building.stock[iron] = 500;
    building.stock[wood] = 10_000;
    let before = place.clone();
    let mut receipts = Receipts::new(&rules, &place);
    // The first 100 pounds of bone wait for the day's end. They take 60 litres, so 66 pounds more go in.
    assert_eq!(receipts.route(&rules, &place, farm, bone, 100).unwrap(), 0);
    assert_eq!(receipts.route(&rules, &place, farm, bone, 100).unwrap(), 34);
    assert_eq!(place, before);
    commit(&rules, receipts, &mut place);
    assert_eq!(place.buildings[smithy].stock[bone], 166);
    assert_eq!(place.buildings[smithy].stock[iron], 500);
    assert_eq!(place.buildings[farm], before.buildings[farm]);
}

/// The one deposit is as in play: `a_hungry_owner_eats_what_was_laid_into_their_second_account`.
#[test]
fn a_hungry_owner_eats_from_their_second_account() {
    let rules = unit_rules();
    let oats = good(&rules, "oats");
    let mut place = full_pops(&rules, &["peasant", "clergy"]);
    let farm = owned(&rules, &mut place, "farm", 0, 0);
    let other = owned_house(&rules, &mut place, 1, 100);
    let theirs = owned_house(&rules, &mut place, 0, 100);
    let mut receipts = Receipts::new(&rules, &place);
    assert_eq!(receipts.route(&rules, &place, farm, oats, 100).unwrap(), 0);
    let mut make = commit(&rules, receipts, &mut place);
    assert_eq!(account_units(&place, theirs, 0, oats), 100);
    assert_eq!(account_units(&place, other, 0, oats), 0);
    let mut homes = Households::new(&rules, &place).unwrap();
    let mut ledger = PlaceLedger::new(&rules, &place).unwrap();
    let mut draw = DayDraw::new(&rules, &mut place, &mut make, &mut ledger, 768).unwrap();
    homes.meal(&mut draw, (530_000, 6), &mut no_keeper).unwrap();
    let opened = draw.consumed[0][oats];
    assert!(opened > 0);
    assert_eq!(account_units(&place, theirs, 0, oats), 100 - opened);
}
