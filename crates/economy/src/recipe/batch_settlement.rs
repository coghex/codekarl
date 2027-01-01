//! Batch recipe settlement, output attribution, and forecast tracing.

use super::{
    BTreeMap, BigInt, BuildingState, BuildingType, DataError, ExactRatio, RecipeInput, Rules,
    WorkInHand, cut_carcass, exact_carcass_output, fraction_value, herd_standard_level,
    missing_data, split_fraction, zero,
};

pub(super) fn credit_recipe_amount(
    made: &mut BTreeMap<String, ExactRatio>,
    recipe: &crate::Recipe,
    amount: &ExactRatio,
    share: u64,
) {
    for (id, quantity) in &recipe.outputs_milli {
        *made.entry(id.clone()).or_insert_with(zero) += amount
            * ExactRatio::new(
                BigInt::from(*quantity) * BigInt::from(share),
                BigInt::from(1000) * BigInt::from(recipe.input_units),
            );
    }
}

pub(super) fn priced_outputs(
    rules: &Rules,
    prices: &[u64],
    outputs: &BTreeMap<String, u64>,
) -> Result<ExactRatio, DataError> {
    let mut value = BigInt::from(0);
    for (id, amount) in outputs {
        let index = rules
            .goods
            .iter()
            .position(|good| good.id == *id)
            .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown output"))?;
        value += BigInt::from(*amount) * BigInt::from(prices[index]);
    }
    Ok(ExactRatio::new(value, 1000.into()))
}

/// What a carcass still has to give, at the given prices.
pub(super) fn carcass_value(
    rules: &Rules,
    prices: &[u64],
    work: &WorkInHand,
) -> Result<ExactRatio, DataError> {
    let mut value = zero();
    for id in work
        .outputs_milli
        .keys()
        .chain(work.output_fractions.keys())
        .collect::<std::collections::BTreeSet<_>>()
    {
        let index = rules
            .goods
            .iter()
            .position(|good| &good.id == id)
            .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown output"))?;
        value += exact_carcass_output(work, id)? * BigInt::from(prices[index]) / BigInt::from(1000);
    }
    Ok(value)
}

/// What a forecast month remembers of its recipes.
pub struct ForecastTrace {
    pub(super) remaining: Vec<Vec<(usize, ExactRatio)>>,
    pub(super) values: Vec<ExactRatio>,
    pub(super) old_pantry: Vec<ExactRatio>,
    pub(super) fresh_pantry: Vec<ExactRatio>,
    pub(super) last_fresh: Vec<Option<usize>>,
    /// The thousandths of each main good that a workshop's own store has room for this month (CK-657). Only a forecast of the
    /// coming month has a trace; the forecasts of a year do not use the room.
    pub(super) room_milli: BTreeMap<usize, ExactRatio>,
    /// How fast each level cuts carcasses and salts, if any is slowed (CK-783).
    pub(super) cutting_speeds: Option<Vec<ExactRatio>>,
}

pub(super) struct OutputAttribution {
    pub(super) remaining: Vec<Vec<(usize, ExactRatio)>>,
    pub(super) outputs: Vec<BTreeMap<String, ExactRatio>>,
    /// The part of `outputs` that comes from cutting carcasses and salting.
    pub(super) cuts: Vec<BTreeMap<String, ExactRatio>>,
    cutting_speeds: Option<Vec<ExactRatio>>,
}

/// Take `work` from the time that the levels have left, in their order, each at its own speed if `speeds` are given. `each` gets
/// a level and the part of the work it does. The answer is the time spent, or `None` if the levels have too little.
fn spend_level_time(
    levels: &mut [(usize, ExactRatio)],
    work: &ExactRatio,
    speeds: Option<&[ExactRatio]>,
    mut each: impl FnMut(usize, &ExactRatio) -> Result<(), DataError>,
) -> Result<Option<ExactRatio>, DataError> {
    let mut left = work.clone();
    let mut spent = zero();
    for (level, available) in levels {
        let speed = speeds.map(|speeds| &speeds[*level]);
        let able = speed.map_or_else(|| available.clone(), |speed| &*available * speed);
        let part = left.clone().min(able);
        if part <= zero() {
            continue;
        }
        each(*level, &part)?;
        left -= &part;
        let time = speed.map_or_else(|| part.clone(), |speed| &part / speed);
        *available -= &time;
        spent += time;
        if left == zero() {
            break;
        }
    }
    Ok((left == zero()).then_some(spent))
}

impl OutputAttribution {
    pub(super) fn new(
        methods: usize,
        levels: usize,
        cutting_speeds: Option<&[ExactRatio]>,
    ) -> Self {
        Self {
            remaining: vec![Vec::new(); methods],
            outputs: vec![BTreeMap::new(); levels],
            cuts: vec![BTreeMap::new(); levels],
            cutting_speeds: cutting_speeds.map(<[ExactRatio]>::to_vec),
        }
    }

    /// The cutting that the levels of a method can still do, if any level is slowed.
    pub(super) fn cutting_capacity(&self, method: usize) -> Option<ExactRatio> {
        self.cutting_speeds.as_ref().map(|speeds| {
            self.remaining[method]
                .iter()
                .fold(zero(), |sum, (level, days)| sum + days * &speeds[*level])
        })
    }

    /// Give the levels what a cut made, and take their time for it. The answer is that time.
    pub(super) fn assign_cut(
        &mut self,
        method: usize,
        cut: &ExactRatio,
        before: &BTreeMap<String, ExactRatio>,
        after: &BTreeMap<String, ExactRatio>,
    ) -> Result<ExactRatio, DataError> {
        if cut <= &zero() {
            return Ok(zero());
        }
        let (outputs, cuts) = (&mut self.outputs, &mut self.cuts);
        spend_level_time(
            &mut self.remaining[method],
            cut,
            self.cutting_speeds.as_deref(),
            |level, part| {
                let share = part / cut;
                for (id, amount) in after {
                    let made = amount - before.get(id).cloned().unwrap_or_else(zero);
                    if made <= zero() {
                        continue;
                    }
                    let units = made * &share / BigInt::from(1000);
                    *cuts[level].entry(id.clone()).or_insert_with(zero) += &units;
                    *outputs[level].entry(id.clone()).or_insert_with(zero) += units;
                }
                Ok(())
            },
        )?
        .ok_or_else(|| missing_data("recipe.output".into(), "cutting exceeds level capacity"))
    }

    pub(super) fn assign(
        &mut self,
        method: usize,
        work: &ExactRatio,
        before: &BTreeMap<String, ExactRatio>,
        after: &BTreeMap<String, ExactRatio>,
    ) -> Result<(), DataError> {
        if work <= &zero() {
            return Ok(());
        }
        let outputs = &mut self.outputs;
        spend_level_time(&mut self.remaining[method], work, None, |level, part| {
            let share = part / work;
            for (id, amount) in after {
                let delta = amount - before.get(id).cloned().unwrap_or_else(zero);
                if delta < zero() {
                    return Err(missing_data("recipe.output".into(), "output decreased"));
                }
                *outputs[level].entry(id.clone()).or_insert_with(zero) +=
                    delta * &share / BigInt::from(1000);
            }
            Ok(())
        })?
        .ok_or_else(|| missing_data("recipe.output".into(), "work exceeds level capacity"))?;
        Ok(())
    }
}

impl ForecastTrace {
    pub(super) fn new(
        rules: &Rules,
        definition: &BuildingType,
        building: &BuildingState,
        month_days: u64,
        factors: &BTreeMap<String, ExactRatio>,
    ) -> Result<Self, DataError> {
        let mut remaining = vec![Vec::new(); definition.methods.len()];
        for (method_index, method) in definition.methods.iter().enumerate() {
            let Some(producer) = method.producer.as_deref() else {
                continue;
            };
            let Some(job) = method.jobs.iter().find(|job| job.id == producer) else {
                continue;
            };
            // A strength-scaled crew's production days run above the nominal ones by its pool's factor (CK-459 §2.4).
            let capacity =
                ExactRatio::from_integer(BigInt::from(job.places) * BigInt::from(month_days))
                    * factors.get(producer).cloned().unwrap_or(ExactRatio::ONE);
            let mut records = building
                .level_records
                .iter()
                .enumerate()
                .filter(|(_, record)| record.method as usize == method_index)
                .collect::<Vec<_>>();
            records.sort_by_key(|(index, record)| (record.paused, *index));
            remaining[method_index] = records
                .into_iter()
                .map(|(index, _)| (index, capacity.clone()))
                .collect();
        }
        Ok(Self {
            room_milli: crate::workshop_store::forecast_room(rules, definition, building)?,
            cutting_speeds: None,
            remaining,
            values: vec![zero(); building.level_records.len()],
            old_pantry: rules
                .goods
                .iter()
                .map(|good| {
                    let whole = building
                        .recipe_state
                        .pantry_milli
                        .get(&good.id)
                        .copied()
                        .unwrap_or(0);
                    Ok(ExactRatio::from(whole)
                        + fraction_value(building.recipe_state.pantry_fractions.get(&good.id))?)
                })
                .collect::<Result<Vec<_>, DataError>>()?,
            fresh_pantry: vec![zero(); rules.goods.len()],
            last_fresh: vec![None; rules.goods.len()],
        })
    }

    pub(super) fn consume(
        &mut self,
        method: usize,
        work: &ExactRatio,
        output: &ExactRatio,
        debit: &ExactRatio,
    ) -> Result<Option<usize>, DataError> {
        self.take(method, work, None, &(output - debit))
    }

    /// Value a cut of `work` by the levels that do it, each at its own speed (CK-783).
    pub(super) fn consume_cut(
        &mut self,
        method: usize,
        work: &ExactRatio,
        output: &ExactRatio,
        debit: &ExactRatio,
    ) -> Result<Option<usize>, DataError> {
        let speeds = self.cutting_speeds.take();
        let last = self.take(method, work, speeds.as_deref(), &(output - debit));
        self.cutting_speeds = speeds;
        last
    }

    fn take(
        &mut self,
        method: usize,
        work: &ExactRatio,
        speeds: Option<&[ExactRatio]>,
        value: &ExactRatio,
    ) -> Result<Option<usize>, DataError> {
        if work <= &zero() {
            return Ok(None);
        }
        let mut last = None;
        let values = &mut self.values;
        spend_level_time(&mut self.remaining[method], work, speeds, |level, part| {
            values[level] += value * (part / work);
            last = Some(level);
            Ok(())
        })?
        .ok_or_else(|| missing_data("recipe.forecast".into(), "work exceeds standing capacity"))?;
        Ok(last)
    }

    pub(super) fn finish(mut self, prices: &[u64]) -> Vec<ExactRatio> {
        for (good, remainder) in self.fresh_pantry.into_iter().enumerate() {
            if let Some(index) = self.last_fresh[good] {
                self.values[index] -= remainder * BigInt::from(prices[good]) / BigInt::from(1000);
            }
        }
        self.values
    }
}

// Make an earlier herd lot available to later ranked stock recipes in the forecast.
fn stage_forecast_lot(
    rules: &Rules,
    building: &mut BuildingState,
    before: &BTreeMap<String, ExactRatio>,
    after: &BTreeMap<String, ExactRatio>,
    internal_stock: &mut [ExactRatio],
    mut trace: Option<&mut ForecastTrace>,
) -> Result<(), DataError> {
    for (id, amount) in after {
        let delta = amount - before.get(id).cloned().unwrap_or_else(zero);
        if delta <= zero() {
            continue;
        }
        let good = rules
            .goods
            .iter()
            .position(|good| &good.id == id)
            .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown herd output"))?;
        let stored = ExactRatio::from_integer(
            building
                .recipe_state
                .pantry_milli
                .get(id)
                .copied()
                .unwrap_or(0)
                .into(),
        ) + fraction_value(building.recipe_state.pantry_fractions.get(id))?
            + &delta;
        let (whole, fraction) = split_fraction(&stored)?;
        building.recipe_state.pantry_milli.insert(id.clone(), whole);
        if let Some(fraction) = fraction {
            building
                .recipe_state
                .pantry_fractions
                .insert(id.clone(), fraction);
        } else {
            building.recipe_state.pantry_fractions.remove(id);
        }
        internal_stock[good] += &delta;
        if let Some(trace) = trace.as_deref_mut() {
            trace.fresh_pantry[good] += delta;
        }
    }
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "A pooled recipe settles work, stocks, output and forecast accounting together."
)]
pub(super) fn settle_batch_method(
    rules: &Rules,
    method: &crate::Method,
    method_index: usize,
    building: &mut BuildingState,
    month: u8,
    prices: &[u64],
    capacity: &mut ExactRatio,
    made: &mut BTreeMap<String, ExactRatio>,
    opened: &mut [u64],
    mut trace: Option<&mut ForecastTrace>,
    mut output_attribution: Option<&mut OutputAttribution>,
    head_months: &mut [ExactRatio],
    mut milk_made: Option<&mut [ExactRatio]>,
    slaughter: &mut [u64],
    soft_limits: &[Option<u64>],
    mut business_surplus: Option<&mut [u64]>,
    mut internal_consumed: Option<&mut [ExactRatio]>,
    mut salting: Option<&mut crate::salting::Forecast>,
) -> Result<(), DataError> {
    let salts = crate::salting::salts(method);
    let mut order = method
        .recipes
        .iter()
        .map(|item| {
            let mut value = priced_outputs(rules, prices, &item.outputs_milli)?;
            if matches!(item.input, RecipeInput::Milk(_)) {
                let share = item
                    .season
                    .as_ref()
                    .map_or(Some(1000_u64), |season| {
                        rules
                            .seasons
                            .get(season)
                            .and_then(|shares| shares.get(usize::from(month - 1)))
                            .copied()
                            .map(u64::from)
                    })
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown milk season"))?;
                value *= ExactRatio::from_signed(i128::from(share), 1000);
            }
            Ok((item, value))
        })
        .collect::<Result<Vec<_>, DataError>>()?;
    order.sort_by(|(a, av), (b, bv)| {
        (bv * BigInt::from(a.work_milli)).cmp(&(av * BigInt::from(b.work_milli)))
    });
    let mut internal_stock = vec![zero(); rules.goods.len()];
    if !made.is_empty() {
        stage_forecast_lot(
            rules,
            building,
            &BTreeMap::new(),
            made,
            &mut internal_stock,
            trace.as_deref_mut(),
        )?;
    }
    let mixed_milk = method
        .recipes
        .iter()
        .any(|item| matches!(item.input, RecipeInput::Milk(_)));
    let mixed_herd = method
        .recipes
        .iter()
        .any(|item| matches!(item.input, RecipeInput::Milk(_) | RecipeInput::Butcher(_)));
    for pass in 0..if mixed_herd { 2 } else { 1 } {
        for (item, _) in &order {
            if *capacity <= zero() {
                break;
            }
            if item.season.as_ref().is_some_and(|season| {
                rules
                    .seasons
                    .get(season)
                    .and_then(|shares| shares.get(usize::from(month - 1)))
                    .copied()
                    .unwrap_or(0)
                    == 0
            }) {
                continue;
            }
            if let RecipeInput::Milk(animal) = &item.input {
                if !mixed_milk
                    || pass != 0
                    || !building
                        .recipe_state
                        .culture
                        .as_deref()
                        .is_some_and(|culture| rules.peoples.milks(culture, animal))
                {
                    continue;
                }
                let index = rules
                    .herd_species
                    .iter()
                    .position(|species| species.animal == *animal)
                    .ok_or_else(|| {
                        missing_data("recipe.forecast".into(), "unknown milk species")
                    })?;
                let work_per_head = ExactRatio::new(
                    item.work_milli.into(),
                    BigInt::from(1000) * BigInt::from(item.input_units),
                );
                let amount = (&*capacity / &work_per_head).min(head_months[index].clone());
                if amount <= zero() {
                    continue;
                }
                let share = item
                    .season
                    .as_ref()
                    .map_or(Some(1000_u64), |season| {
                        rules
                            .seasons
                            .get(season)
                            .and_then(|shares| shares.get(usize::from(month - 1)))
                            .copied()
                            .map(u64::from)
                    })
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown milk season"))?;
                let before = made.clone();
                let condition = building.recipe_state.conditions.points(index);
                let giving = crate::herd_condition::milk_share(&amount, condition);
                credit_recipe_amount(made, item, &giving, share);
                let work = &amount * &work_per_head;
                if let Some(attribution) = output_attribution.as_deref_mut() {
                    attribution.assign(method_index, &work, &before, made)?;
                }
                let mut value = zero();
                for (id, after) in made.iter() {
                    let delta = after - before.get(id).cloned().unwrap_or_else(zero);
                    if delta <= zero() {
                        continue;
                    }
                    let good = rules
                        .goods
                        .iter()
                        .position(|good| &good.id == id)
                        .ok_or_else(|| {
                            missing_data("recipe.forecast".into(), "unknown milk output")
                        })?;
                    value += &delta * BigInt::from(prices[good]) / BigInt::from(1000);
                    let stored = ExactRatio::from_integer(
                        building
                            .recipe_state
                            .pantry_milli
                            .get(id)
                            .copied()
                            .unwrap_or(0)
                            .into(),
                    ) + fraction_value(
                        building.recipe_state.pantry_fractions.get(id),
                    )? + &delta;
                    let (whole, fraction) = split_fraction(&stored)?;
                    building.recipe_state.pantry_milli.insert(id.clone(), whole);
                    if let Some(fraction) = fraction {
                        building
                            .recipe_state
                            .pantry_fractions
                            .insert(id.clone(), fraction);
                    } else {
                        building.recipe_state.pantry_fractions.remove(id);
                    }
                    internal_stock[good] += &delta;
                    if let Some(trace) = trace.as_deref_mut() {
                        trace.fresh_pantry[good] += &delta;
                    }
                    if let Some(milk) = milk_made.as_deref_mut() {
                        milk[good] += &delta / BigInt::from(1000);
                    }
                }
                if let Some(trace) = trace.as_deref_mut() {
                    trace.consume(method_index, &work, &value, &zero())?;
                }
                head_months[index] -= &amount;
                *capacity -= work;
                continue;
            }
            if let RecipeInput::Butcher(animal) = &item.input {
                if pass != 0
                    || !building
                        .recipe_state
                        .culture
                        .as_deref()
                        .is_some_and(|culture| rules.peoples.eats(culture, animal))
                {
                    continue;
                }
                let species = rules
                    .herd_species
                    .iter()
                    .position(|species| species.animal == *animal)
                    .ok_or_else(|| {
                        missing_data("recipe.forecast".into(), "unknown butcher species")
                    })?;
                let animal_good = rules
                    .goods
                    .iter()
                    .position(|good| good.id == *animal)
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown animal good"))?;
                let condition = building.recipe_state.conditions.points(species);
                let gives =
                    crate::herd_condition::carcass_milli(rules, &item.outputs_milli, condition);
                let alive = crate::herd_condition::worth(prices[animal_good], condition);
                let output_value = priced_outputs(rules, prices, &gives)?;
                if output_value <= ExactRatio::from(alive) {
                    continue;
                }
                let work_per_head = ExactRatio::new(
                    item.work_milli.into(),
                    BigInt::from(1000) * BigInt::from(item.input_units),
                );
                let line = herd_standard_level(rules, soft_limits[species].unwrap_or(0));
                while *capacity > zero()
                    && building.herds[species] > 0
                    && business_surplus.as_ref().map_or_else(
                        || building.herds[species] > line,
                        |surplus| surplus[species] > 0,
                    )
                {
                    let mut taken = 0;
                    if let Some(surplus) = business_surplus.as_deref_mut() {
                        surplus[species] -= 1;
                    } else {
                        let heads = building.herds[species];
                        if let Some(total) = building.recipe_state.fleece.get_mut(animal) {
                            taken = crate::herd::fleece_share(*total, heads, 1)?;
                            *total -= taken;
                        }
                        building.herds[species] -= 1;
                        head_months[species] = head_months[species]
                            .clone()
                            .min(ExactRatio::from(building.herds[species]));
                    }
                    slaughter[species] = slaughter[species].checked_add(1).ok_or_else(|| {
                        missing_data("recipe.forecast".into(), "slaughter overflow")
                    })?;
                    let mut carcass = WorkInHand {
                        species: animal.clone(),
                        work_milli: item.work_milli,
                        outputs_milli: gives.clone(),
                        ..WorkInHand::default()
                    };
                    if let Some(definition) =
                        rules.buildings.iter().find(|kind| kind.id == building.kind)
                    {
                        crate::daily_recipe::add_fleece(definition, &mut carcass, taken)?;
                    }
                    let output_value = if taken == 0 {
                        output_value.clone()
                    } else {
                        carcass_value(rules, prices, &carcass)?
                    };
                    let before = made.clone();
                    let spent = cut_carcass(
                        &mut carcass,
                        method_index,
                        capacity,
                        made,
                        output_attribution.as_deref_mut(),
                    )?;
                    stage_forecast_lot(
                        rules,
                        building,
                        &before,
                        made,
                        &mut internal_stock,
                        trace.as_deref_mut(),
                    )?;
                    if let Some(trace) = trace.as_deref_mut() {
                        let fraction = &spent / &work_per_head;
                        let price = ExactRatio::from(alive);
                        let last = trace.consume_cut(
                            method_index,
                            &spent,
                            &(&output_value * &fraction),
                            &(&price * &fraction),
                        )?;
                        if (carcass.work_milli > 0 || carcass.work_fraction.is_some())
                            && let Some(last) = last
                        {
                            trace.values[last] -= price * (ExactRatio::ONE - fraction);
                        }
                    }
                    if carcass.work_milli > 0 || carcass.work_fraction.is_some() {
                        building
                            .recipe_state
                            .work_in_hand
                            .insert(method.id.clone(), carcass);
                        break;
                    }
                }
                continue;
            }
            if matches!(item.input, RecipeInput::Shear(_)) {
                return Err(missing_data(
                    "recipe.forecast".into(),
                    "shearing cannot share a method",
                ));
            }
            // A method that burns only what the homes leave stands still when nobody has asked them, or one is short (CK-809).
            if method.fuel_after_homes && building.recipe_state.spare_fuel.is_none() {
                continue;
            }
            let mut available = Vec::with_capacity(rules.goods.len());
            for (index, good) in rules.goods.iter().enumerate() {
                let pantry = building
                    .recipe_state
                    .pantry_milli
                    .get(&good.id)
                    .copied()
                    .unwrap_or(0);
                let units = building.stock[index]
                    .checked_mul(1000)
                    .and_then(|value| value.checked_add(pantry))
                    .ok_or_else(|| {
                        missing_data("recipe.batch".into(), "available input overflow")
                    })?;
                available.push(units);
            }
            if let Some(spare) = &building.recipe_state.spare_fuel
                && method.fuel_after_homes
            {
                available = crate::fuel::after_homes::within_spare_for(
                    rules,
                    spare,
                    building.recipe_state.spare_tallow.as_ref(),
                    method,
                    item,
                    prices,
                    &available,
                );
            }
            // A workshop stops when its own store is full of its main good (CK-657).
            let main = crate::workshop_store::main_good(rules, item);
            // Salting goes at the speed of the tools, and no further than the place wants (CK-835).
            let mut limit = output_attribution
                .as_deref()
                .filter(|_| salts)
                .and_then(|attribution| attribution.cutting_capacity(method_index))
                .unwrap_or_else(|| capacity.clone());
            if salts
                && let Some(batches) = salting.as_deref().and_then(|room| room.batches_left(item))
            {
                limit =
                    limit.min(batches * ExactRatio::from_signed(i128::from(item.work_milli), 1000));
                if limit <= zero() {
                    continue;
                }
            }
            if let Some((good, milli)) = main
                && let Some(room) = trace.as_deref().and_then(|t| t.room_milli.get(&good))
            {
                limit = limit.min(
                    room / ExactRatio::from(milli)
                        * ExactRatio::from_signed(i128::from(item.work_milli), 1000),
                );
            }
            let plan =
                crate::recipe_batch::plan_recipe(rules, prices, method, item, &available, &limit)?;
            if plan.inputs.batches == zero() {
                continue;
            }
            if let Some((good, milli)) = main
                && let Some(room) = trace
                    .as_deref_mut()
                    .and_then(|trace| trace.room_milli.get_mut(&good))
            {
                *room -= &plan.inputs.batches * ExactRatio::from(milli);
            }
            let mut debit_value = zero();
            let mut fresh_goods = Vec::new();
            for (index, &debit) in plan
                .inputs
                .debit_milli
                .iter()
                .enumerate()
                .filter(|(_, debit)| **debit > 0)
            {
                let own = method.fuel_after_homes && crate::fuel::is_home_fuel(&rules.goods[index]);
                let taken = debit;
                if let Some(spare) = &mut building.recipe_state.spare_fuel {
                    crate::fuel::after_homes::spend(spare, index, debit, own);
                }
                crate::fuel::after_homes::spend_tallow(
                    building.recipe_state.spare_tallow.as_mut(),
                    index,
                    debit,
                    method.fuel_after_homes,
                );
                let id = &rules.goods[index].id;
                let old = ExactRatio::from_integer(
                    building
                        .recipe_state
                        .pantry_milli
                        .get(id)
                        .copied()
                        .unwrap_or(0)
                        .into(),
                ) + fraction_value(building.recipe_state.pantry_fractions.get(id))?;
                let debit = ExactRatio::from(debit);
                let from_pantry = old.clone().min(debit.clone());
                let from_stock = &debit - &from_pantry;
                let old_noninternal = &old - &internal_stock[index];
                let internal_used = (&from_pantry - old_noninternal).max(zero());
                internal_stock[index] -= &internal_used;
                let made_here = u64::try_from(internal_used.floor().to_integer())
                    .map_err(|_| missing_data("recipe.batch".into(), "own fuel overflow"))?;
                if let Some(consumed) = internal_consumed.as_deref_mut() {
                    consumed[index] += &internal_used;
                }
                let units = u64::try_from((&from_stock / BigInt::from(1000)).ceil().to_integer())
                    .map_err(|_| missing_data("recipe.batch".into(), "opening overflow"))?;
                building.stock[index] = building.stock[index]
                    .checked_sub(units)
                    .ok_or_else(|| missing_data("recipe.batch".into(), "stock underflow"))?;
                opened[index] = opened[index]
                    .checked_add(units)
                    .ok_or_else(|| missing_data("recipe.batch".into(), "opening overflow"))?;
                if let Some(tallow) = &mut building.recipe_state.spare_tallow
                    && method.fuel_after_homes
                    && usize::try_from(tallow.good).ok() == Some(index)
                {
                    tallow.opened = tallow.opened.checked_add(units).ok_or_else(|| {
                        missing_data("recipe.batch".into(), "opened tallow overflow")
                    })?;
                }
                // A look pays for spare fuel by what is burnt of it (CK-809).
                let by_use = if let Some(spare) = &mut building.recipe_state.spare_fuel {
                    let taken = crate::fuel::after_homes::Taken {
                        opened: u64::try_from(old.floor().to_integer()).map_err(|_| {
                            missing_data("recipe.batch".into(), "opened fuel overflow")
                        })?,
                        milli: taken,
                        units,
                        internal: made_here,
                    };
                    crate::fuel::after_homes::reckon(spare, index, taken, own)?
                } else {
                    0
                };
                if let Some(trace) = trace.as_deref_mut() {
                    let previous = trace.old_pantry[index].clone().min(from_pantry.clone());
                    trace.old_pantry[index] -= &previous;
                    let newly_used = &from_pantry - previous + &from_stock;
                    let opened_milli = ExactRatio::from_integer(BigInt::from(units) * 1000);
                    if own {
                        // It pays for all it burns; the rest of what it opens stays free for others to pay by use.
                        trace.fresh_pantry[index] -= &newly_used - &from_stock;
                        trace.old_pantry[index] += opened_milli - &from_stock;
                        debit_value += &debit * BigInt::from(prices[index]) / BigInt::from(1000);
                    } else {
                        trace.fresh_pantry[index] += opened_milli;
                        trace.fresh_pantry[index] -= &newly_used;
                        debit_value += (&newly_used + ExactRatio::from(by_use))
                            * BigInt::from(prices[index])
                            / BigInt::from(1000);
                        if newly_used > zero() || units > 0 {
                            fresh_goods.push(index);
                        }
                    }
                    if trace.fresh_pantry[index] < zero() {
                        return Err(missing_data("recipe.forecast".into(), "pantry underflow"));
                    }
                }
                let remaining = old + BigInt::from(units) * 1000 - debit;
                let (whole, fraction) = split_fraction(&remaining)?;
                building.recipe_state.pantry_milli.insert(id.clone(), whole);
                if let Some(fraction) = fraction {
                    building
                        .recipe_state
                        .pantry_fractions
                        .insert(id.clone(), fraction);
                } else {
                    building.recipe_state.pantry_fractions.remove(id);
                }
            }
            let work =
                &plan.inputs.batches * ExactRatio::from_signed(i128::from(item.work_milli), 1000);
            let mut time = work.clone();
            if salts && let Some(room) = salting.as_deref_mut() {
                room.make(item, &plan.inputs.batches);
            }
            let prior = output_attribution.as_ref().map(|_| made.clone());
            let mut output_value = zero();
            for (id, amount) in &plan.outputs {
                let good = rules
                    .goods
                    .iter()
                    .position(|good| &good.id == id)
                    .ok_or_else(|| missing_data("recipe.batch".into(), "unknown output"))?;
                output_value += amount * BigInt::from(prices[good]);
                *made.entry(id.clone()).or_insert_with(zero) += amount * BigInt::from(1000);
            }
            if let (Some(attribution), Some(prior)) = (output_attribution.as_deref_mut(), prior) {
                if salts {
                    time = attribution.assign_cut(method_index, &work, &prior, made)?;
                } else {
                    attribution.assign(method_index, &work, &prior, made)?;
                }
            }
            if let Some(trace) = trace.as_deref_mut() {
                let last = if salts {
                    trace.consume_cut(method_index, &work, &output_value, &debit_value)?
                } else {
                    trace.consume(method_index, &work, &output_value, &debit_value)?
                };
                for good in fresh_goods {
                    trace.last_fresh[good] = last;
                }
            }
            *capacity -= time;
        }
    }
    // Output that processing did not consume is routed once by the caller,
    // so remove the temporary copy from the projected pantry.
    for (good, amount) in internal_stock.into_iter().enumerate() {
        if amount == zero() {
            continue;
        }
        let id = &rules.goods[good].id;
        let stored = ExactRatio::from_integer(
            building
                .recipe_state
                .pantry_milli
                .get(id)
                .copied()
                .unwrap_or(0)
                .into(),
        ) + fraction_value(building.recipe_state.pantry_fractions.get(id))?
            - &amount;
        let (whole, fraction) = split_fraction(&stored)?;
        if whole == 0 {
            building.recipe_state.pantry_milli.remove(id);
        } else {
            building.recipe_state.pantry_milli.insert(id.clone(), whole);
        }
        if let Some(fraction) = fraction {
            building
                .recipe_state
                .pantry_fractions
                .insert(id.clone(), fraction);
        } else {
            building.recipe_state.pantry_fractions.remove(id);
        }
        if let Some(trace) = trace.as_deref_mut() {
            trace.fresh_pantry[good] -= amount;
        }
    }
    Ok(())
}
