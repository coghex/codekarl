//! A farm that makes cheese and has no salt (CK-789, CK-790, CK-925).

use crate::fixtures::good;
use crate::{PlaceState, Rules};

pub const SALT: &str = "sea_salt";

pub struct Dairy {
    pub rules: Rules,
    pub place: PlaceState,
    pub farm: usize,
}

/// The price of so many pounds of salt.
pub fn worth(dairy: &Dairy, units: u128) -> u128 {
    units * u128::from(dairy.rules.goods[good(&dairy.rules, SALT)].base_price) * 1000
}
