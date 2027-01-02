//! Annual supply plans, repair reservations, and spoilage-aware orders.

use super::{
    Alternative, Assignment, BigInt, Choice, DataError, ExactRatio, Input, Purpose, RecipeLot,
    Rules, StockPlan, annual_targets_parts, annual_work_tools, assign, boat_purposes, group,
    missing_data, order, recipe,
};

pub(super) fn building_members(
    rules: &Rules,
    prices: &[u64],
    class: &str,
) -> Result<Vec<(usize, ExactRatio)>, DataError> {
    Ok(
        crate::building_condition::building_class_ranking_with_supply(rules, prices, class)?
            .into_iter()
            .map(|(index, supply)| (index, ExactRatio::from_unsigned(supply, 1000)))
            .collect(),
    )
}

/// Credit the backed repair reserve to its repair class before computing wants.
/// The supplied building is an inventory view whose reserved stock was already
/// removed; `physical` retains the saved reserve and intent.
///
/// # Errors
/// Returns an error for a reserve that does not fit the goods.
pub fn credit_repair_reserve(
    rules: &Rules,
    view: &mut crate::BuildingState,
    physical: &crate::BuildingState,
) -> Result<(), DataError> {
    let Some(intent) = &mut view.condition.repair_intent else {
        return Ok(());
    };
    let Some(goods) = physical
        .condition
        .repair_reserve
        .get(&crate::building_condition::RepairSource::Building)
    else {
        return Ok(());
    };
    for (&index, lot) in goods {
        let good = rules
            .goods
            .get(
                usize::try_from(index)
                    .map_err(|_| missing_data("supply.repair".into(), "good index overflow"))?,
            )
            .ok_or_else(|| missing_data("supply.repair".into(), "unknown reserved good"))?;
        for (class, target) in &mut intent.remaining_materials {
            let supply = crate::building_condition::building_class_supply(rules, good, class);
            if supply == 0 {
                continue;
            }
            let credit =
                ExactRatio::new(BigInt::from(lot.reserved_milli) * supply, 1_000_000.into());
            target.0 = (target.0.clone() - credit).max(ExactRatio::default());
        }
    }
    Ok(())
}

pub(super) fn repair_daily_use(
    amount: &ExactRatio,
    condition: &crate::building_condition::StructuralCondition,
    intent: &crate::building_condition::RepairIntent,
) -> Option<ExactRatio> {
    let gap = ExactRatio::from(intent.target)
        - ExactRatio::from(condition.value)
        - &condition.recovery_carry;
    if gap <= ExactRatio::ZERO {
        return None;
    }
    Some(amount * gap.clone().min(ExactRatio::from(6_000)) / gap / BigInt::from(30))
}

/// Plan an already-unlocked order view with the physical repair reservation credited first.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn plan_order_view_with_reserve(
    rules: &Rules,
    view: &crate::BuildingState,
    physical: &crate::BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<StockPlan, DataError> {
    let definition = rules
        .building_def(&view.kind)
        .ok_or_else(|| missing_data("supply.repair".into(), "unknown building"))?;
    let (targets, recipe_count) = order_purposes(rules, definition, view, physical, year, prices)?;
    let groups = group::groups(rules, definition, view, year, prices)?;
    grouped_plan(rules, view, prices, &targets, &groups, recipe_count)
}

/// What upkeep and repairs take of the order view's stock, and still lack, when everything it holds serves them first (CK-658).
///
/// The planner gives stock to the recipes first, so a building that also works with a repair good would lack it for repairs until
/// its whole year of work was in store.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn repairs_first(
    rules: &Rules,
    view: &crate::BuildingState,
    physical: &crate::BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<StockPlan, DataError> {
    let definition = rules
        .building_def(&view.kind)
        .ok_or_else(|| missing_data("supply.repair".into(), "unknown building"))?;
    let purposes = super::targets::building_class_purposes_only(
        rules, definition, view, physical, year, prices,
    )?;
    plan_stock(rules, view, prices, &purposes)
}

/// The class of goods that its work wears out as tools.
const TOOLS: &str = "tools";

/// The tools that work wears out, as the input that its plan buys them for.
fn tools() -> Input {
    Input::Class {
        id: TOOLS.into(),
        quality: std::collections::BTreeMap::new(),
    }
}

/// The good that a building's plan would buy as a tool at these prices, and how many tools a unit of it is.
///
/// # Errors
/// Returns an error for prices that do not fit the goods.
pub fn work_tool(rules: &Rules, prices: &[u64]) -> Result<Option<(usize, ExactRatio)>, DataError> {
    let members = group::members(rules, prices, &tools())?;
    Ok(members.into_iter().next())
}

/// The whole units of the `tool` that the building lacks for thirty days of work at full staffing, or none while it has a whole one
/// (CK-833). What it has opened counts, after the needs that come before its tools. The `view` is what repairs may use of its stock.
///
/// # Errors
/// Returns an error for invalid rules, records, prices or dimensions.
pub fn month_of_work_tools(
    rules: &Rules,
    view: &crate::BuildingState,
    physical: &crate::BuildingState,
    year: u16,
    prices: &[u64],
    (tool, supply): (usize, &ExactRatio),
) -> Result<u64, DataError> {
    if view.stock[tool] > 0 {
        return Ok(0);
    }
    let definition = rules
        .building_def(&view.kind)
        .ok_or_else(|| missing_data("supply.tools".into(), "unknown building"))?;
    let days = if ck_sim::is_leap_year(year.max(1)) {
        366
    } else {
        365
    };
    let month = annual_work_tools(definition, view)? * ExactRatio::from_signed(30, days);
    if month == ExactRatio::ZERO {
        return Ok(0);
    }
    let mut opened = opened_goods(rules, view)?;
    if opened[tool] > ExactRatio::ZERO {
        let (purposes, recipes) = order_purposes(rules, definition, view, physical, year, prices)?;
        let before = purposes
            .iter()
            .skip(recipes)
            .take_while(|purpose| !matches!(&purpose.input, Input::Class { id, .. } if id == TOOLS))
            .count();
        let mut stock = view.stock.clone();
        let earlier = &purposes[..recipes + before];
        assign(rules, prices, &mut stock, &mut opened, earlier)?;
    }
    let missing = (month - &opened[tool] * supply).max(ExactRatio::ZERO);
    u64::try_from((missing / supply).ceil().to_integer())
        .map_err(|_| missing_data("supply.tools".into(), "quantity overflow"))
}

/// The purposes an order view buys for, recipes first, and how many of them are recipes.
fn order_purposes(
    rules: &Rules,
    definition: &crate::BuildingType,
    view: &crate::BuildingState,
    physical: &crate::BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<(Vec<Purpose>, usize), DataError> {
    let (mut targets, upkeep) = annual_targets_parts(rules, definition, view, year, prices)?;
    let recipe_count = targets.len();
    targets.extend(upkeep);
    targets.extend(boat_purposes(rules, view)?);
    if let (Some(intent), Some(reserve)) = (
        physical.condition.repair_intent.as_ref(),
        physical
            .condition
            .repair_reserve
            .get(&crate::building_condition::RepairSource::Building),
    ) {
        for purpose in &mut targets {
            let Input::BuildingClass(class) = &purpose.input else {
                continue;
            };
            if purpose.daily_use.is_none() {
                continue;
            }
            let Some(original) = intent.remaining_materials.get(class) else {
                continue;
            };
            purpose.daily_use = repair_daily_use(&original.0, &physical.condition, intent);
            for (&index, lot) in reserve {
                let index = usize::try_from(index)
                    .map_err(|_| missing_data("supply.repair".into(), "good index overflow"))?;
                let item = rules
                    .goods
                    .get(index)
                    .ok_or_else(|| missing_data("supply.repair".into(), "unknown reserved good"))?;
                if crate::building_condition::building_class_supply(rules, item, class) != 0 {
                    purpose.backed.insert(
                        index,
                        ExactRatio::from_signed(i128::from(lot.reserved_milli), 1_000),
                    );
                }
            }
        }
    }
    Ok((targets, recipe_count))
}

/// What a building has opened of each good, in units.
pub(super) fn opened_goods(
    rules: &Rules,
    building: &crate::BuildingState,
) -> Result<Vec<ExactRatio>, DataError> {
    let state = &building.recipe_state;
    let opened = rules.goods.iter().map(|good| {
        let whole = state.pantry_milli.get(&good.id).copied().unwrap_or(0);
        let fraction = recipe::fraction_value(state.pantry_fractions.get(&good.id))?;
        Ok((ExactRatio::from(whole) + fraction) / BigInt::from(1000))
    });
    opened.collect()
}

/// What a plan orders as it is formed.
struct Ordered {
    wants: Vec<u64>,
    choices: Vec<Choice>,
    lots: Vec<RecipeLot>,
}

impl Ordered {
    fn new(rules: &Rules) -> Self {
        Self {
            wants: vec![0; rules.goods.len()],
            choices: Vec::new(),
            lots: Vec::new(),
        }
    }

    fn want(&mut self, good: usize, units: u64) -> Result<(), DataError> {
        self.wants[good] = self.wants[good]
            .checked_add(units)
            .ok_or_else(|| missing_data("supply.plan".into(), "want overflow"))?;
        Ok(())
    }

    /// Orders what a purpose lacks and keeps what it is for.
    fn add(
        &mut self,
        rules: &Rules,
        building: &crate::BuildingState,
        prices: &[u64],
        purpose: &Purpose,
        assignment: Assignment,
    ) -> Result<(), DataError> {
        let lots = order_lots(rules, building, prices, purpose, &assignment)?;
        let choice = choice(rules, prices, purpose, assignment, &lots)?;
        for &(good, units) in &lots {
            self.want(good, units)?;
        }
        if choice.is_none() && !purpose.makes.is_empty() {
            self.lots
                .extend(lots.into_iter().map(|(good, units)| RecipeLot {
                    good,
                    units,
                    makes: purpose.makes.clone(),
                }));
        }
        self.choices.extend(choice);
        Ok(())
    }

    /// Leaves out a choice between a group's recipes that has a good in common with any other choice of the building (CK-813). Its lots
    /// are then ordinary ones.
    fn keep_apart(&mut self, of_groups: Vec<(usize, Vec<RecipeLot>)>) {
        let choices = &self.choices;
        let overlap = |a: &Choice, b: &Choice| {
            let mut goods = a.members.iter().map(|member| member.good);
            goods.any(|good| b.members.iter().any(|member| member.good == good))
        };
        let mut left_out = vec![false; choices.len()];
        for (at, lots) in of_groups {
            let mut others = (0..choices.len()).filter(|&other| other != at);
            if others.any(|other| overlap(&choices[at], &choices[other])) {
                left_out[at] = true;
                self.lots.extend(lots);
            }
        }
        let mut left_out = left_out.into_iter();
        self.choices.retain(|_| !left_out.next().unwrap_or(false));
    }
}

/// Assign annual purposes once, then form whole wants.
///
/// # Errors
/// Returns an error for inconsistent dimensions, invalid pantry data or overflow.
pub fn plan_stock(
    rules: &Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    purposes: &[Purpose],
) -> Result<StockPlan, DataError> {
    if building.stock.len() != rules.goods.len() {
        return Err(missing_data(
            "supply.plan".into(),
            "stock dimensions differ",
        ));
    }
    let mut stock = building.stock.clone();
    let mut pantry = opened_goods(rules, building)?;
    let assigned = assign(rules, prices, &mut stock, &mut pantry, purposes)?;
    let mut ordered = Ordered::new(rules);
    for (purpose, assignment) in purposes.iter().zip(assigned) {
        ordered.add(rules, building, prices, purpose, assignment)?;
    }
    let protected = building
        .stock
        .iter()
        .zip(stock)
        .map(|(&held, free)| held - free)
        .collect();
    Ok(StockPlan {
        protected,
        wants: ordered.wants,
        choices: ordered.choices,
        lots: ordered.lots,
    })
}

pub(super) fn grouped_plan(
    rules: &Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    purposes: &[Purpose],
    groups: &[group::Group],
    recipe_count: usize,
) -> Result<StockPlan, DataError> {
    if groups.is_empty() {
        return plan_stock(rules, building, prices, purposes);
    }
    if building.stock.len() != rules.goods.len() {
        return Err(missing_data(
            "supply.plan".into(),
            "stock dimensions differ",
        ));
    }
    let mut stock = building.stock.clone();
    let mut pantry = opened_goods(rules, building)?;
    let mut ordered = Ordered::new(rules);
    // Which of the choices are between a group's recipes, with the lots that stand for each.
    let mut of_groups = Vec::new();
    let mut adjustment = ExactRatio::ZERO;
    let mut index = 0;
    while index < purposes.len() {
        if let Some(group) = groups.iter().find(|group| group.start == index) {
            let result = group::plan(rules, building, prices, &mut stock, &mut pantry, group)?;
            for lot in &result.lots {
                ordered.want(lot.good, lot.units)?;
            }
            if let Some(found) = group::choice_of(group, &result)
                && all_keep(rules, building, &found)?
            {
                of_groups.push((ordered.choices.len(), result.lots));
                ordered.choices.push(found);
            } else {
                ordered.lots.extend(result.lots);
            }
            adjustment += result.container_delta;
            index = group.end;
            continue;
        }
        let mut purpose = purposes[index].clone();
        if index >= recipe_count
            && matches!(&purpose.input, Input::Class { id, .. } if id == "container")
        {
            purpose.target += &adjustment;
        }
        let assignment = assign(
            rules,
            prices,
            &mut stock,
            &mut pantry,
            std::slice::from_ref(&purpose),
        )?
        .remove(0);
        ordered.add(rules, building, prices, &purpose, assignment)?;
        index += 1;
    }
    ordered.keep_apart(of_groups);
    let protected = building
        .stock
        .iter()
        .zip(stock)
        .map(|(&held, free)| held - free)
        .collect();
    Ok(StockPlan {
        protected,
        wants: ordered.wants,
        choices: ordered.choices,
        lots: ordered.lots,
    })
}

/// Whether every good of a choice keeps for a year in the building.
fn all_keep(
    rules: &Rules,
    building: &crate::BuildingState,
    choice: &Choice,
) -> Result<bool, DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data("supply.spoilage".into(), "unknown building"))?;
    for member in &choice.members {
        if keeping(rules, definition, building, member.good)?.1 {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The rate at which a good spoils in a building, and whether it keeps for less than a year there.
pub(super) fn keeping(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    good: usize,
) -> Result<(u32, bool), DataError> {
    let item = &rules.goods[good];
    let modifier = crate::spoilage::multiplier(&definition.spoil_pm, item)
        .map_err(|problem| missing_data("supply.spoilage".into(), &problem))?;
    let rate = crate::spoilage::effective_rate(item.spoil_ppm, modifier, building.condition.value)
        .ok_or_else(|| missing_data("supply.spoilage".into(), "invalid effective rate"))?;
    let perishable = matches!(crate::spoilage::keep_days(rate), Some(Some(days)) if days < 366);
    Ok((rate, perishable))
}

/// Whether a good keeps for a year in a building, so that the plan orders it for the year.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn keeps_a_year(
    rules: &Rules,
    building: &crate::BuildingState,
    good: usize,
) -> Result<bool, DataError> {
    let definition = rules
        .building_def(&building.kind)
        .ok_or_else(|| missing_data("supply.spoilage".into(), "unknown building"))?;
    Ok(!keeping(rules, definition, building, good)?.1)
}

/// What a purpose still lacks of a class whose members may each fill it, with the `lots` the plan's wants have for it (CK-802).
fn choice(
    rules: &Rules,
    prices: &[u64],
    purpose: &Purpose,
    assignment: Assignment,
    lots: &[(usize, u64)],
) -> Result<Option<Choice>, DataError> {
    if lots.is_empty() || !has_alternatives(rules, &purpose.input) {
        return Ok(None);
    }
    let members = group::members(rules, prices, &purpose.input)?
        .into_iter()
        .map(|(good, supply)| Alternative {
            good,
            supply,
            wanted: lots
                .iter()
                .filter(|&&(lot, _)| lot == good)
                .map(|&(_, units)| units)
                .sum(),
            makes: purpose.makes.clone(),
        })
        .collect();
    Ok(Some(Choice {
        need: assignment.shortfall,
        members,
    }))
}

/// Whether the data mark a purpose's class as one whose members may each fill it.
fn has_alternatives(rules: &Rules, input: &Input) -> bool {
    matches!(input, Input::Class { id, .. } if rules.goods_class.get(id).is_some_and(|class| class.alternatives))
}

/// How much of `good` fills a purpose by itself, where the data mark the class so, and no more than the purpose uses in the days a
/// good of less than a year keeps (CK-802).
pub(super) fn units_alone(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    prices: &[u64],
    good: usize,
    purpose: &Purpose,
) -> Result<u64, DataError> {
    if !has_alternatives(rules, &purpose.input) {
        return Ok(0);
    }
    let members = group::members(rules, prices, &purpose.input)?;
    let Some((_, supply)) = members.into_iter().find(|&(index, _)| index == good) else {
        return Ok(0);
    };
    let (rate, _) = keeping(rules, definition, building, good)?;
    let daily = purpose
        .daily_use
        .clone()
        .unwrap_or_else(|| &purpose.target / BigInt::from(365));
    crate::spoilage::member_allowance(&purpose.target, &daily, &ExactRatio::ZERO, &supply, rate)
        .ok_or_else(|| missing_data("supply.spoilage".into(), "invalid class allowance"))
}

pub(super) fn order_lots(
    rules: &Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    purpose: &Purpose,
    assignment: &Assignment,
) -> Result<Vec<(usize, u64)>, DataError> {
    let members: Vec<(usize, ExactRatio)> = match &purpose.input {
        Input::Class { .. } => group::members(rules, prices, &purpose.input)?,
        Input::BuildingClass(id) => building_members(rules, prices, id)?,
        Input::Good(_) => {
            return Ok(
                order_with_spoilage(rules, building, prices, purpose, assignment)?
                    .into_iter()
                    .collect(),
            );
        }
    };
    if !members
        .iter()
        .any(|&(good, _)| rules.goods[good].spoil_ppm != 0)
    {
        return Ok(order(rules, prices, &purpose.input, &assignment.shortfall)?
            .into_iter()
            .collect());
    }
    let definition = rules
        .building_def(&building.kind)
        .ok_or_else(|| missing_data("supply.spoilage".into(), "unknown building"))?;
    let zero = ExactRatio::ZERO;
    let mut specs = Vec::with_capacity(members.len());
    let mut perishable_held = zero.clone();
    for (good, supply) in members {
        let (rate, perishable) = keeping(rules, definition, building, good)?;
        if perishable {
            perishable_held += (ExactRatio::from(assignment.stock[good])
                + &assignment.pantry[good]
                + purpose.backed.get(&good).cloned().unwrap_or_default())
                * &supply;
        }
        specs.push((good, supply, rate, perishable));
    }
    if !specs.iter().any(|(_, _, _, perishable)| *perishable) {
        return Ok(order(rules, prices, &purpose.input, &assignment.shortfall)?
            .into_iter()
            .collect());
    }
    let daily = purpose
        .daily_use
        .clone()
        .unwrap_or_else(|| &purpose.target / BigInt::from(365));
    let mut room = assignment.shortfall.clone();
    let mut lots = Vec::new();
    for (good, supply, rate, perishable) in specs {
        if room == zero {
            break;
        }
        let units =
            crate::spoilage::member_allowance(&room, &daily, &perishable_held, &supply, rate)
                .ok_or_else(|| missing_data("supply.spoilage".into(), "invalid class allowance"))?;
        if units == 0 {
            continue;
        }
        let amount = &supply * BigInt::from(units);
        room = (room - &amount).max(zero.clone());
        if perishable {
            perishable_held += amount;
        }
        lots.push((good, units));
    }
    Ok(lots)
}

/// Bound direct annual input orders by the amount that keeps long enough.
pub(super) fn order_with_spoilage(
    rules: &Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    purpose: &Purpose,
    assignment: &Assignment,
) -> Result<Option<(usize, u64)>, DataError> {
    let Input::Good(index) = &purpose.input else {
        return order(rules, prices, &purpose.input, &assignment.shortfall);
    };
    let index = *index;
    let good = rules
        .goods
        .get(index)
        .ok_or_else(|| missing_data("supply.spoilage".into(), "unknown good"))?;
    if good.spoil_ppm == 0 {
        return order(rules, prices, &purpose.input, &assignment.shortfall);
    }
    let definition = rules
        .building_def(&building.kind)
        .ok_or_else(|| missing_data("supply.spoilage".into(), "unknown building"))?;
    let modifier = crate::spoilage::multiplier(&definition.spoil_pm, good)
        .map_err(|problem| missing_data("supply.spoilage".into(), &problem))?;
    let rate = crate::spoilage::effective_rate(good.spoil_ppm, modifier, building.condition.value)
        .ok_or_else(|| missing_data("supply.spoilage".into(), "invalid effective rate"))?;
    let held = ExactRatio::from(assignment.stock[index]) + &assignment.pantry[index];
    let daily = purpose
        .daily_use
        .clone()
        .unwrap_or_else(|| &purpose.target / BigInt::from(365));
    let units = crate::spoilage::member_allowance(
        &assignment.shortfall,
        &daily,
        &held,
        &ExactRatio::ONE,
        rate,
    )
    .ok_or_else(|| missing_data("supply.spoilage".into(), "invalid target or allowance"))?;
    Ok((units != 0).then_some((index, units)))
}
