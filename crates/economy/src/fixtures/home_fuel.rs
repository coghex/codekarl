//! A place of four homes round a building that makes fuel (CK-757).

use super::shipped;
use crate::Rules;

/// The shipped rules, with 20 thousandths of a load of fuel a person and day and no heating.
pub fn flat_rules() -> Rules {
    let mut rules = shipped();
    for kind in &mut rules.pop_types {
        kind.fuel_need_milli_day = 20;
        kind.fuel_heat_micro_per_degree_day = 0;
    }
    rules
}
