//! What the work of the building that is judged may count on from outside: what the other buildings of its place have to spare
//! (CK-776 slice 3), or what the day's market had left for sale (CK-790).

use super::{BuildingState, DataError, Fraction, Rules, WantedBase, missing_data, wants_of_others};
use crate::start_formulas::KEEPS_DAYS;

/// The yearly output of the other buildings that neither the households nor those buildings' own work want, by good. Fresh food
/// is nobody's to spare: it does not keep until the work wants it.
///
/// It rests on the other buildings' forecasts as they stand, which themselves receive nothing to spare.
pub(super) fn to_spare(
    rules: &Rules,
    base: &WantedBase,
    building_index: usize,
) -> Result<Vec<Fraction>, DataError> {
    let mut made = vec![Fraction::default(); rules.goods.len()];
    let others = base
        .levels_by_building
        .iter()
        .zip(&base.joint_by_building)
        .enumerate()
        .filter(|(index, _)| *index != building_index);
    for (_, (by_levels, standing)) in others {
        super::add_quantities(&mut made, by_levels);
        if let Some(standing) = standing {
            super::add_quantities(&mut made, &standing.output);
        }
    }
    let mut spare = wants_of_others(rules, base, building_index).unwanted(rules, &made);
    for (good, spare) in rules.goods.iter().zip(&mut spare) {
        let keeps = crate::spoilage::keep_days(good.spoil_ppm)
            .ok_or_else(|| missing_data(format!("goods.{}.spoil_ppm", good.id), "invalid rate"))?;
        let fresh = good.kcal > 0 && keeps.is_some_and(|days| days < KEEPS_DAYS);
        if fresh && good.category_supplied("fuel", 1) == 0 {
            *spare = Fraction::default();
        }
    }
    Ok(spare)
}

/// Of each good the larger of what is to `spare` and what the building's owners could have bought at that day's noon.
pub(super) fn with_lots(mut spare: Vec<Fraction>, building: &BuildingState) -> Vec<Fraction> {
    for (&good, &units) in &building.recipe_state.look_lots {
        let lot = Fraction::integer(u128::from(units));
        if lot.cmp(&spare[good]).is_gt() {
            spare[good] = lot;
        }
    }
    spare
}
