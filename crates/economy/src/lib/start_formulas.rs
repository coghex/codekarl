//! What the start and the running economy both reckon a year by: the calendar, what a level gives, and the food that people can eat of it.
//! It uses no module that places the opening's levels or hires for them (CK-911).

use super::{
    BTreeMap, BuildingType, DataError, LevelRecord, Method, PlaceState, RecipeInput, Rules,
    days_in_month, diet_classes, method_suitability_pm, missing_data, opening_recipes,
    owner_shares_readonly, spoilage,
};
use crate::opening_hands::{LevelHands, crew, weight_byproducts, worked};

#[path = "start_formulas/months_food.rs"]
mod months_food;
pub(crate) use months_food::{Division, Food, FoodYear, Room, YEAR_KCAL, foods};

/// The yearly count of days the opening's needs and orders are worked for.
pub(super) const YEAR_DAYS: u128 = 365;

pub(crate) const FOOD: usize = 0;
pub(crate) const FUEL: usize = 1;

/// The days of each month of the opening's 365-day year.
pub(super) const MONTH_DAYS: [u16; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

/// A food that keeps fewer days than this is fresh.
pub(crate) const KEEPS_DAYS: u16 = 30;

/// One level's yearly output as the start works it out, by good index, in whole units.
pub(super) type LevelOutput = Vec<(usize, u128)>;

/// The fresh goods, by good index, each with the index of its one room, and the diet entry of each room.
type FreshGoods = (Vec<(usize, usize)>, Vec<String>);

/// The part of a year that falls in a month, counted from 0, and the whole it is a part of: by the season of that name, else
/// by the days.
pub(super) fn month_part(rules: &Rules, season: &str, month: usize) -> (u128, u128) {
    match rules.seasons.get(season) {
        Some(shares) => (u128::from(shares[month]), 1000),
        None => (u128::from(MONTH_DAYS[month]), YEAR_DAYS),
    }
}

/// The fresh goods with their rooms, and the diet entry of each room. A good's room is the entry
/// that names it, else the first class entry by id that holds it.
pub(super) fn fresh_goods(rules: &Rules) -> Result<FreshGoods, DataError> {
    let mut entry_of = vec![None::<(bool, String)>; rules.goods.len()];
    for (kind, profile) in &rules.diet_profiles {
        let invalid = || missing_data(format!("diet_profiles.{kind}"), "invalid entry");
        let order = diet_classes::profile_order(rules, profile).ok_or_else(invalid)?;
        let weights = diet_classes::profile_weights(rules, profile).ok_or_else(invalid)?;
        for (entry, weight) in order.into_iter().zip(weights) {
            for good in weight.members {
                let found = (entry.class, entry.id.clone());
                if entry_of[good].as_ref().is_none_or(|held| found < *held) {
                    entry_of[good] = Some(found);
                }
            }
        }
    }
    let mut fresh = Vec::new();
    let mut entries = Vec::<String>::new();
    for (index, (good, entry)) in rules.goods.iter().zip(entry_of).enumerate() {
        let Some((_, entry)) = entry else { continue };
        let keeps = spoilage::keep_days(good.spoil_ppm)
            .ok_or_else(|| missing_data(format!("goods.{}.spoil_ppm", good.id), "invalid rate"))?;
        if good.kcal == 0 || keeps.is_none_or(|days| days >= KEEPS_DAYS) {
            continue;
        }
        let room = entries.iter().position(|held| *held == entry);
        fresh.push((index, room.unwrap_or(entries.len())));
        if room.is_none() {
            entries.push(entry);
        }
    }
    Ok((fresh, entries))
}

/// Whether a herd gives the good: butchering or milking an animal makes it.
pub(super) fn from_herds(rules: &Rules, good: &str) -> bool {
    rules
        .buildings
        .iter()
        .flat_map(|building| &building.methods)
        .flat_map(|method| &method.recipes)
        .any(|recipe| {
            matches!(recipe.input, RecipeInput::Butcher(_) | RecipeInput::Milk(_))
                && recipe.outputs_milli.contains_key(good)
        })
}

/// What a level with `output` provides towards a need.
pub(crate) fn contribution(rules: &Rules, need: usize, output: &LevelOutput) -> u128 {
    output
        .iter()
        .map(|(good_index, units)| {
            let good = &rules.goods[*good_index];
            if need == FOOD {
                units.saturating_mul(u128::from(good.kcal))
            } else {
                good.category_supplied("fuel", *units)
            }
        })
        .fold(0_u128, u128::saturating_add)
}

/// Fuel contributed by the opening's expected annual output.
pub(super) fn fuel_credit(rules: &Rules, output: &LevelOutput) -> u128 {
    contribution(rules, FUEL, output)
}

/// A yearly amount at a level's factor.
pub(super) fn carried(units: u128, factor_pm: u16) -> u128 {
    units.saturating_mul(u128::from(factor_pm)) / 1000
}

pub(super) fn starting_method_output(
    rules: &Rules,
    building: &BuildingType,
    method: &Method,
    good_id: &str,
    base_output: u64,
    terrain: Option<&str>,
    quality_pm: &crate::FarmlandQuality,
) -> Result<u128, DataError> {
    let suitability = method_suitability_pm(rules, building, method, good_id, terrain);
    let mut numerator = u128::from(base_output)
        .checked_mul(u128::from(suitability))
        .ok_or_else(|| {
            missing_data(
                format!("buildings.methods.{}.annual_output.{good_id}", method.id),
                "annual output estimate overflow",
            )
        })?;
    let mut denominator = 1000_u128;
    if method.resource == "usable_land" {
        numerator = numerator
            .checked_mul(u128::from(quality_pm.on(terrain)))
            .ok_or_else(|| {
                missing_data(
                    format!("buildings.methods.{}.annual_output.{good_id}", method.id),
                    "fertility scaled output overflow",
                )
            })?;
        denominator = denominator
            .checked_mul(u128::from(rules.fertility_reference_pm))
            .ok_or_else(|| {
                missing_data(
                    "fertility_reference_pm".to_owned(),
                    "output denominator overflow",
                )
            })?;
    }
    Ok(numerator / denominator)
}

/// Rebuild the final startup supply from the records that survived the food pass and trade.
pub(super) fn opening_output_for_records(
    rules: &Rules,
    building: &BuildingType,
    records: &[LevelRecord],
    culture: Option<&str>,
    calendar: (u16, u8),
    quality_pm: &crate::FarmlandQuality,
) -> Result<BTreeMap<String, u64>, DataError> {
    let levels = (records, None);
    opening_output_of_herds(rules, building, levels, None, culture, calendar, quality_pm)
}

/// As `opening_output_for_records`, with the given `herds`, the heads of each kind of animal, and with the people that each level has,
/// where some are given. With people it has what comes by weight with their harvest, as a level's pick has (CK-815).
pub(super) fn opening_output_of_herds(
    rules: &Rules,
    building: &BuildingType,
    (records, hands): (&[LevelRecord], Option<&[LevelHands]>),
    herds: Option<&[u64]>,
    culture: Option<&str>,
    calendar: (u16, u8),
    quality_pm: &crate::FarmlandQuality,
) -> Result<BTreeMap<String, u64>, DataError> {
    let mut output = BTreeMap::<String, u64>::new();
    for (number, record) in records.iter().enumerate() {
        let method = &building.methods[record.method as usize];
        let level = hands.and_then(|hands| hands.get(number));
        let mut add = |id: &str, amount: u128| {
            let amount = u64::try_from(amount)
                .map_err(|_| missing_data("projection".into(), "annual output overflow"))?;
            let current = output.entry(id.to_owned()).or_default();
            *current = current
                .checked_add(amount)
                .ok_or_else(|| missing_data("projection".into(), "annual output sum overflow"))?;
            Ok::<_, DataError>(())
        };
        let mut harvest = BTreeMap::new();
        for (id, base) in &method.annual_output {
            let amount = starting_method_output(
                rules,
                building,
                method,
                id,
                *base,
                record.ground.as_deref(),
                quality_pm,
            )?;
            let carried = carried(amount, record.ore_factor_pm);
            let amount = level.map_or(carried, |level| worked(carried, level.making(method, id)));
            add(id, amount)?;
            harvest.insert(id.as_str(), amount);
        }
        if level.is_some() {
            let harvest = |id: &str| harvest.get(id).copied().unwrap_or(0);
            for (good, amount) in weight_byproducts(rules, method, harvest) {
                add(&rules.goods[good].id, amount)?;
            }
        }
    }
    if let Some(culture) = culture {
        for (good, amount) in opening_recipes::project_herds(
            rules,
            building,
            (records, hands),
            herds,
            culture,
            calendar,
        )?
        .into_iter()
        .enumerate()
        {
            let amount = u64::try_from(amount.to_integer())
                .map_err(|_| missing_data("projection".into(), "recipe output overflow"))?;
            if amount > 0 {
                let current = output.entry(rules.goods[good].id.clone()).or_default();
                *current = current.checked_add(amount).ok_or_else(|| {
                    missing_data("projection".into(), "recipe output sum overflow")
                })?;
            }
        }
    }
    opening_drink_projection(building, (records, hands), calendar, output)
}

/// Apply the building's own projected ingredients to its placed drink companions exactly once.
fn opening_drink_projection(
    building: &BuildingType,
    (records, hands): (&[LevelRecord], Option<&[LevelHands]>),
    calendar: (u16, u8),
    output: BTreeMap<String, u64>,
) -> Result<BTreeMap<String, u64>, DataError> {
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::BigInt;
    if !["monastery", "nunnery"].contains(&building.id.as_str()) {
        return Ok(output);
    }
    let mut ledger = output
        .into_iter()
        .map(|(id, amount)| (id, ExactRatio::from(amount)))
        .collect::<BTreeMap<_, _>>();
    let mut days = 0_u64;
    for offset in 0..12_u16 {
        let absolute = u16::from(calendar.1 - 1) + offset;
        let year = calendar
            .0
            .checked_add(absolute / 12)
            .ok_or_else(|| missing_data("projection.drinks".into(), "calendar overflow"))?;
        let month = u8::try_from(absolute % 12 + 1).expect("month fits");
        days += u64::from(
            days_in_month(year, month)
                .map_err(|error| missing_data("projection.drinks".into(), &error.to_string()))?,
        );
    }
    for (number, record) in records.iter().enumerate() {
        let method = &building.methods[record.method as usize];
        if !["brewing", "mead_making"].contains(&method.id.as_str()) {
            continue;
        }
        let Some(recipe) = method.recipes.first() else {
            continue;
        };
        let RecipeInput::Good(input) = &recipe.input else {
            continue;
        };
        let level = hands
            .and_then(|hands| hands.get(number).cloned())
            .unwrap_or_else(|| crew(&mut None, method, Some(record)));
        let (makers, _) = level.producing(method);
        if recipe.work_milli == 0 || recipe.input_units == 0 {
            return Err(missing_data(
                "projection.drinks".into(),
                "invalid recipe rate",
            ));
        }
        let available = ledger.get(input).cloned().unwrap_or(ExactRatio::ZERO);
        let input_per_batch = ExactRatio::from(recipe.input_units);
        let capacity = ExactRatio::new(
            BigInt::from(days) * BigInt::from(makers) * BigInt::from(1000),
            BigInt::from(recipe.work_milli),
        );
        let batches = (available / &input_per_batch).min(capacity);
        *ledger
            .entry(input.clone())
            .or_insert_with(|| ExactRatio::ZERO) -= &batches * input_per_batch;
        for (good, amount) in &recipe.outputs_milli {
            *ledger
                .entry(good.clone())
                .or_insert_with(|| ExactRatio::ZERO) +=
                &batches * ExactRatio::from_signed(i128::from(*amount), 1000);
        }
    }
    ledger
        .into_iter()
        .filter_map(|(id, amount)| {
            if amount == ExactRatio::ZERO {
                return None;
            }
            Some(
                u64::try_from(amount.to_integer())
                    .map(|units| (id, units))
                    .map_err(|_| missing_data("projection.drinks".into(), "output overflow")),
            )
        })
        .collect()
}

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

/// Whether a level of `method` makes clothing of goods that lie there.
pub(crate) fn makes_clothing(rules: &Rules, method: &Method) -> bool {
    let clothes = |id: &String| {
        let mut goods = rules.goods.iter();
        goods.any(|good| good.id == *id && good.clothing_person_days > 0)
    };
    !method.recipes.is_empty()
        && method.recipes.iter().all(|recipe| {
            matches!(recipe.input, RecipeInput::Good(_))
                && recipe.extra_inputs.is_empty()
                && recipe.outputs_milli.keys().all(clothes)
        })
}

// Length-prefix each identifier to keep keys independent of list order and unambiguous.
pub(crate) fn herd_draw(seed: u64, keys: &[&str]) -> u64 {
    let mut h = seed ^ 0xcbf2_9ce4_8422_2325;
    for key in keys {
        for byte in (key.len() as u64)
            .to_le_bytes()
            .iter()
            .chain(key.as_bytes())
        {
            h = (h ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    h = h.wrapping_add(0x9e37_79b9_7f4a_7c15);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

/// The owners' shares of the buildings whose make a household is forecast to eat from.
pub(crate) fn food_shares(place: &PlaceState) -> Result<Vec<(usize, Vec<u64>)>, DataError> {
    place
        .buildings
        .iter()
        .enumerate()
        .filter(|(_, building)| {
            matches!(
                building.kind.as_str(),
                "monastery" | "nunnery" | "demesne" | "farm"
            )
        })
        .map(|(index, _)| Ok((index, owner_shares_readonly(place, index)?.0)))
        .collect()
}
