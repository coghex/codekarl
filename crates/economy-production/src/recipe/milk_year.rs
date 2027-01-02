//! The milk that a building's herds give in a year, for the food that a place is shown to make.

use super::yearly_projection::yearly_recipe_projection_inner;
use super::{
    BigInt, BuildingState, BuildingType, DataError, ExactRatio, RecipeInput, Rules, missing_data,
    settle_all_exact_with_nominal, zero,
};

/// The milk that a settlement makes, in units of each good.
pub struct MilkMade<'a> {
    pub(crate) made: &'a mut [ExactRatio],
    /// Whether the settlement works the milking methods and leaves out all others.
    pub(crate) alone: bool,
}

/// Whether a method milks animals.
pub(crate) fn milks(method: &crate::Method) -> bool {
    method
        .recipes
        .iter()
        .any(|recipe| matches!(recipe.input, RecipeInput::Milk(_)))
}

/// Whether the building's milk depends on nothing but its levels, its herds, its culture and the month: its milking methods do no
/// other work, and they take nothing from the store.
pub(crate) fn milk_stands_alone(definition: &BuildingType, building: &BuildingState) -> bool {
    building
        .level_records
        .iter()
        .filter_map(|record| definition.methods.get(record.method as usize))
        .filter(|method| milks(method))
        .all(|method| {
            method.recipes.iter().all(|recipe| {
                matches!(recipe.input, RecipeInput::Milk(_))
                    && recipe.input_denominator == 1
                    && recipe.extra_inputs.is_empty()
                    && recipe.physical_byproducts.is_empty()
            })
        })
}

/// Annual food value from the building's milking levels at full staffing.
///
/// # Errors
/// Returns an error when saved building or rule dimensions are inconsistent.
pub fn projected_milk_food(
    rules: &Rules,
    building: &BuildingState,
    year: u16,
    month: u8,
) -> Result<u64, DataError> {
    projected_milk_food_with_added(rules, building, year, month).map(|(kcal, _)| kcal)
}

/// Annual milk food value together with cumulative forecast output added to `stock` per good. Where the milk stands alone that
/// output is the milk only.
pub(crate) fn projected_milk_food_with_added(
    rules: &Rules,
    building: &BuildingState,
    year: u16,
    month: u8,
) -> Result<(u64, Vec<u64>), DataError> {
    let rules = crate::to_order::judging(rules);
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data("recipe.projection".into(), "unknown building"))?;
    let mut added = vec![0_u64; rules.goods.len()];
    if !building
        .level_records
        .iter()
        .filter_map(|record| definition.methods.get(record.method as usize))
        .any(milks)
    {
        return Ok((0, added));
    }
    if building.stock.len() != rules.goods.len() {
        return Err(missing_data(
            "recipe.projection".into(),
            "stock dimensions do not match rules",
        ));
    }
    let milk = if milk_stands_alone(definition, building) {
        milk_year(rules, definition, building, year, month, &mut added)?
    } else {
        whole_year(rules, definition, building, year, month, &mut added)?
    };
    Ok((food_of(rules, &milk)?, added))
}

fn food_of(rules: &Rules, milk: &[ExactRatio]) -> Result<u64, DataError> {
    let value = milk
        .iter()
        .zip(&rules.goods)
        .fold(zero(), |sum, (amount, good)| {
            sum + amount * BigInt::from(good.kcal)
        });
    u64::try_from(value.to_integer())
        .map_err(|_| missing_data("recipe.projection".into(), "food overflow"))
}

/// The annual milk food value as the forecast of all the building's work gives it.
#[cfg(test)]
pub(crate) fn milk_food_of_the_whole_year(
    rules: &Rules,
    building: &BuildingState,
    year: u16,
    month: u8,
) -> Result<u64, DataError> {
    let rules = crate::to_order::judging(rules);
    let mut kinds = rules.buildings.iter();
    let definition = kinds.find(|item| item.id == building.kind).unwrap();
    let mut added = vec![0_u64; rules.goods.len()];
    let milk = whole_year(rules, definition, building, year, month, &mut added)?;
    food_of(rules, &milk)
}

fn base_prices(rules: &Rules) -> Vec<u64> {
    rules.goods.iter().map(|good| good.base_price).collect()
}

/// The milk of a year in which the building does all its work.
fn whole_year(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    year: u16,
    month: u8,
    added: &mut [u64],
) -> Result<Vec<ExactRatio>, DataError> {
    let prices = base_prices(rules);
    yearly_recipe_projection_inner(
        rules,
        definition,
        building,
        year,
        month,
        &prices,
        None,
        Some(added),
    )
    .map(|(_, milk)| milk)
}

/// The milk of a year of milking alone, with all levels working and the herds held at today's heads.
fn milk_year(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    mut year: u16,
    mut month: u8,
    added: &mut [u64],
) -> Result<Vec<ExactRatio>, DataError> {
    let prices = base_prices(rules);
    let mut projected = building.clone();
    for record in &mut projected.level_records {
        record.paused = false;
    }
    projected.recipe_state = crate::RecipeState {
        culture: building.recipe_state.culture.clone(),
        ..crate::RecipeState::default()
    };
    let pools = crate::building_job_pools(definition, &projected)?;
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let limits = vec![None; rules.herd_species.len()];
    let mut milk = vec![zero(); rules.goods.len()];
    for step in 0..12 {
        let days = ck_sim::days_in_month(year, month)
            .map_err(|error| missing_data("recipe.forecast".into(), &error.to_string()))?;
        let mut output = vec![0_u64; rules.goods.len()];
        let mut opened = output.clone();
        let mut slaughter = vec![0_u64; rules.herd_species.len()];
        let mut head_months = (0..rules.herd_species.len())
            .map(|index| ExactRatio::from(projected.herds.get(index).copied().unwrap_or(0)))
            .collect::<Vec<_>>();
        settle_all_exact_with_nominal(
            rules,
            definition,
            &mut projected,
            &pools,
            &staffed,
            1,
            u64::from(days),
            1000,
            month,
            &prices,
            &mut output,
            &mut opened,
            &mut slaughter,
            &mut head_months,
            &limits,
            None,
            None,
            Some(MilkMade {
                made: &mut milk,
                alone: true,
            }),
            None,
            None,
            None,
        )?;
        for (index, made) in output.into_iter().enumerate() {
            projected.stock[index] = projected.stock[index]
                .checked_add(made)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "stock overflow"))?;
            added[index] = added[index].saturating_add(made);
        }
        if month == 12 {
            month = 1;
            if step != 11 {
                year = year
                    .checked_add(1)
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "year overflow"))?;
            }
        } else {
            month += 1;
        }
    }
    Ok(milk)
}
