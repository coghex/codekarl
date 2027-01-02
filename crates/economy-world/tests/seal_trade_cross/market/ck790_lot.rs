//! CK-790 at the end of the noon market: what a building that looks today may count on buying.

use ck_economy_market::internal::testing::{NoonGroup, NoonPlace};

use super::ck762_fuel_sale::merchant;
use crate::fixtures::dairy::{SALT, worth};
use crate::fixtures::{CLERGY, PEASANT, good};
use ck_economy_consumption::fixtures::dairy::dairy;
use ck_economy_consumption::fixtures::{spare, want};

#[test]
fn ck790_what_was_sold_is_gone_and_a_visitors_goods_count() {
    let dairy = dairy();
    let salt = good(&dairy.rules, SALT);
    let mut place = dairy.place.clone();
    spare(&dairy.rules, &mut place, CLERGY, SALT, 1);
    want(&dairy.rules, &mut place, CLERGY, "herbs", 300);
    spare(&dairy.rules, &mut place, PEASANT, "herbs", 200);
    let mut group = NoonGroup::of_dairy(&dairy, "cow_cheese", 1, &[place]);
    let money = worth(&dairy, 9600);
    group.leave(&dairy, "cow_cheese", money, 0);
    assert_eq!(group.of_salt(&dairy), 1);
    group.run().unwrap();
    assert_eq!(group.places()[0].buildings[dairy.farm].stock[salt], 1);
    group.leave(&dairy, "cow_cheese", money, 0);
    assert_eq!(group.of_salt(&dairy), 0);

    let mut visit = merchant(&dairy.rules);
    visit.cargo_mut().fill(0);
    visit.cargo_mut()[salt] = 200;
    let day = NoonPlace::new(
        &dairy.rules,
        &dairy.place,
        &dairy.place.prices_milli,
        vec![visit],
    )
    .unwrap();
    let places = vec![dairy.place.clone()];
    let mut group = NoonGroup::new(&dairy.rules, 0, &[0], places, vec![day], vec![vec![false]]);
    group.share_out_again().unwrap();
    group.leave(&dairy, "cow_cheese", money, 0);
    assert_eq!(group.of_salt(&dairy), 200);
}
