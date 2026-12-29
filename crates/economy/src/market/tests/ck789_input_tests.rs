//! CK-789 at the noon market: whose money may pay for a dairy's salt, and who gets it.

use super::*;
use crate::budget::{Destination, Want, fund};
use crate::fixtures::{place, rules, set_price, settle_the_rest};
use crate::swap_tests::{add_building, capacity, own};

const SALT: &str = "sea_salt";
const CHEESE: &str = "cow_cheese";

pub(super) struct Dairy {
    pub(super) rules: Rules,
    pub(super) place: PlaceState,
    pub(super) farm: usize,
}

/// A place whose peasants own a farm with one cheese level and an empty store. Nobody has anything to sell.
pub(super) fn dairy() -> Dairy {
    let mut rules = rules();
    let herbs = good(&rules, "herbs");
    rules.goods[herbs].base_price = 1;
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "herbs", 1);
    capacity(&mut rules, &mut place, PEASANT, 1_000_000_000);
    settle_the_rest(&rules, &mut place, &[]);
    let farm = add_building(&rules, &mut place, "farm", 1);
    own(&mut place, farm, PEASANT, 1);
    let mut kinds = rules.buildings.iter();
    let kind = kinds.find(|kind| kind.id == "farm").unwrap();
    let mut methods = kind.methods.iter();
    let cheese = methods.position(|method| method.id == "cheese_making");
    let cheese = cheese.unwrap();
    let building = &mut place.buildings[farm];
    building.units = building.units.max(1);
    building.method_levels[cheese] = 1;
    let level = crate::tests::level(0, u32::try_from(cheese).unwrap(), None, 13);
    building.level_records.push(level);
    Dairy { rules, place, farm }
}

impl Dairy {
    /// The noon of these places in a row, each joined to the next. The peasants of the first have all their money set aside for a
    /// `food`, and their list has `units` of salt for the farm in its step.
    pub(super) fn noon(&self, food: &str, units: u128, places: &[PlaceState]) -> GroupMarket<'_> {
        let day = |place: &PlaceState| {
            PlaceDay::new_with(&self.rules, place, &place.prices_milli, Vec::new()).unwrap()
        };
        let days = places.iter().map(day).collect();
        let near = |a: usize, b: usize| a.abs_diff(b) == 1;
        let row = |a| (0..places.len()).map(|b| near(a, b)).collect();
        let joined = (0..places.len()).map(row).collect();
        let mut group = GroupMarket::new(&self.rules, 0, &[0, 1, 2], places.to_vec(), days, joined);
        let salt = good(&self.rules, SALT);
        let value = units * u128::from(self.rules.goods[salt].base_price) * 1000;
        let input = Destination::BuildingInput {
            building: self.farm,
            good: salt,
        };
        let wish = Destination::Household(good(&self.rules, food));
        let mut rows = [(0, wish), (2, input)].map(|(tier, destination)| Want {
            tier,
            units,
            value,
            funded: 0,
            funded_value: 0,
            destination,
        });
        fund(&mut rows, value).unwrap();
        let book = &mut group.days[0].book;
        book.funded.as_mut().unwrap()[PEASANT] = rows.to_vec();
        book.budgets[PEASANT] = value;
        group.share_out_again().unwrap();
        group
    }

    /// How many of ten pounds of salt the money for the food pays for, with these goods for sale: place, seller and good.
    pub(super) fn paid(&self, food: &str, sellers: &[(usize, usize, &str)]) -> u128 {
        let mut places = vec![self.place.clone(); 3];
        for &(at, pop, id) in sellers {
            spare(&self.rules, &mut places[at], pop, id, 50);
        }
        let group = self.noon(food, 10, &places);
        group.days[0].book.funded.as_ref().unwrap()[PEASANT][1].funded
    }
}

#[test]
fn ck789_the_salt_is_paid_where_it_is_on_offer_and_the_cheese_is_not() {
    let mut dairy = dairy();
    let salt = (1, CLERGY, SALT);
    assert_eq!(dairy.paid(CHEESE, &[salt]), 10);
    assert_eq!(dairy.paid(CHEESE, &[]), 0);
    assert_eq!(dairy.paid(CHEESE, &[(2, CLERGY, SALT)]), 0);
    // One seller of cheese next door ends it, one farther off does not, nor does the household's own.
    assert_eq!(dairy.paid(CHEESE, &[salt, (1, THIRD, CHEESE)]), 0);
    assert_eq!(dairy.paid(CHEESE, &[salt, (2, THIRD, CHEESE)]), 10);
    assert_eq!(dairy.paid(CHEESE, &[salt, (0, PEASANT, CHEESE)]), 10);
    // The plan orders the salt for the cow's milk, so only cow's cheese pays.
    assert_eq!(dairy.paid("sheep_cheese", &[salt]), 0);
    // A paused level's salt is ordered too.
    dairy.place.buildings[dairy.farm].level_records[0].paused = true;
    assert_eq!(dairy.paid(CHEESE, &[salt]), 10);
}

#[test]
fn ck789_only_an_input_that_keeps_a_year_is_paid() {
    let mut dairy = dairy();
    let salt = good(&dairy.rules, SALT);
    let mut paid = |days: u16| {
        let keeps = |rate: &u32| crate::spoilage::keep_days(*rate) == Some(Some(days));
        dairy.rules.goods[salt].spoil_ppm = (1..1_000_000).find(keeps).unwrap();
        dairy.paid(CHEESE, &[(1, CLERGY, SALT)])
    };
    assert_eq!((paid(365), paid(366)), (0, 10));
}

#[test]
fn ck789_what_is_left_and_who_pays_is_handed_on() {
    let mut dairy = dairy();
    let mut places = vec![dairy.place.clone(); 2];
    spare(&dairy.rules, &mut places[1], CLERGY, SALT, 50);
    let group = dairy.noon(CHEESE, 10, &places);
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
    let wants = crate::fixtures::building_wants(&dairy.rules, &dairy.place, dairy.farm).wants;
    for (held, want) in dairy.place.buildings[dairy.farm]
        .stock
        .iter_mut()
        .zip(wants)
    {
        *held += want;
    }
    let group = dairy.noon(CHEESE, 10, std::slice::from_ref(&dairy.place));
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
        let mut group = dairy.noon(CHEESE, 1, &[place]);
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
