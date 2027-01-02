//! CK-789 at the noon market: whose money may pay for a dairy's salt, and who gets it.

use super::*;
pub(super) use crate::fixtures::dairy::{Dairy, SALT};
use crate::market::testing::dairy_noon;
use ck_economy::fixtures::good;
pub(super) use ck_economy_consumption::fixtures::dairy::dairy;
use ck_economy_consumption::fixtures::{spare, want};
const CHEESE: &str = "cow_cheese";

/// How many of ten pounds of salt the money for the food pays for, with these goods for sale: place, seller and good.
pub(super) fn paid(dairy: &Dairy, food: &str, sellers: &[(usize, usize, &str)]) -> u128 {
    let mut places = vec![dairy.place.clone(); 3];
    for &(at, pop, id) in sellers {
        spare(&dairy.rules, &mut places[at], pop, id, 50);
    }
    let group = dairy_noon(dairy, food, 10, &places);
    group.days[0].book.funded.as_ref().unwrap()[PEASANT][1].funded
}

#[test]
fn ck789_the_salt_is_paid_where_it_is_on_offer_and_the_cheese_is_not() {
    let mut dairy = dairy();
    let salt = (1, CLERGY, SALT);
    assert_eq!(paid(&dairy, CHEESE, &[salt]), 10);
    assert_eq!(paid(&dairy, CHEESE, &[]), 0);
    assert_eq!(paid(&dairy, CHEESE, &[(2, CLERGY, SALT)]), 0);
    // One seller of cheese next door ends it, one farther off does not, nor does the household's own.
    assert_eq!(paid(&dairy, CHEESE, &[salt, (1, THIRD, CHEESE)]), 0);
    assert_eq!(paid(&dairy, CHEESE, &[salt, (2, THIRD, CHEESE)]), 10);
    assert_eq!(paid(&dairy, CHEESE, &[salt, (0, PEASANT, CHEESE)]), 10);
    // The plan orders the salt for the cow's milk, so only cow's cheese pays.
    assert_eq!(paid(&dairy, "sheep_cheese", &[salt]), 0);
    // A paused level's salt is ordered too.
    dairy.place.buildings[dairy.farm].level_records[0].paused = true;
    assert_eq!(paid(&dairy, CHEESE, &[salt]), 10);
}

#[test]
fn ck789_only_an_input_that_keeps_a_year_is_paid() {
    let mut dairy = dairy();
    let salt = good(&dairy.rules, SALT);
    let mut paid = |days: u16| {
        let keeps = |rate: &u32| crate::spoilage::keep_days(*rate) == Some(Some(days));
        dairy.rules.goods[salt].spoil_ppm = (1..1_000_000).find(keeps).unwrap();
        paid(&dairy, CHEESE, &[(1, CLERGY, SALT)])
    };
    assert_eq!((paid(365), paid(366)), (0, 10));
}

#[test]
fn ck789_what_is_left_and_who_pays_is_handed_on() {
    let mut dairy = dairy();
    let mut places = vec![dairy.place.clone(); 2];
    spare(&dairy.rules, &mut places[1], CLERGY, SALT, 50);
    let group = dairy_noon(&dairy, CHEESE, 10, &places);
    let book = &group.days[0].book;
    let left = &book.handed_on[PEASANT];
    assert_eq!(left.redirect[&good(&dairy.rules, CHEESE)], 0);
    assert_eq!(left.later, 0);
    let payer = |group: &GroupMarket<'_>| {
        let plan = group.days[0].book.plans[dairy.farm].as_ref();
        plan.map(|(payer, _)| *payer)
    };
    assert_eq!(payer(&group), Some(PEASANT));
    drop(group);
    // A full store orders nothing, and the farm has its payer.
    let wants =
        ck_economy_production::fixtures::building_wants(&dairy.rules, &dairy.place, dairy.farm)
            .wants;
    for (held, want) in dairy.place.buildings[dairy.farm]
        .stock
        .iter_mut()
        .zip(wants)
    {
        *held += want;
    }
    let group = dairy_noon(&dairy, CHEESE, 10, std::slice::from_ref(&dairy.place));
    assert_eq!(payer(&group), Some(PEASANT));
}

#[test]
fn ck789_a_paid_unit_is_a_bid_like_any_other() {
    let dairy = dairy();
    let salt = good(&dairy.rules, SALT);
    // Which of the dairy and the labourers' table gets the one pound for sale. Only the sellers want what both pay with.
    let gets = |dairy_status: u16, table: Option<u16>| {
        let mut place = dairy.place.clone();
        spare(&dairy.rules, &mut place, CLERGY, SALT, 1);
        want(&dairy.rules, &mut place, CLERGY, "herbs", 300);
        place.pops[CLERGY].consumption.status_pm = 0;
        place.pops[PEASANT].consumption.status_pm = dairy_status;
        spare(&dairy.rules, &mut place, PEASANT, "herbs", 200);
        if let Some(status) = table {
            spare(&dairy.rules, &mut place, THIRD, "herbs", 200);
            want(&dairy.rules, &mut place, THIRD, SALT, 1);
            place.pops[THIRD].consumption.status_pm = status;
        }
        let before = place.clone();
        let mut group = dairy_noon(&dairy, CHEESE, 1, &[place]);
        group.run().unwrap();
        let after = &group.places[0];
        (
            after.buildings[dairy.farm].stock[salt] - before.buildings[dairy.farm].stock[salt],
            after.pops[THIRD].stock[salt] - before.pops[THIRD].stock[salt],
        )
    };
    assert_eq!(gets(500, None), (1, 0));
    assert_eq!(gets(900, Some(100)), (1, 0));
    assert_eq!(gets(100, Some(900)), (0, 1));
}
