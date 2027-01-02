//! In the year before the start, too, keeping work makes only what finds room (CK-822).

use super::*;
use crate::daily_recipe::keeping::{keeping_main_good, planned_again};
use crate::fixtures;
use crate::fixtures::evening_keeping::room::{
    CATCH, CURER, FIVE_PLANS, FULL_STORES, add_store, building_leaves, farm as farm_with,
    indoor_rules, rules as oat_rules,
};
use ck_economy_consumption::fixtures::evening_keeping::room::{
    a_little_less_each_time, add_home, curer, full_of_fish, home_leaves, nearly_fed,
};

fn work(rules: &Rules, case: &mut Case, farm: usize, id: &str, thousandths: u64) {
    case.production.work[farm][method(rules, id)] = Ratio::from_unsigned(thousandths.into(), 1000);
}

/// Cures for an evening with this much work and puts what is made in the stores. Returns the pounds made and lost so far, and the salt
/// and fish left.
fn evening(rules: &Rules, case: &mut Case, thousandths: u64) -> [u64; 4] {
    work(rules, case, 0, "fish_curing", thousandths);
    case.day(rules).run(day(), Hour::Evening).unwrap();
    case.commit(rules);
    let [fish, salt, cured] = ["white_fish", "sea_salt", "cured_fish"].map(|id| good(rules, id));
    let stock = &case.place.buildings[0].stock;
    let free = stock_rows(&case.place).unwrap();
    case.protection.free = free;
    [
        case.ledger.gross_recipe[cured],
        case.ledger.overflow_loss[cured],
        stock[salt],
        stock[fish],
    ]
}

#[test]
fn a_curer_stops_where_the_stores_are_full() {
    let rules = oat_rules("oats", 0);
    let mut case = Case::new(&rules, curer(&rules, 4, 0));
    // A batch and a half is a pound and a half, and all of it is worked.
    assert_eq!(evening(&rules, &mut case, 45), [1, 0, 9, 86]);
    let carry = &case.production.carry[0][method(&rules, "fish_curing")];
    assert_eq!(
        carry[good(&rules, "cured_fish")],
        Ratio::from_unsigned(1, 2)
    );
    // Of a day's work only what fills the store, and then nothing.
    assert_eq!(evening(&rules, &mut case, 1000), [4, 0, 9, 80]);
    assert_eq!(evening(&rules, &mut case, 1000), [4, 0, 9, 80]);
}

#[test]
fn the_day_before_the_start_counts_homes_and_barns() {
    let rules = oat_rules("oats", 0);
    let made = |change: &dyn Fn(&mut PlaceState)| {
        let mut place = curer(&rules, 4, 0);
        change(&mut place);
        let [made, lost, _, _] = evening(&rules, &mut Case::new(&rules, place), 1000);
        (made, lost)
    };
    let home = |place: &mut PlaceState| {
        place.pops[0].stock[good(&rules, "wrought_iron")] = 0;
        home_leaves(&rules, place, 0, 5);
    };
    assert_eq!(made(&home), (9, 0));
    for (kind, staffed, room, all) in [
        ("barn", true, 7, 11),
        ("barn", false, 0, 4),
        ("granary", true, 0, 4),
    ] {
        let store = |place: &mut PlaceState| {
            add_store(&rules, place, kind, staffed, room);
        };
        assert_eq!(made(&store), (all, 0), "{kind}");
    }
    for (kind, oats, all) in [
        ("labourer", 5000, 9),
        ("peasant", 0, 9),
        ("peasant", 5000, 4),
    ] {
        let home = |place: &mut PlaceState| {
            add_home(&rules, place, kind, oats, 5);
        };
        assert_eq!(made(&home), (all, 0), "{kind} with {oats} of oats");
    }
}

#[test]
fn a_second_maker_finds_what_the_first_has_booked() {
    let rules = oat_rules("oats", 0);
    let mut place = curer(&rules, 0, 0);
    let second = add_building(&rules, &mut place, "farm", 1);
    fixtures::own(&mut place, second, 0, 1);
    place.buildings[second] = place.buildings[0].clone();
    add_store(&rules, &mut place, "barn", true, 10);
    let mut case = Case::new(&rules, place);
    work(&rules, &mut case, second, "fish_curing", 300);
    // Each would make ten pounds. The second farm opens nothing.
    assert_eq!(evening(&rules, &mut case, 300)[..2], [10, 0]);
    let salt = good(&rules, "sea_salt");
    let salt = [0, second].map(|farm| case.place.buildings[farm].stock[salt]);
    assert_eq!(salt, [7, 10]);
}

#[test]
fn half_of_what_leaves_the_store_counts_for_each_owner() {
    let rules = oat_rules("oats", 0);
    let mut place = curer(&rules, 4, 0);
    let other = add_home(&rules, &mut place, "peasant", 5000, 100);
    fixtures::own(&mut place, 0, other, 1);
    building_leaves(&rules, &mut place, 0, 4);
    let [made, lost, _, _] = evening(&rules, &mut Case::new(&rules, place), 900);
    assert_eq!(made, 17);
    assert!((6..=7).contains(&lost), "{lost}");
}

#[test]
fn an_owner_fed_by_its_share_of_the_lot_takes_no_alms_of_it() {
    let rules = oat_rules("oats", 0);
    let cured = good(&rules, "cured_fish");
    let place = nearly_fed(&rules, |place, home| {
        let receipts = Receipts::new(&rules, place);
        let order = receipts.historical_alms_order(&rules, place).unwrap();
        order.contains(&home)
    });
    let receipts = Receipts::new(&rules, &place);
    for units in 1..=60 {
        let room = receipts
            .room_past_store(&rules, &place, 0, cured, units)
            .unwrap();
        if units == 30 {
            assert_eq!(room, 15);
        }
        let on_the_way =
            receipts
                .clone()
                .route_alone(&rules, &place, 0, Origin::Recipe, (cured, units));
        assert_eq!(units - room, on_the_way.unwrap(), "{units}");
    }
    let [made, lost, _, _] = evening(&rules, &mut Case::new(&rules, place), 900);
    assert_eq!((made, lost), (15, 8));
}

#[test]
fn the_fish_a_curer_opens_leaves_its_room_to_what_is_cured() {
    let rules = indoor_rules();
    for ([fish, salt], [made, fish_left, salt_left]) in FULL_STORES {
        let mut case = Case::new(&rules, full_of_fish(&rules, fish, salt));
        assert_eq!(
            evening(&rules, &mut case, 1000),
            [made, 0, salt_left, fish_left],
            "{fish} fish"
        );
    }
}

#[test]
fn a_batch_is_planned_again_five_times_at_most() {
    let (rules, place) = a_little_less_each_time();
    let before = planned_again();
    let [made, lost, _, fish] = evening(&rules, &mut Case::new(&rules, place), 1000);
    assert_eq!(([made, fish], planned_again() - before), FIVE_PLANS);
    assert_eq!(lost, 0);
}

#[test]
fn fish_opened_before_leaves_no_room() {
    let rules = indoor_rules();
    let cured = good(&rules, "cured_fish");
    let carried = Ratio::from_unsigned(9, 10);
    let mut case = Case::new(&rules, full_of_fish(&rules, 96, 10));
    case.production.carry[0][method(&rules, "fish_curing")][cured] = carried.clone();
    for id in ["white_fish", "sea_salt", "hardwood"] {
        let bucket = case.pantries.free.entry((0, good(&rules, id))).or_default();
        bucket.milli = 999;
    }
    // A tenth of a pound would make the pound whole, out of what is opened already.
    assert_eq!(evening(&rules, &mut case, 3), [0, 0, 10, 96]);
    let carry = &case.production.carry[0][method(&rules, "fish_curing")];
    assert_eq!(carry[cured], carried);
    // Where one fish must be opened, it finds room.
    case.pantries.free.remove(&(0, good(&rules, "white_fish")));
    assert_eq!(evening(&rules, &mut case, 3), [1, 0, 10, 95]);
}

#[test]
fn butter_and_buttermilk_booked_today_take_the_room_of_the_fish() {
    let rules = oat_rules("oats", 0);
    let mut held = CATCH.to_vec();
    held.push(("cow_milk", 100));
    let levels = [("butter_making", 1), CURER[0]];
    let mut place = farm_with(&rules, &levels, 2, &held);
    building_leaves(&rules, &mut place, 0, 4);
    home_leaves(&rules, &mut place, 0, 0);
    let mut case = Case::new(&rules, place);
    work(&rules, &mut case, 0, "butter_making", 80);
    case.day(&rules).run(day(), Hour::Evening).unwrap();
    let butter = good(&rules, "butter");
    assert_eq!(case.receipts.today_made[0][butter], 1);
    let cured = good(&rules, "cured_fish");
    let left = case.receipts.source_room(&rules, &case.place, 0, cured);
    let left = left.unwrap();
    assert!(left < 4, "{left}");
    assert_eq!(evening(&rules, &mut case, 1000)[..2], [left, 0]);
}

#[test]
fn the_reckoned_room_is_what_the_days_route_places() {
    let rules = oat_rules("oats", 0);
    let cured = good(&rules, "cured_fish");
    let mut place = curer(&rules, 0, 3);
    let other = add_home(&rules, &mut place, "peasant", 5000, 4);
    fixtures::own(&mut place, 0, other, 2);
    add_home(&rules, &mut place, "labourer", 5000, 2);
    add_home(&rules, &mut place, "clergy", 0, 1);
    add_store(&rules, &mut place, "barn", true, 5);
    building_leaves(&rules, &mut place, 0, 0);
    let mut some_left = false;
    // Something is booked already.
    let mut booked = Receipts::new(&rules, &place);
    booked
        .route_alone(&rules, &place, 0, Origin::Recipe, (cured, 2))
        .unwrap();
    for units in [1, 2, 5, 9, 14, 20, 40] {
        let room = booked
            .room_past_store(&rules, &place, 0, cured, units)
            .unwrap();
        let mut receipts = booked.clone();
        let lost = receipts.route_alone(&rules, &place, 0, Origin::Recipe, (cured, units));
        assert_eq!(units - room, lost.unwrap(), "{units}");
        some_left |= room < units;
    }
    assert!(some_left);
}

#[test]
fn a_by_product_is_never_the_main_good() {
    let rules = shipped();
    let farm = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    for (id, kept) in [
        ("butter_making", "butter"),
        ("cheese_making", "cow_cheese"),
        ("fish_curing", "cured_fish"),
        ("meat_salting", "salted_meat"),
    ] {
        let recipe = &farm.methods[method(&rules, id)].recipes[0];
        assert_eq!(
            keeping_main_good(&rules, recipe),
            Some((good(&rules, kept), 1000))
        );
    }
}
