//! Work that burns fuel and takes nothing else, as the salt pans by the sea do (CK-697).

use ck_sim::exact_ratio::ExactRatio;

use super::{
    BuildingType, Candidate, DataError, LandCounts, Method, Rules, missing_data, water_access,
};
use crate::{
    RecipeInput, daily_recipe,
    opening_hands::{Crew, FreeHands, LevelHands, working_crew},
    recipe_batch,
    start_levels::{Burnt, MONTH_DAYS},
};

/// Whether each recipe of `method` takes fuel and no other input, and there is no other work in it.
pub(crate) fn burns_only_fuel(method: &Method) -> bool {
    !method.recipes.is_empty()
        && method.resource == "none"
        && method.herding.is_none()
        && method.dug_by_the_day.is_none()
        && crate::to_order::judged(method)
        && method.recipes.iter().all(|recipe| {
            recipe.extra_inputs.is_empty()
                && matches!(&recipe.input, RecipeInput::Class(class) if class == "fuel")
        })
}

/// Whether `building` has a method that burns only fuel and can work on `land`.
pub(crate) fn has_salt_pans(building: &BuildingType, land: &LandCounts) -> bool {
    building
        .methods
        .iter()
        .any(|method| burns_only_fuel(method) && water_access(land, &method.id))
}

/// The least that a level of `building` that burns only fuel takes in a year, with the wood of its containers.
pub(crate) fn cheapest_pan(
    rules: &Rules,
    building: &BuildingType,
    land: &LandCounts,
) -> Result<Option<u128>, DataError> {
    let pans = candidates(rules, building, land, None, u32::MAX)?;
    Ok(pans
        .into_iter()
        .filter_map(|pan| pan.burnt)
        .map(|burnt| burnt.fuel)
        .min())
}

impl super::Placing {
    /// Whether a level that burns only fuel was placed in this `building`.
    pub(crate) fn has_a_pan(&self, building: &BuildingType) -> bool {
        let methods = building.methods.iter().zip(&self.assigned);
        methods
            .filter(|(_, levels)| **levels > 0)
            .any(|(method, _)| burns_only_fuel(method))
    }
}

/// The levels of `building` within `units_left` that burn only fuel, each with what its workers make at full supply in
/// a year and what that burns: those `free` for it, or a full crew where nobody is counted.
pub(super) fn candidates(
    rules: &Rules,
    building: &BuildingType,
    land: &LandCounts,
    free: Option<&FreeHands>,
    units_left: u32,
) -> Result<Vec<Candidate>, DataError> {
    building
        .methods
        .iter()
        .enumerate()
        .filter(|(_, method)| {
            method.size_units <= units_left
                && burns_only_fuel(method)
                && water_access(land, &method.id)
        })
        .filter_map(|(index, method)| {
            let hands = working_crew(&mut free.cloned(), method, None)?;
            Some((index, method, hands))
        })
        .map(|(index, method, hands)| {
            let (output, burnt) = year_of(rules, method, &hands)?;
            Ok(Candidate {
                index,
                terrain: None,
                output,
                removed: Vec::new(),
                accompanies: Vec::new(),
                cut: None,
                burnt: Some(burnt),
                keeps: None,
                crew: Crew {
                    hands: vec![hands],
                    without: Vec::new(),
                },
            })
        })
        .collect()
}

/// What one level makes in a year and what it burns: each month its workers are at the recipe of that season that is
/// worth most for their work, as the replayed year has it.
fn year_of(
    rules: &Rules,
    method: &Method,
    hands: &LevelHands,
) -> Result<(super::LevelOutput, Burnt), DataError> {
    let fail = |problem: &str| missing_data(format!("methods.{}", method.id), problem);
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let order = daily_recipe::recipe_order(rules, &prices, method)?;
    let (boilers, _) = hands.producing(method);
    let mut made = vec![ExactRatio::ZERO; rules.goods.len()];
    let (mut fuel, mut containers) = (ExactRatio::ZERO, ExactRatio::ZERO);
    for (month, days) in MONTH_DAYS.into_iter().enumerate() {
        let in_season = |index: &&usize| {
            method.recipes[**index].season.as_ref().is_none_or(|name| {
                rules
                    .seasons
                    .get(name)
                    .is_some_and(|shares| shares[month] > 0)
            })
        };
        let Some(recipe) = order
            .iter()
            .find(in_season)
            .map(|index| &method.recipes[*index])
        else {
            continue;
        };
        let work = u128::from(boilers) * u128::from(days) * 1000;
        let batches = ExactRatio::from_unsigned(work, recipe.work_milli.into());
        for need in recipe_batch::requirements(rules, method, recipe)? {
            fuel += &batches * &need.per_batch;
        }
        for (id, milli) in &recipe.outputs_milli {
            let good = rules
                .goods
                .iter()
                .position(|good| good.id == *id)
                .ok_or_else(|| fail("a recipe makes an unknown good"))?;
            let units = &batches * ExactRatio::from_unsigned((*milli).into(), 1000);
            if let Some(ratio) = method.containers_per_output.get(id) {
                containers += &units
                    * ExactRatio::from_unsigned(ratio.numerator.into(), ratio.denominator.into());
            }
            made[good] += units;
        }
    }
    let whole = |amount: ExactRatio| {
        u128::try_from(amount.to_integer()).map_err(|_| fail("a year's work overflows"))
    };
    let milli = |amount: ExactRatio| whole((amount * ExactRatio::from(1000_u64)).ceil());
    let mut output = super::LevelOutput::new();
    for (good, units) in made.into_iter().enumerate() {
        let units = whole(units)?;
        if units > 0 {
            output.push((good, units));
        }
    }
    let containers = milli(containers)?;
    // The wood of a container is wood that is not burnt at home: the most fuel that a container's worth of any good gives.
    let as_fuel = rules
        .goods
        .iter()
        .filter(|good| good.category_supplied("container", 1) > 0)
        .map(|good| {
            containers
                .saturating_mul(good.category_supplied("fuel", 1))
                .div_ceil(good.category_supplied("container", 1))
        })
        .max()
        .unwrap_or(0);
    Ok((
        output,
        Burnt {
            fuel: milli(fuel)?.saturating_add(as_fuel),
            containers,
        },
    ))
}
