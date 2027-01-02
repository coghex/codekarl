//! Morning plan structures, shared nominal merging, and opening morning allocation.

use super::{
    CuttingSpeeds, DataError, Fraction, Plan, Requirement, Rules, allowed_stock, attribute_cut,
    attribute_outputs, commit_carcass, cutting_capacity, keeping::is_keeping, left_in_store,
    measure, missing_data, plan_recipe_prepaid, spend_fuel, spend_in_hand, spoil_in_hand,
};

/// A morning stock-backed recipe decision, before upkeep and noon.
#[derive(Clone, Debug)]
pub struct MorningRecipe {
    /// Method and recipe indices in the building definition.
    pub method: usize,
    /// Recipe index in that method.
    pub recipe: usize,
    /// The building's order that the work is for, or none for work that is not done to order.
    pub order: Option<usize>,
    /// Physical inputs selected at the morning snapshot.
    pub plan: Plan,
    /// Authored pooled requirements in matching input order.
    pub inputs: Vec<Requirement>,
}

/// Morning recipe commitments and the work still available after them.
#[derive(Clone)]
pub struct MorningPlan {
    /// Physical pantry and whole-stock commitments across all methods.
    pub reservation: crate::daily_stage::InputReservation,
    /// Ordered recipes that consumed work at the morning snapshot.
    pub recipes: Vec<MorningRecipe>,
    /// Exact uncommitted work by method for possible noon arrivals.
    pub remaining_work: Vec<Fraction>,
    /// A craft workshop's main goods planned today, in thousandths by good; empty for every other building (CK-657).
    pub planned_milli: std::collections::BTreeMap<u32, u64>,
    /// The fuel left for a method that burns only what the homes leave, after this plan; none when it stands still (CK-809).
    pub spare_fuel: Option<crate::state_records::fuel::SpareFuel>,
    /// The daily soap tallow allowance left after this plan; none if tallow does not exist or homes lacked heat (CK-820).
    pub spare_tallow: Option<crate::state_records::fuel::SpareTallow>,
}

/// The milking of one species by one recipe, as if its animals were healthy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MilkLot {
    /// The recipe that milks.
    pub method: usize,
    /// The species milked.
    pub species: usize,
    /// The animals milked.
    pub milked: Fraction,
    /// What each level makes of them.
    pub nominal: std::collections::BTreeMap<u32, std::collections::BTreeMap<String, Fraction>>,
}

/// One opening allocation, before upkeep factors are known.
pub struct SharedMorning {
    /// What the recipes take of the stock.
    pub stock: MorningPlan,
    /// What each level makes of the stock.
    pub stock_nominal:
        std::collections::BTreeMap<u32, std::collections::BTreeMap<String, Fraction>>,
    /// What each level takes of the herd.
    pub herd_nominal: std::collections::BTreeMap<u32, std::collections::BTreeMap<String, Fraction>>,
    /// What each level makes of the milk, by recipe.
    pub milk_nominal:
        Vec<std::collections::BTreeMap<u32, std::collections::BTreeMap<String, Fraction>>>,
    /// The milkings, by recipe and species.
    pub milk_lots: Vec<MilkLot>,
    /// The work that each level has left, by recipe.
    pub remaining: Vec<Vec<(u32, Fraction)>>,
    /// The building as it is once the allocation is carried out, where that changes it.
    pub preview: Option<crate::BuildingState>,
    /// The animals slaughtered, by species.
    pub slaughtered: Vec<u64>,
}

fn merge_nominal(
    destination: &mut std::collections::BTreeMap<u32, std::collections::BTreeMap<String, Fraction>>,
    source: std::collections::BTreeMap<u32, std::collections::BTreeMap<String, Fraction>>,
) {
    for (level, goods) in source {
        let target = destination.entry(level).or_default();
        for (id, amount) in goods {
            let prior = target.remove(&id).unwrap_or_else(|| Fraction::integer(0));
            target.insert(id, prior.add(&amount));
        }
    }
}

/// Share a morning's work between the stock recipes, milking and slaughter. A level cuts carcasses at its speed in `speeds`, so
/// a cut takes more of its work when it is short of tools (CK-783).
#[expect(
    clippy::too_many_arguments,
    reason = "The opening allocation reads one building's frozen work, herd, prices and holds."
)]
#[expect(
    clippy::too_many_lines,
    reason = "Stock, milk and slaughter compete in one value-ranked work allocation."
)]
pub(crate) fn allocate_shared_morning(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    building_index: usize,
    prices: &[u64],
    date: ck_sim::Date,
    estate: &[crate::daily_production::HoldSplit],
    herd_locks: &crate::contracts::PlaceEstateLocks,
    limits: &[Option<u64>],
    level_work: &[Vec<(u32, Fraction)>],
    mut status_place: Option<&mut crate::PlaceState>,
    speeds: &CuttingSpeeds,
) -> Result<SharedMorning, DataError> {
    let fail = || {
        missing_data(
            "production.allocation".into(),
            "invalid shared morning allocation",
        )
    };
    let days = ck_sim::days_in_month(date.year, date.month).map_err(|_| fail())?;
    if prices.len() != rules.goods.len()
        || estate.len() != rules.goods.len()
        || level_work.len() != definition.methods.len()
        || limits.len() != rules.herd_species.len()
    {
        return Err(fail());
    }
    let physical = building
        .storehouse_accounts
        .as_ref()
        .map_or(&building.stock, |accounts| &accounts.communal);
    if physical.len() != rules.goods.len() {
        return Err(fail());
    }
    let mut available = Vec::with_capacity(physical.len());
    for (good, item) in rules.goods.iter().enumerate() {
        let locked = estate[good]
            .old
            .checked_add(estate[good].made)
            .ok_or_else(fail)?;
        let free = physical[good].checked_sub(locked).ok_or_else(fail)?;
        let pantry = building
            .recipe_state
            .pantry_milli
            .get(&item.id)
            .copied()
            .unwrap_or(0)
            .checked_sub(
                crate::building_condition::reserved_building_pantry(building, good)
                    .ok_or_else(fail)?,
            )
            .ok_or_else(fail)?;
        available.push(
            free.checked_mul(1000)
                .and_then(|value| value.checked_add(pantry))
                .ok_or_else(fail)?,
        );
    }
    let mut rounding = crate::RecipeState::default();
    rounding
        .monthly_inputs
        .clone_from(&building.recipe_state.monthly_inputs);
    let mut totals = vec![0_u64; rules.goods.len()];
    // What the work to order takes of them. It is done before all other work, so only the sacks that it opens itself make room for it.
    let mut for_orders = totals.clone();
    let mut recipes = Vec::new();
    let mut spare_fuel = building.recipe_state.spare_fuel.clone();
    let mut spare_tallow = building.recipe_state.spare_tallow;
    let mut work = level_work.to_vec();
    let mut preview = building.clone();
    let mut stock_nominal = std::collections::BTreeMap::new();
    let mut herd_nominal = std::collections::BTreeMap::new();
    let mut milk_nominal = vec![std::collections::BTreeMap::new(); definition.methods.len()];
    let mut milk_lots = Vec::new();
    let mut milk_heads = (0..rules.herd_species.len())
        .map(|index| Fraction::integer(u128::from(building.herds.get(index).copied().unwrap_or(0))))
        .collect::<Vec<_>>();
    let mut slaughtered = vec![0_u64; rules.herd_species.len()];
    let mut room = None;
    let zero = Fraction::integer(0);
    for (method_index, method) in definition.methods.iter().enumerate() {
        let active = building
            .level_records
            .iter()
            .any(|record| !record.paused && record.method as usize == method_index);
        if !active {
            spoil_in_hand(&mut preview.recipe_state, &method.id).ok_or_else(fail)?;
            continue;
        }
        if let Some(mut carcass) = preview.recipe_state.work_in_hand.remove(&method.id) {
            let capacity = cutting_capacity(&work[method_index], speeds);
            let (cut, made) = spend_in_hand(&mut carcass, &capacity).ok_or_else(fail)?;
            merge_nominal(
                &mut herd_nominal,
                attribute_cut(&mut work[method_index], speeds, &cut, &made).ok_or_else(fail)?,
            );
            if carcass.work_milli != 0 || carcass.work_fraction.is_some() {
                preview
                    .recipe_state
                    .work_in_hand
                    .insert(method.id.clone(), carcass);
                continue;
            }
        }
        if method.fuel_after_homes && spare_fuel.is_none() {
            continue;
        }
        for task in crate::to_order::tasks(rules, prices, method, building)? {
            let recipe_index = task.recipe;
            let item = &method.recipes[recipe_index];
            let capacity = work[method_index]
                .iter()
                .fold(zero.clone(), |sum, (_, amount)| sum.add(amount));
            if capacity == zero {
                break;
            }
            let season = if let Some(key) = &item.season {
                *rules
                    .seasons
                    .get(key)
                    .and_then(|shares| shares.get(usize::from(date.month - 1)))
                    .ok_or_else(fail)?
            } else {
                1000
            };
            if season == 0 {
                continue;
            }
            match &item.input {
                // Evening work: it leaves its hands to the evening and binds nothing (CK-792).
                _ if is_keeping(rules, item) => {}
                crate::RecipeInput::Good(_) | crate::RecipeInput::Class(_) => {
                    let allowed = allowed_stock(
                        rules,
                        prices,
                        method,
                        item,
                        spare_fuel.as_ref(),
                        spare_tallow.as_ref(),
                        &available,
                    );
                    let method_id = u32::try_from(method_index).map_err(|_| fail())?;
                    let limit = task.within(item, capacity);
                    let within = |work: &Fraction| {
                        plan_recipe_prepaid(
                            rules,
                            prices,
                            method,
                            item,
                            &allowed,
                            &limit.min(work),
                            &rounding,
                            method_id,
                        )
                    };
                    let chosen = within(&limit)?;
                    if chosen.1.batches == zero {
                        continue;
                    }
                    let left = |plan: &Plan| {
                        let debits = plan.preview_debits(&rounding, method_id);
                        left_in_store(rules, building, estate, &for_orders, debits.as_deref())
                    };
                    let Some((inputs, selected)) = crate::to_order::fit_task(
                        rules,
                        building,
                        &mut room,
                        &task,
                        item.work_milli,
                        chosen,
                        left,
                        within,
                    )?
                    else {
                        continue;
                    };
                    let debits = selected
                        .post_debits(&mut rounding, method_id)
                        .ok_or_else(fail)?;
                    for good in 0..available.len() {
                        available[good] =
                            available[good].checked_sub(debits[good]).ok_or_else(fail)?;
                        if task.order.is_some() {
                            for_orders[good] = for_orders[good]
                                .checked_add(debits[good])
                                .ok_or_else(fail)?;
                        }
                        totals[good] = totals[good].checked_add(debits[good]).ok_or_else(fail)?;
                    }
                    spend_fuel(&mut spare_fuel, &mut spare_tallow, method, &debits);
                    let spent = selected
                        .batches
                        .mul(&Fraction::ratio(u128::from(item.work_milli), 1000));
                    let made = selected.output_milli(&inputs, item).ok_or_else(fail)?;
                    merge_nominal(
                        &mut stock_nominal,
                        attribute_outputs(&mut work[method_index], &spent, &made)
                            .ok_or_else(fail)?,
                    );
                    recipes.push(MorningRecipe {
                        method: method_index,
                        recipe: recipe_index,
                        order: task.order.map(|order| order.index),
                        plan: selected,
                        inputs,
                    });
                }
                crate::RecipeInput::Butcher(_) => loop {
                    let capacity = cutting_capacity(&work[method_index], speeds);
                    if capacity == zero {
                        break;
                    }
                    let status_allows = if let Some(place) = status_place.as_deref_mut() {
                        place.buildings[building_index]
                            .herds
                            .clone_from(&preview.herds);
                        let crate::RecipeInput::Butcher(animal) = &item.input else {
                            return Err(fail());
                        };
                        let species = rules
                            .herd_species
                            .iter()
                            .position(|entry| &entry.animal == animal)
                            .ok_or_else(fail)?;
                        let plan =
                            crate::status::herd_plan_with_locks(rules, place, herd_locks, false)
                                .ok_or_else(fail)?;
                        preview.herds.get(species).copied().unwrap_or(0)
                            > plan.reserve[building_index][species]
                    } else {
                        true
                    };
                    if !status_allows
                        || !commit_carcass(
                            rules,
                            definition,
                            &mut preview,
                            building_index,
                            method_index,
                            recipe_index,
                            limits,
                            herd_locks,
                            prices,
                            date.month,
                        )?
                    {
                        break;
                    }
                    let mut carcass = preview
                        .recipe_state
                        .work_in_hand
                        .remove(&method.id)
                        .ok_or_else(fail)?;
                    let species = rules
                        .herd_species
                        .iter()
                        .position(|species| species.animal == carcass.species)
                        .ok_or_else(fail)?;
                    slaughtered[species] = slaughtered[species].checked_add(1).ok_or_else(fail)?;
                    let (cut, made) = spend_in_hand(&mut carcass, &capacity).ok_or_else(fail)?;
                    merge_nominal(
                        &mut herd_nominal,
                        attribute_cut(&mut work[method_index], speeds, &cut, &made)
                            .ok_or_else(fail)?,
                    );
                    if carcass.work_milli != 0 || carcass.work_fraction.is_some() {
                        preview
                            .recipe_state
                            .work_in_hand
                            .insert(method.id.clone(), carcass);
                        break;
                    }
                },
                crate::RecipeInput::Milk(animal) => {
                    if !preview
                        .recipe_state
                        .culture
                        .as_deref()
                        .is_some_and(|culture| rules.peoples.milks(culture, animal))
                    {
                        continue;
                    }
                    if item.work_milli == 0
                        || item.input_units == 0
                        || item.input_denominator == 0
                        || !item.extra_inputs.is_empty()
                        || !item.physical_byproducts.is_empty()
                    {
                        return Err(fail());
                    }
                    let species = rules
                        .herd_species
                        .iter()
                        .position(|species| &species.animal == animal)
                        .ok_or_else(fail)?;
                    if milk_heads[species] == zero {
                        continue;
                    }
                    let batch_heads = Fraction::ratio(
                        u128::from(item.input_units),
                        u128::from(item.input_denominator),
                    );
                    let per_head =
                        Fraction::ratio(u128::from(item.work_milli), 1000 * u128::from(days))
                            .div(&batch_heads);
                    let milked = milk_heads[species].min(&capacity.div(&per_head));
                    let spent = milked.mul(&per_head);
                    milk_heads[species] = milk_heads[species].sub(&milked).ok_or_else(fail)?;
                    let batches = milked
                        .div(&batch_heads)
                        .div(&Fraction::integer(u128::from(days)));
                    let made = item
                        .outputs_milli
                        .iter()
                        .map(|(id, &amount)| {
                            (
                                id.clone(),
                                batches
                                    .mul(&Fraction::integer(u128::from(amount)))
                                    .mul(&Fraction::ratio(u128::from(season), 1000)),
                            )
                        })
                        .collect();
                    let nominal = attribute_outputs(&mut work[method_index], &spent, &made)
                        .ok_or_else(fail)?;
                    merge_nominal(&mut milk_nominal[method_index], nominal.clone());
                    milk_lots.push(MilkLot {
                        method: method_index,
                        species,
                        milked,
                        nominal,
                    });
                }
                crate::RecipeInput::Shear(_) => {}
            }
        }
    }
    let reservation = crate::daily_stage::reserve_inputs(rules, building, estate, &totals)?;
    let remaining_work = work
        .iter()
        .map(|levels| {
            levels
                .iter()
                .fold(zero.clone(), |sum, (_, value)| sum.add(value))
        })
        .collect();
    Ok(SharedMorning {
        stock: MorningPlan {
            reservation,
            recipes,
            remaining_work,
            planned_milli: std::collections::BTreeMap::new(),
            spare_fuel,
            spare_tallow,
        },
        stock_nominal,
        herd_nominal,
        milk_nominal,
        milk_lots,
        remaining: work,
        preview: Some(preview),
        slaughtered,
    })
}

impl MorningPlan {
    /// Attribute all selected recipes' nominal output to their contributing
    /// levels, in work order, without partial changes on invalid capacities.
    #[must_use]
    pub fn attribute(
        &self,
        definition: &crate::BuildingType,
        level_work: &mut [Vec<(u32, Fraction)>],
    ) -> Option<std::collections::BTreeMap<u32, std::collections::BTreeMap<String, Fraction>>> {
        self.attribute_at(definition, level_work, &CuttingSpeeds::new())
    }

    /// The same with levels that work at their own `speeds`, by their numbers. The others work at full speed.
    pub fn attribute_at(
        &self,
        definition: &crate::BuildingType,
        level_work: &mut [Vec<(u32, Fraction)>],
        speeds: &CuttingSpeeds,
    ) -> Option<std::collections::BTreeMap<u32, std::collections::BTreeMap<String, Fraction>>> {
        if level_work.len() != definition.methods.len() {
            return None;
        }
        let mut next = level_work.to_vec();
        let mut output =
            std::collections::BTreeMap::<u32, std::collections::BTreeMap<String, Fraction>>::new();
        for chosen in &self.recipes {
            let recipe = definition
                .methods
                .get(chosen.method)?
                .recipes
                .get(chosen.recipe)?;
            let work = chosen
                .plan
                .batches
                .mul(&Fraction::ratio(u128::from(recipe.work_milli), 1000));
            let made = chosen.plan.output_milli(&chosen.inputs, recipe)?;
            let levels = next.get_mut(chosen.method)?;
            let assigned = if speeds.is_empty() {
                attribute_outputs(levels, &work, &made)?
            } else {
                attribute_cut(levels, speeds, &work, &made)?
            };
            for (level, goods) in assigned {
                let totals = output.entry(level).or_default();
                for (id, amount) in goods {
                    let prior = totals.remove(&id).unwrap_or_else(|| Fraction::integer(0));
                    totals.insert(id, prior.add(&amount));
                }
            }
        }
        level_work.clone_from_slice(&next);
        Some(output)
    }

    /// Commit the morning plans' pooled debits and open their bound stock.
    /// Rounding bases and inventory change together only when all debits fit.
    ///
    /// # Errors
    /// Returns an error if a reservation no longer matches the saved inventory.
    #[cfg(test)]
    pub fn consume(
        &self,
        rules: &Rules,
        definition: &crate::BuildingType,
        building: &mut crate::BuildingState,
        splits: &[crate::daily_production::HoldSplit],
        estate: &[crate::daily_production::HoldSplit],
    ) -> Result<Vec<u64>, DataError> {
        self.consume_shared(rules, definition, building, splits, estate)
            .map(|(opened, _)| opened)
    }

    /// Commit the pooled debits, and also return the workers' share of what the recipes make, by where their main input came from (CK-796).
    ///
    /// # Errors
    /// Returns an error if a reservation no longer matches the saved inventory.
    pub fn consume_shared(
        &self,
        rules: &Rules,
        definition: &crate::BuildingType,
        building: &mut crate::BuildingState,
        splits: &[crate::daily_production::HoldSplit],
        estate: &[crate::daily_production::HoldSplit],
    ) -> Result<(Vec<u64>, crate::workers_part::Theirs), DataError> {
        let fail = || missing_data("production.recipe".into(), "invalid committed recipe debit");
        let (total, rounding) = self.settle(rules, building)?;
        let (theirs, open) = self
            .theirs(rules, definition, building, estate, &total, &rounding)
            .ok_or_else(fail)?;
        let opened = crate::daily_stage::consume_reserved_inputs(
            rules,
            building,
            &self.reservation,
            splits,
            estate,
            &total,
        )?;
        building.recipe_state.monthly_inputs = rounding.monthly_inputs;
        building.recipe_state.to_order.theirs.extend(open);
        self.book_orders(rules, definition, &mut building.recipe_state)?;
        Ok((opened, theirs))
    }

    /// What the recipes take of each good, in thousandths of a unit.
    pub(crate) fn debits(
        &self,
        rules: &Rules,
        building: &crate::BuildingState,
    ) -> Result<Vec<u64>, DataError> {
        self.settle(rules, building).map(|(total, _)| total)
    }

    /// The same, and the month's account of the inputs with them.
    fn settle(
        &self,
        rules: &Rules,
        building: &crate::BuildingState,
    ) -> Result<(Vec<u64>, crate::RecipeState), DataError> {
        let fail = || missing_data("production.recipe".into(), "invalid committed recipe debit");
        let mut rounding = crate::RecipeState::default();
        rounding
            .monthly_inputs
            .clone_from(&building.recipe_state.monthly_inputs);
        let mut total = vec![0_u64; rules.goods.len()];
        for item in &self.recipes {
            let method = u32::try_from(item.method).map_err(|_| fail())?;
            let debits = item
                .plan
                .post_debits(&mut rounding, method)
                .ok_or_else(fail)?;
            if debits.len() != total.len() {
                return Err(fail());
            }
            for (sum, debit) in total.iter_mut().zip(debits) {
                *sum = sum.checked_add(debit).ok_or_else(fail)?;
            }
        }
        Ok((total, rounding))
    }

    /// Leaves one recipe fewer `batches`, or takes it out if there are none, and holds no more of the inputs than the rest still uses. Nothing
    /// else changes: of no input more is used or opened than before (CK-877).
    pub(crate) fn cut(
        &mut self,
        rules: &Rules,
        building: &crate::BuildingState,
        at: usize,
        batches: &Fraction,
    ) -> Result<(), DataError> {
        if batches.positive() {
            let fail = || missing_data("production.recipe".into(), "invalid morning recipe plan");
            let plan = &mut self.recipes.get_mut(at).ok_or_else(fail)?.plan;
            let part = batches.div(&plan.batches);
            for units in plan.physical.iter_mut().flatten() {
                *units = units.mul(&part);
            }
            plan.batches = batches.clone();
        } else {
            self.recipes.remove(at);
        }
        self.hold_no_more(rules, building)
    }

    /// Holds no more of the inputs than the recipes use, what lies open first.
    fn hold_no_more(
        &mut self,
        rules: &Rules,
        building: &crate::BuildingState,
    ) -> Result<(), DataError> {
        let debits = self.debits(rules, building)?;
        let held = &mut self.reservation;
        let pantry = held.pantry_milli.iter_mut().zip(&mut held.stock);
        for ((pantry, stock), debit) in pantry.zip(debits) {
            *pantry = (*pantry).min(debit);
            *stock = (*stock).min((debit - *pantry).div_ceil(1000));
        }
        Ok(())
    }

    /// The part of the plan that is worked to order. It is done before all the other work of the building, so it takes what lies open of the
    /// inputs that are held for the whole plan, and opens only what it needs beyond that (CK-877).
    ///
    /// # Errors
    /// Returns an error for a plan that does not fit the building's inputs.
    pub fn orders(
        &self,
        rules: &Rules,
        building: &crate::BuildingState,
    ) -> Result<Self, DataError> {
        let recipes = self.recipes.iter().filter(|item| item.order.is_some());
        let mut orders = Self {
            reservation: self.reservation.clone(),
            recipes: recipes.cloned().collect(),
            remaining_work: Vec::new(),
            planned_milli: std::collections::BTreeMap::new(),
            spare_fuel: None,
            spare_tallow: None,
        };
        orders.hold_no_more(rules, building)?;
        Ok(orders)
    }

    /// Leaves the plan without its work to order, of which only `orders` is done, before that uses its inputs. The rest holds what it uses:
    /// first what then still lies open, the remainder of the units opened for the orders among it.
    ///
    /// # Errors
    /// Returns an error for orders that are not of this plan.
    pub fn without_orders(
        &mut self,
        rules: &Rules,
        building: &crate::BuildingState,
        orders: &Self,
    ) -> Result<(), DataError> {
        let fail = || missing_data("production.recipe".into(), "invalid morning recipe plan");
        self.recipes.retain(|item| item.order.is_none());
        let used = orders.debits(rules, building)?;
        let debits = self.debits(rules, building)?;
        for (good, (used, debit)) in used.into_iter().zip(debits).enumerate() {
            let open = orders.reservation.stock[good]
                .checked_mul(1000)
                .and_then(|opened| opened.checked_add(self.reservation.pantry_milli[good]))
                .and_then(|open| open.checked_sub(used))
                .ok_or_else(fail)?;
            let pantry = debit.min(open);
            self.reservation.pantry_milli[good] = pantry;
            self.reservation.stock[good] = (debit - pantry).div_ceil(1000);
        }
        Ok(())
    }

    /// Books in `state` what the plan makes to order (CK-877).
    ///
    /// # Errors
    /// Returns an error for a plan that does not fit its recipes or orders.
    pub(crate) fn book_orders(
        &self,
        rules: &Rules,
        definition: &crate::BuildingType,
        state: &mut crate::RecipeState,
    ) -> Result<(), DataError> {
        for item in &self.recipes {
            let Some(order) = item.order else {
                continue;
            };
            let recipe = &definition.methods[item.method].recipes[item.recipe];
            let made = item.plan.output_milli(&item.inputs, recipe);
            let made = made
                .ok_or_else(|| missing_data("production.recipe".into(), "invalid ordered goods"))?;
            crate::to_order::book(rules, state, order, &made)?;
        }
        Ok(())
    }

    /// The workers' share of what the recipes make. Of a recipe's main input the units opened now count by the side of the store they come
    /// from, and what lay in the building's pantry goes by the building's thousandths for labour. `debits` has what all the recipes use of
    /// each good, in thousandths of a unit, and `building` stands as it was before they took it. `after` has the month's account of the
    /// inputs with them.
    ///
    /// Of what can be ground to order the share of the units is kept with what is left of them, until that is used (CK-877). All that lay open
    /// is used before a unit is opened, so that what is left is of the new units. Those shares are returned for the goods that are opened now.
    fn theirs(
        &self,
        rules: &Rules,
        definition: &crate::BuildingType,
        building: &crate::BuildingState,
        estate: &[crate::daily_production::HoldSplit],
        debits: &[u64],
        after: &crate::RecipeState,
    ) -> Option<(crate::workers_part::Theirs, OpenShares)> {
        let mut theirs = crate::workers_part::Theirs::default();
        let mut open = OpenShares::new();
        if definition.labour_share_pm == 0 {
            return Some((theirs, open));
        }
        let paid = |state: &crate::RecipeState| {
            crate::to_order::sources(rules, definition, building, &state.monthly_inputs)
        };
        let (sources, paid_after) = (paid(&building.recipe_state)?, paid(after)?);
        let labour = crate::workers_part::labour(definition);
        let physical = building
            .storehouse_accounts
            .as_ref()
            .map_or(&building.stock, |accounts| &accounts.communal);
        // The workers' share of each good that goes in. Grain without a row of theirs is none of theirs when it is ground to order. All other
        // work goes by the building's thousandths then.
        let mut share = |good: usize, to_order: bool| -> Option<Fraction> {
            let key = u32::try_from(good).ok()?;
            let units = self.reservation.stock[good];
            let credit = sources.get(&key).filter(|_| to_order);
            let unknown = if to_order {
                Fraction::integer(0)
            } else {
                labour.clone()
            };
            let before = match building.recipe_state.to_order.theirs.get(&key) {
                Some(share) if credit.is_some() => share.as_fraction()?,
                _ => unknown.clone(),
            };
            if units == 0 {
                return Some(before);
            }
            let row = if building.workers_part.foods.contains_key(&key) {
                let hold = estate[good];
                let free = physical[good].checked_sub(hold.old.checked_add(hold.made)?)?;
                let given = building.workers_part.given(key, units, free)?;
                Some(Fraction::ratio(given.into(), units.into()))
            } else {
                None
            };
            if sources.contains_key(&key) {
                // Whichever work opens a unit, what is left of it may be ground to order later.
                let share = row.clone().unwrap_or_default();
                let mut round = crate::daily_rounding::MonthlyRound::default();
                round.add_fraction(&share, crate::daily_rounding::Direction::Down)?;
                open.insert(key, round);
            }
            let opened = row.unwrap_or(unknown);
            let mut old = Fraction::integer(self.reservation.pantry_milli[good].into());
            let mut used = Fraction::integer(debits[good].into());
            if let Some(credit) = credit {
                // What was paid for and not used is part of what lay open, and of the work.
                old = old.add(credit);
                used = used.add(credit).sub(paid_after.get(&key)?)?;
            }
            if !used.positive() {
                return Some(before);
            }
            let fresh = used.sub(&old)?;
            let part = old.mul(&before).add(&fresh.mul(&opened));
            Some(part.div(&used))
        };
        for item in &self.recipes {
            let recipe = definition
                .methods
                .get(item.method)?
                .recipes
                .get(item.recipe)?;
            let main = item.inputs.first()?;
            let (mut whole, mut part) = (Fraction::integer(0), Fraction::integer(0));
            for (good, units) in item.plan.physical.first()?.iter().enumerate() {
                if *units == Fraction::integer(0) {
                    continue;
                }
                let measured = units.mul(&measure(rules, &main.input, good));
                part = part.add(&measured.mul(&share(good, item.order.is_some())?));
                whole = whole.add(&measured);
            }
            if whole != Fraction::integer(0) {
                let made = item.plan.output_milli(&item.inputs, recipe)?;
                theirs.add(made, &part.div(&whole));
            }
        }
        Some((theirs, open))
    }
}

/// The workers' share by good of the units that are opened for work to order.
type OpenShares = std::collections::BTreeMap<u32, crate::daily_rounding::MonthlyRound>;
