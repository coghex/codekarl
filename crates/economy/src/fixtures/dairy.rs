//! A farm that makes cheese and has no salt (CK-789, CK-790, CK-925).

use crate::{
    PlaceState, Rules,
    fixtures::{
        PEASANT, add_building, capacity, good, level, own, place, rules, set_price, settle_the_rest,
    },
};

pub const SALT: &str = "sea_salt";

pub struct Dairy {
    pub rules: Rules,
    pub place: PlaceState,
    pub farm: usize,
}

/// A place whose peasants own a farm with one cheese level and an empty store. Nobody has anything to sell.
pub fn dairy() -> Dairy {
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
    let level = level(0, u32::try_from(cheese).unwrap(), None, 13);
    building.level_records.push(level);
    Dairy { rules, place, farm }
}

/// The price of so many pounds of salt.
pub fn worth(dairy: &Dairy, units: u128) -> u128 {
    units * u128::from(dairy.rules.goods[good(&dairy.rules, SALT)].base_price) * 1000
}
