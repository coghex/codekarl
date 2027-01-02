//! Who may take alms where grain must be milled before it is eaten (CK-894).

pub use crate::state_records::food::AlmsDay;
use crate::{DataError, PlaceState, Rules, missing_data};

/// The days that a home must be able to eat in full not to need alms.
const DAYS: u64 = 60;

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

/// Whether a home with this much food ready and this daily burn lacks a meal of the coming sixty days.
pub(crate) fn in_need(
    alms: &AlmsDay,
    index: usize,
    food: u128,
    burn: u128,
) -> Result<bool, DataError> {
    let held = food / burn < u128::from(DAYS);
    let AlmsDay::Dated(lines) = alms else {
        return Ok(held);
    };
    let line = lines
        .get(index)
        .ok_or_else(|| missing_data("alms.food".into(), "invalid food ahead"))?;
    Ok(line.map_or(held, |line| food < line))
}
