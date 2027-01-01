//! CK-790 at the end of the noon market: what a building that looks today may count on buying.

use super::ck762_fuel_sale_tests::merchant;
use super::ck789_input_tests::{Dairy, dairy};
use super::*;
use crate::Date;
use crate::budget::HandedOn;
use crate::swap_tests::{add_building, own};

const SALT: &str = "sea_salt";

/// Leaves the farm's payer this much for a food nobody sells, and for the later steps.
fn leave(dairy: &Dairy, group: &mut GroupMarket<'_>, food: &str, redirect: u128, later: u128) {
    let food = good(&dairy.rules, food);
    group.days[0].book.handed_on[PEASANT] = HandedOn {
        redirect: BTreeMap::from([(food, redirect)]),
        later,
    };
}

/// The price of so many pounds of salt.
fn worth(dairy: &Dairy, units: u128) -> u128 {
    units * u128::from(dairy.rules.goods[good(&dairy.rules, SALT)].base_price) * 1000
}

/// The dairy's lot of salt in this noon, with money for `pounds` of it left of the cheese nobody sells.
fn lot(dairy: &Dairy, places: &[PlaceState], pounds: u128) -> u64 {
    let mut group = dairy.noon("cow_cheese", 1, places);
    leave(dairy, &mut group, "cow_cheese", worth(dairy, pounds), 0);
    of_salt(dairy, &group)
}

fn of_salt(dairy: &Dairy, group: &GroupMarket<'_>) -> u64 {
    let lots = group.lots_for(0, dairy.farm).unwrap();
    let salt = good(&dairy.rules, SALT);
    lots.get(&salt).copied().unwrap_or(0)
}

/// Three places in a row, with these pounds of salt for sale: place, seller and pounds.
fn sellers(dairy: &Dairy, list: &[(usize, usize, u64)]) -> Vec<PlaceState> {
    let mut places = vec![dairy.place.clone(); 3];
    for &(at, pop, pounds) in list {
        spare(&dairy.rules, &mut places[at], pop, SALT, pounds);
    }
    places
}

#[test]
fn ck790_a_lot_is_the_smaller_of_the_offer_and_the_money() {
    let dairy = dairy();
    let offer = sellers(&dairy, &[(1, CLERGY, 200)]);
    assert_eq!(lot(&dairy, &offer, 9600), 200);
    assert_eq!(lot(&dairy, &offer, 100), 100);
    assert_eq!(lot(&dairy, &offer, 0), 0);
    assert_eq!(lot(&dairy, &sellers(&dairy, &[]), 9600), 0);
    // Places joined to the farm's count, and no others. What the payer has at home counts too, and nobody buys it.
    assert_eq!(lot(&dairy, &sellers(&dairy, &[(2, CLERGY, 200)]), 9600), 0);
    let at_home = sellers(&dairy, &[(0, PEASANT, 200)]);
    assert_eq!(lot(&dairy, &at_home, 9600), 200);
    assert_eq!(dairy.paid("cow_cheese", &[(0, PEASANT, SALT)]), 0);
}

#[test]
fn ck790_only_money_for_foods_made_with_the_good_and_for_later_steps_counts() {
    let mut dairy = dairy();
    let offer = sellers(&dairy, &[(1, CLERGY, 200)]);
    let with = |dairy: &Dairy, food: &str, redirect: u128, later: u128| {
        let mut group = dairy.noon("cow_cheese", 1, &offer);
        let [redirect, later] = [redirect, later].map(|pounds| worth(dairy, pounds));
        leave(dairy, &mut group, food, redirect, later);
        of_salt(dairy, &group)
    };
    assert_eq!(with(&dairy, "sheep_cheese", 30, 0), 30);
    assert_eq!(with(&dairy, "cow_cheese", 30, 20), 50);
    assert_eq!(with(&dairy, "oats", 30, 20), 20);
    let salt = good(&dairy.rules, SALT);
    let mut kept = |days: u16| {
        let keeps = |rate: &u32| crate::spoilage::keep_days(*rate) == Some(Some(days));
        dairy.rules.goods[salt].spoil_ppm = (1..1_000_000).find(keeps).unwrap();
        with(&dairy, "cow_cheese", 30, 0)
    };
    assert_eq!((kept(365), kept(366)), (0, 30));
}

#[test]
fn ck790_the_farms_own_store_is_no_offer_to_it() {
    let dairy = dairy();
    let salt = good(&dairy.rules, SALT);
    let mut place = dairy.place.clone();
    let wants = crate::fixtures::building_wants(&dairy.rules, &place, dairy.farm).wants;
    place.buildings[dairy.farm].stock[salt] += wants[salt] + 100;
    let of_the_payer = |place: &PlaceState| {
        let group = dairy.noon("cow_cheese", 1, std::slice::from_ref(place));
        let kind = ParticipantKind::Pop(PEASANT);
        let part = group.participants.iter().position(|part| part.kind == kind);
        group.participant_spare(part.unwrap(), salt).unwrap()
    };
    assert_eq!(of_the_payer(&place), 100);
    assert_eq!(lot(&dairy, std::slice::from_ref(&place), 9600), 0);
    // A second farm of the same people, and a neighbour.
    let second = add_building(&dairy.rules, &mut place, "farm", 1);
    own(&mut place, second, PEASANT, 1);
    place.buildings[second].stock[salt] = 100;
    assert_eq!(of_the_payer(&place), 200);
    spare(&dairy.rules, &mut place, CLERGY, SALT, 50);
    assert_eq!(lot(&dairy, &[place], 9600), 150);
}

#[test]
fn ck790_what_was_sold_is_gone_and_a_visitors_goods_count() {
    let dairy = dairy();
    let salt = good(&dairy.rules, SALT);
    let mut place = dairy.place.clone();
    spare(&dairy.rules, &mut place, CLERGY, SALT, 1);
    want(&dairy.rules, &mut place, CLERGY, "herbs", 300);
    spare(&dairy.rules, &mut place, PEASANT, "herbs", 200);
    let mut group = dairy.noon("cow_cheese", 1, &[place]);
    let money = worth(&dairy, 9600);
    leave(&dairy, &mut group, "cow_cheese", money, 0);
    assert_eq!(of_salt(&dairy, &group), 1);
    group.run().unwrap();
    assert_eq!(group.places[0].buildings[dairy.farm].stock[salt], 1);
    leave(&dairy, &mut group, "cow_cheese", money, 0);
    assert_eq!(of_salt(&dairy, &group), 0);

    let mut visit = merchant(&dairy.rules);
    visit.cargo.fill(0);
    visit.cargo[salt] = 200;
    let day = PlaceDay::new_with(
        &dairy.rules,
        &dairy.place,
        &dairy.place.prices_milli,
        vec![visit],
    )
    .unwrap();
    let places = vec![dairy.place.clone()];
    let mut group = GroupMarket::new(&dairy.rules, 0, &[0], places, vec![day], vec![vec![false]]);
    group.share_out_again().unwrap();
    leave(&dairy, &mut group, "cow_cheese", money, 0);
    assert_eq!(of_salt(&dairy, &group), 200);
}

#[test]
fn ck790_lots_are_left_on_the_look_day_alone_and_forgotten_after_it() {
    let dairy = dairy();
    let salt = good(&dairy.rules, SALT);
    let offer = sellers(&dairy, &[(1, CLERGY, 200)]);
    let abbey = |place: &PlaceState| {
        let mut buildings = place.buildings.iter();
        buildings.position(|building| building.kind == "monastery")
    };
    let mut place = dairy.place.clone();
    let monastery =
        abbey(&place).unwrap_or_else(|| add_building(&dairy.rules, &mut place, "monastery", 1));
    let mut looks = 0;
    for month in [1, 5, 11, 12] {
        for day in 1..=30 {
            let date = Date {
                year: 769,
                month,
                day,
                hour: 12,
            };
            assert!(!crate::look_days::looks_today(&dairy.rules, &place, monastery, date).unwrap());
            let due =
                crate::look_days::looks_today(&dairy.rules, &offer[0], dairy.farm, date).unwrap();
            looks += usize::from(due);
            if !due && day > 2 {
                continue;
            }
            let mut group = dairy.noon("cow_cheese", 1, &offer);
            leave(&dairy, &mut group, "cow_cheese", worth(&dairy, 9600), 0);
            group.leave_lots_for_looks(Some(date)).unwrap();
            let place = &mut group.places[0];
            let left = place.buildings[dairy.farm].recipe_state.look_lots.clone();
            let expected = if due {
                BTreeMap::from([(salt, 200)])
            } else {
                BTreeMap::new()
            };
            assert_eq!(left, expected);
            fuel::after_homes::forget(place);
            assert!(
                place.buildings[dairy.farm]
                    .recipe_state
                    .look_lots
                    .is_empty()
            );
        }
    }
    assert!(looks > 0);
}

#[test]
fn ck790_firewood_for_sale_is_a_lot_for_a_farm_of_boilers() {
    let mut dairy = dairy();
    let kind = dairy.rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = kind.unwrap().methods.iter();
    let boiler = methods
        .position(|method| method.id == "bone_boiling")
        .unwrap();
    let farm = &mut dairy.place.buildings[dairy.farm];
    farm.method_levels.fill(0);
    farm.method_levels[boiler] = 1;
    farm.level_records.last_mut().unwrap().method = u32::try_from(boiler).unwrap();
    let mut place = dairy.place.clone();
    // Far more than a year of the seller's own.
    place.pops[CLERGY].stock[good(&dairy.rules, "hardwood")] += 100_000;
    let mut group = dairy.noon("cow_cheese", 1, &[place]);
    leave(&dairy, &mut group, "cow_cheese", 0, u128::from(u64::MAX));
    let lots = group.lots_for(0, dairy.farm).unwrap();
    assert!(lots[&good(&dairy.rules, "hardwood")] > 0);
}
