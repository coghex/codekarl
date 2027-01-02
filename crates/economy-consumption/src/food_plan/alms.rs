//! Who may take alms where grain must be milled before it is eaten (CK-894).

use crate::DataError;
use crate::PlaceState;
use crate::Rules;
pub(crate) use crate::state_records::food::AlmsDay;
use crate::state_records::food::DAYS;

/// What the food plans of a place tell of the days ahead, where its grain must be milled.
///
/// # Errors
/// Returns an error if a home's food cannot be reckoned.
pub fn alms_day_of(rules: &Rules, place: &PlaceState) -> Result<AlmsDay, DataError> {
    if !crate::food_plan::milling_active(rules) {
        return Ok(AlmsDay::Held);
    }
    let lines = (0..place.pops.len()).map(|pop| {
        let plan = crate::food_plan::home::plan_of(rules, place, pop, None, None)?;
        plan.map(|plan| crate::food_plan::home::line_of(&plan, DAYS))
            .transpose()
    });
    Ok(AlmsDay::Dated(lines.collect::<Result<_, _>>()?))
}
