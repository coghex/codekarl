//! In-hand carcass rounding, spoilage, and daily slaughter allocation.

use super::{
    DataError, Fraction, Ordering, Rules, attribute_outputs, missing_data, recipe_order,
    saved_quantity, split_saved,
};

/// Spend today's work on an already committed carcass, yielding exact nominal
/// milliunits and preserving its remaining work and output for the next day.
/// Invalid state or capacity leaves the carcass unchanged.
#[must_use]
pub fn spend_in_hand(
    work: &mut crate::WorkInHand,
    available_days: &Fraction,
) -> Option<(Fraction, std::collections::BTreeMap<String, Fraction>)> {
    let remaining = saved_quantity(work.work_milli, work.work_fraction.as_ref())?;
    if remaining == Fraction::integer(0) {
        return None;
    }
    let spent = remaining.min(&available_days.mul(&Fraction::integer(1000)));
    if spent == Fraction::integer(0) {
        return Some((Fraction::integer(0), std::collections::BTreeMap::new()));
    }
    let mut next = work.clone();
    let ids = work
        .outputs_milli
        .keys()
        .chain(work.output_fractions.keys())
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    let mut made = std::collections::BTreeMap::new();
    for id in ids {
        let value = saved_quantity(
            work.outputs_milli.get(&id).copied().unwrap_or(0),
            work.output_fractions.get(&id),
        )?;
        let produced = value.mul(&spent).div(&remaining);
        let rest = value.sub(&produced)?;
        let (whole, fraction) = split_saved(&rest)?;
        if whole == 0 {
            next.outputs_milli.remove(&id);
        } else {
            next.outputs_milli.insert(id.clone(), whole);
        }
        if let Some(fraction) = fraction {
            next.output_fractions.insert(id.clone(), fraction);
        } else {
            next.output_fractions.remove(&id);
        }
        made.insert(id, produced);
    }
    let (whole, fraction) = split_saved(&remaining.sub(&spent)?)?;
    next.work_milli = whole;
    next.work_fraction = fraction;
    *work = next;
    Some((spent.div(&Fraction::integer(1000)), made))
}

/// Add to a new carcass the wool its animal takes from the flock (CK-724): what the building's shearing recipe for the animal gives
/// for a full year's fleece, times the fleece taken. Without a fleece or such a recipe nothing is added.
///
/// # Errors
/// Returns an error for an invalid saved quantity.
pub(crate) fn add_fleece(
    definition: &crate::BuildingType,
    work: &mut crate::WorkInHand,
    taken: u64,
) -> Result<(), DataError> {
    if taken == 0 {
        return Ok(());
    }
    let shearing = definition
        .methods
        .iter()
        .flat_map(|method| &method.recipes)
        .find(|recipe| {
            matches!(&recipe.input, crate::RecipeInput::Shear(animal) if *animal == work.species)
        });
    let Some(shearing) = shearing else {
        return Ok(());
    };
    let fail = || missing_data("production.slaughter".into(), "invalid carcass fleece");
    for (id, amount) in &shearing.outputs_milli {
        let held = saved_quantity(
            work.outputs_milli.get(id).copied().unwrap_or(0),
            work.output_fractions.get(id),
        )
        .ok_or_else(fail)?;
        let wool = Fraction::ratio(u128::from(*amount) * u128::from(taken), 12_000);
        let (whole, fraction) = split_saved(&held.add(&wool)).ok_or_else(fail)?;
        if whole > 0 {
            work.outputs_milli.insert(id.clone(), whole);
        }
        if let Some(fraction) = fraction {
            work.output_fractions.insert(id.clone(), fraction);
        } else {
            work.output_fractions.remove(id);
        }
    }
    Ok(())
}

/// Commit one eligible live head to a butcher method's in-hand carcass.
/// A zero-work day must not call this: callers commit only with work available.
/// Returns false when the herd, culture, season or per-head economics forbid it.
///
/// # Errors
/// Returns an error for invalid saved state, definitions or estate holds.
#[expect(
    clippy::too_many_arguments,
    reason = "A commitment uses the day's price, herd limit, date and estate snapshot."
)]
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
#[expect(
    clippy::collapsible_if,
    reason = "The optional season and its data check are kept together."
)]
pub fn commit_carcass(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &mut crate::BuildingState,
    building_index: usize,
    method_index: usize,
    recipe_index: usize,
    soft_limits: &[Option<u64>],
    locks: &crate::contracts::PlaceEstateLocks,
    prices: &[u64],
    month: u8,
) -> Result<bool, DataError> {
    let fail = || missing_data("production.slaughter".into(), "invalid carcass commitment");
    if prices.len() != rules.goods.len()
        || soft_limits.len() != rules.herd_species.len()
        || !(1..=12).contains(&month)
    {
        return Err(fail());
    }
    let method = definition.methods.get(method_index).ok_or_else(fail)?;
    let recipe = method.recipes.get(recipe_index).ok_or_else(fail)?;
    let crate::RecipeInput::Butcher(animal) = &recipe.input else {
        return Err(fail());
    };
    if recipe.work_milli == 0
        || recipe.input_units != 1
        || recipe.input_denominator != 1
        || building.recipe_state.work_in_hand.contains_key(&method.id)
    {
        return Err(fail());
    }
    if !building
        .recipe_state
        .culture
        .as_deref()
        .is_some_and(|culture| rules.peoples.eats(culture, animal))
    {
        return Ok(false);
    }
    if let Some(season) = &recipe.season {
        if *rules
            .seasons
            .get(season)
            .and_then(|months| months.get(usize::from(month - 1)))
            .ok_or_else(fail)?
            == 0
        {
            return Ok(false);
        }
    }
    let species = rules
        .herd_species
        .iter()
        .position(|species| &species.animal == animal)
        .ok_or_else(fail)?;
    let heads = building.herds.get(species).copied().unwrap_or(0);
    let unlocked = locks
        .building_available(
            building_index,
            crate::contracts::Resource::Herd(u32::try_from(species).map_err(|_| fail())?),
            heads,
        )
        .ok_or_else(fail)?;
    if unlocked == 0
        || heads <= crate::herd_standard_level(rules, soft_limits[species].unwrap_or(0))
    {
        return Ok(false);
    }
    let animal_good = rules
        .goods
        .iter()
        .position(|good| good.id == *animal)
        .ok_or_else(fail)?;
    let mut value = crate::bigint::Big::default();
    for (id, amount) in &recipe.outputs_milli {
        let good = rules
            .goods
            .iter()
            .position(|good| good.id == *id)
            .ok_or_else(fail)?;
        value = value.add(&crate::bigint::Big::new(
            u128::from(*amount) * u128::from(prices[good]),
        ));
    }
    if value.cmp(&crate::bigint::Big::new(
        u128::from(prices[animal_good]) * 1000,
    )) != Ordering::Greater
    {
        return Ok(false);
    }
    let taken = building
        .recipe_state
        .fleece
        .get(animal)
        .map(|&total| crate::herd::fleece_share(total, heads, 1))
        .transpose()?
        .unwrap_or(0);
    let remaining = heads.checked_sub(1).ok_or_else(fail)?;
    let mut work = crate::WorkInHand {
        species: animal.clone(),
        work_milli: recipe.work_milli,
        outputs_milli: recipe.outputs_milli.clone(),
        ..Default::default()
    };
    add_fleece(definition, &mut work, taken)?;
    building.herds[species] = remaining;
    if let Some(fleece) = building.recipe_state.fleece.get_mut(animal) {
        *fleece -= taken;
    }
    building
        .recipe_state
        .work_in_hand
        .insert(method.id.clone(), work);
    Ok(true)
}

/// Spoil the output still in an abandoned carcass, retaining exact fractional
/// milliunits in the existing spoilage ledger.
#[must_use]
pub fn spoil_in_hand(state: &mut crate::RecipeState, method: &str) -> Option<()> {
    let Some(carcass) = state.work_in_hand.get(method) else {
        return Some(());
    };
    let ids = carcass
        .outputs_milli
        .keys()
        .chain(carcass.output_fractions.keys())
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    let mut totals = state.spoiled_milli.clone();
    let mut fractions = state.spoiled_fractions.clone();
    for id in ids {
        let left = saved_quantity(
            carcass.outputs_milli.get(&id).copied().unwrap_or(0),
            carcass.output_fractions.get(&id),
        )?;
        let prior = saved_quantity(totals.get(&id).copied().unwrap_or(0), fractions.get(&id))?;
        let (whole, fraction) = split_saved(&prior.add(&left))?;
        if whole == 0 {
            totals.remove(&id);
        } else {
            totals.insert(id.clone(), whole);
        }
        if let Some(fraction) = fraction {
            fractions.insert(id, fraction);
        } else {
            fractions.remove(&id);
        }
    }
    state.spoiled_milli = totals;
    state.spoiled_fractions = fractions;
    state.work_in_hand.remove(method);
    Some(())
}

/// Result of one daily slaughter pass before containers and output rounding.
pub struct SlaughterPass {
    /// Nominal output milliunits attributed to each working level.
    pub nominal: std::collections::BTreeMap<u32, std::collections::BTreeMap<String, Fraction>>,
    /// Whole heads committed by species, in rules order.
    pub heads: Vec<u64>,
}

/// Advance in-hand carcasses and commit eligible live heads while work remains.
/// The caller applies containers, output factors and routing after this pass.
///
/// # Errors
/// Returns an error for invalid state or unsupported mixed recipe kinds. The
/// caller performs this step on the economy's rollback copy.
#[expect(
    clippy::too_many_arguments,
    reason = "Slaughter needs its complete building, work, limit, price and estate snapshot."
)]
#[expect(
    clippy::too_many_lines,
    reason = "Existing carcasses and new commitments share the same ordered work and herd budget."
)]
pub fn slaughter_pass(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &mut crate::BuildingState,
    building_index: usize,
    level_work: &mut [Vec<(u32, Fraction)>],
    soft_limits: &[Option<u64>],
    locks: &crate::contracts::PlaceEstateLocks,
    prices: &[u64],
    month: u8,
) -> Result<SlaughterPass, DataError> {
    let fail = || {
        missing_data(
            "production.slaughter".into(),
            "invalid daily slaughter pass",
        )
    };
    if level_work.len() != definition.methods.len() {
        return Err(fail());
    }
    let zero = Fraction::integer(0);
    let mut nominal =
        std::collections::BTreeMap::<u32, std::collections::BTreeMap<String, Fraction>>::new();
    let mut heads = vec![0_u64; rules.herd_species.len()];
    let merge = |nominal: &mut std::collections::BTreeMap<
        u32,
        std::collections::BTreeMap<String, Fraction>,
    >,
                 assigned: std::collections::BTreeMap<
        u32,
        std::collections::BTreeMap<String, Fraction>,
    >| {
        for (level, goods) in assigned {
            let target = nominal.entry(level).or_default();
            for (id, amount) in goods {
                let prior = target.remove(&id).unwrap_or_else(|| Fraction::integer(0));
                target.insert(id, prior.add(&amount));
            }
        }
    };
    for (method_index, method) in definition.methods.iter().enumerate() {
        if !method
            .recipes
            .iter()
            .any(|recipe| matches!(recipe.input, crate::RecipeInput::Butcher(_)))
        {
            continue;
        }
        let active = building
            .level_records
            .iter()
            .any(|record| !record.paused && record.method as usize == method_index);
        if !active {
            spoil_in_hand(&mut building.recipe_state, &method.id).ok_or_else(fail)?;
            continue;
        }
        if level_work[method_index]
            .iter()
            .all(|(_, amount)| *amount == zero)
        {
            continue;
        }
        if method
            .recipes
            .iter()
            .any(|recipe| !matches!(recipe.input, crate::RecipeInput::Butcher(_)))
        {
            return Err(fail());
        }
        if let Some(mut carcass) = building.recipe_state.work_in_hand.remove(&method.id) {
            let available = level_work[method_index]
                .iter()
                .fold(zero.clone(), |sum, (_, amount)| sum.add(amount));
            let (spent, made) = spend_in_hand(&mut carcass, &available).ok_or_else(fail)?;
            let assigned =
                attribute_outputs(&mut level_work[method_index], &spent, &made).ok_or_else(fail)?;
            merge(&mut nominal, assigned);
            if carcass.work_milli != 0 || carcass.work_fraction.is_some() {
                building
                    .recipe_state
                    .work_in_hand
                    .insert(method.id.clone(), carcass);
                continue;
            }
        }
        for recipe_index in recipe_order(rules, prices, method)? {
            loop {
                let available = level_work[method_index]
                    .iter()
                    .fold(zero.clone(), |sum, (_, amount)| sum.add(amount));
                if available == zero {
                    break;
                }
                if !commit_carcass(
                    rules,
                    definition,
                    building,
                    building_index,
                    method_index,
                    recipe_index,
                    soft_limits,
                    locks,
                    prices,
                    month,
                )? {
                    break;
                }
                let mut carcass = building
                    .recipe_state
                    .work_in_hand
                    .remove(&method.id)
                    .ok_or_else(fail)?;
                let species = rules
                    .herd_species
                    .iter()
                    .position(|species| species.animal == carcass.species)
                    .ok_or_else(fail)?;
                heads[species] = heads[species].checked_add(1).ok_or_else(fail)?;
                let (spent, made) = spend_in_hand(&mut carcass, &available).ok_or_else(fail)?;
                let assigned = attribute_outputs(&mut level_work[method_index], &spent, &made)
                    .ok_or_else(fail)?;
                merge(&mut nominal, assigned);
                if carcass.work_milli != 0 || carcass.work_fraction.is_some() {
                    building
                        .recipe_state
                        .work_in_hand
                        .insert(method.id.clone(), carcass);
                    break;
                }
            }
            if building.recipe_state.work_in_hand.contains_key(&method.id) {
                break;
            }
        }
    }
    Ok(SlaughterPass { nominal, heads })
}
