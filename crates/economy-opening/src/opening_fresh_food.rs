//! What the homes order of salted meat at the start, beside the fresh food that the buildings are to make (CK-835).

use crate::{DataError, PlaceState, Rules, fractions::Fraction, fresh_food::household_wants};

/// The pounds of salted meat that the homes order for a year beside what the builder expects the buildings to make of fresh food (CK-835).
/// None are ordered where nobody lives.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn opening_salted_orders(rules: &Rules, place: &PlaceState) -> Result<u128, DataError> {
    let Some(salted) = crate::salting::good(rules).filter(|_| !place.pops.is_empty()) else {
        return Ok(0);
    };
    let made = |good: &crate::Good| {
        let of_buildings = place.opening_food.iter();
        let units = of_buildings.filter_map(|(_, foods)| foods.get(&good.id));
        Fraction::integer(units.map(|&units| u128::from(units)).sum())
    };
    let produced = rules.goods.iter().map(made).collect::<Vec<_>>();
    Ok(household_wants(rules, place, &produced, None)?.0[salted])
}
