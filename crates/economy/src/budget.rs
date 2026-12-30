//! Budgeted market wants, in priority order.

use crate::{
    DataError, PlaceState, Rules, comfort_groups, fuel, live_species, missing_data, mul_div_floor,
    pop_market_holding, pop_target_from_food, swap,
};
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;

mod second_sharing;
pub(crate) use second_sharing::{HandedOn, fund_again, input_parts};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Destination {
    Household(usize),
    /// A food that the home buys before the rest of its second step, for what its body is short of (CK-799). Rows of one rank are equal.
    Mend {
        good: usize,
        rank: usize,
    },
    Fuel,
    ComfortFuel,
    Clothing,
    Herd {
        building: usize,
        species: usize,
        good: usize,
    },
    BuildingInput {
        building: usize,
        good: usize,
    },
    Job {
        job: usize,
        good: usize,
        species: Option<usize>,
    },
}

impl Destination {
    /// Whether it is an ordinary want of the household, for its own stock.
    fn is_kept_at_home(self) -> bool {
        matches!(self, Self::Household(_) | Self::Mend { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Want {
    pub(super) tier: usize,
    pub(super) units: u128,
    pub(super) value: u128,
    pub(super) funded: u128,
    pub(super) funded_value: u128,
    pub(super) destination: Destination,
}

/// Food, fuel and clothing are the first steps of the day's list. Herds, trips and comforts come after them.
const NEED_TIERS: usize = 2;
/// The step of the materials that a household's buildings lack.
const BUILDING_TIER: usize = 2;

/// Pays the priority units of a step, one rank after another, in whole units as far as the money goes. Rows of one rank share in
/// proportion to their value.
fn fund_mends(rows: &mut [Want], tier: usize, mut remaining: u128) -> Result<u128, DataError> {
    let rank_of = |row: &Want| match row.destination {
        Destination::Mend { rank, .. } if row.tier == tier && row.units > 0 => Some(rank),
        _ => None,
    };
    let mut ranks = rows.iter().filter_map(rank_of).collect::<Vec<_>>();
    ranks.sort_unstable();
    ranks.dedup();
    for rank in ranks {
        let equal = |row: &Want| rank_of(row) == Some(rank);
        let value = rows
            .iter()
            .filter(|row| equal(row))
            .try_fold(0_u128, |sum, row| sum.checked_add(row.value))
            .ok_or_else(overflow)?;
        let money = remaining;
        for row in rows.iter_mut().filter(|row| equal(row)) {
            row.funded = if money >= value {
                row.units
            } else {
                mul_div_floor(row.units, money, value).ok_or_else(overflow)?
            };
            row.funded_value =
                mul_div_floor(row.value, row.funded, row.units).ok_or_else(overflow)?;
            remaining = remaining
                .checked_sub(row.funded_value)
                .ok_or_else(overflow)?;
        }
    }
    Ok(remaining)
}

pub(super) fn fund(rows: &mut [Want], mut remaining: u128) -> Result<(), DataError> {
    for tier in 0..6 {
        let value = rows
            .iter()
            .filter(|row| row.tier == tier)
            .try_fold(0_u128, |sum, row| {
                sum.checked_add(row.value)
                    .ok_or_else(|| missing_data("market.budget".into(), "tier value overflow"))
            })?;
        if value == 0 {
            continue;
        }
        if remaining >= value {
            for row in rows.iter_mut().filter(|row| row.tier == tier) {
                row.funded = row.units;
                row.funded_value = row.value;
            }
            remaining -= value;
        } else {
            let first = |row: &Want| matches!(row.destination, Destination::Mend { .. });
            remaining = fund_mends(rows, tier, remaining)?;
            let value = rows
                .iter()
                .filter(|row| row.tier == tier && !first(row))
                .try_fold(0_u128, |sum, row| sum.checked_add(row.value))
                .ok_or_else(overflow)?;
            let rest = |row: &&mut Want| row.tier == tier && !first(row);
            // The rest of the step may be paid in full where only the last priority unit was too dear.
            let remaining = remaining.min(value);
            if value == 0 {
                break;
            }
            for row in rows.iter_mut().filter(rest) {
                row.funded_value = mul_div_floor(row.value, remaining, value)
                    .ok_or_else(|| missing_data("market.budget".into(), "funding overflow"))?;
                row.funded = mul_div_floor(row.units, remaining, value)
                    .ok_or_else(|| missing_data("market.budget".into(), "funding overflow"))?;
            }
            break;
        }
    }
    Ok(())
}

/// Which household pays for a building's inputs, and the plan they are ordered by. Nothing for a building that does not stand or has
/// no owner.
pub(crate) type PaidPlan = Option<(usize, std::sync::Arc<crate::supply::StockPlan>)>;

/// A building's order that any of several goods may fill, as the day's first list has it: a class (CK-802), or the materials of
/// alternative recipes, counted in days of work (CK-813).
#[derive(Clone, Debug)]
pub(crate) struct ClassOrder {
    /// The household that pays.
    pub(crate) payer: usize,
    pub(crate) building: usize,
    /// What the building lacks of the class, less what its owners keep for it, in the class's own units.
    need: ExactRatio,
    /// The goods that serve, the cheapest first.
    members: Vec<ClassMember>,
}

#[derive(Clone, Debug)]
struct ClassMember {
    good: usize,
    /// What a unit supplies, in the class's own units.
    supply: ExactRatio,
    /// How many units of the good's order are for the class.
    ordered: u128,
    /// The most units the building can take for the class.
    room: u128,
}

impl ClassOrder {
    /// The order of a building whose plan has this need. `units` gives what its order of a good comes to and `room` what it can take
    /// of a good, both less what the owners keep for it elsewhere, `covered`.
    fn new(
        payer: usize,
        building: usize,
        choice: &crate::supply::Choice,
        wants: &[u64],
        covered: impl Fn(usize) -> u128,
        units: impl Fn(usize) -> Result<u128, DataError>,
        room: impl Fn(usize) -> Result<u128, DataError>,
    ) -> Result<Self, DataError> {
        let mut need = choice.need.clone();
        let mut members = Vec::with_capacity(choice.members.len());
        for member in &choice.members {
            // What the owners keep goes to the good's other uses first, and is counted once.
            let others = u128::from(wants[member.good].saturating_sub(member.wanted));
            let covered = covered(member.good);
            let others_left = others.saturating_sub(covered);
            need -= &member.supply * BigInt::from(covered.saturating_sub(others));
            members.push(ClassMember {
                good: member.good,
                supply: member.supply.clone(),
                ordered: units(member.good)?.saturating_sub(others_left),
                room: room(member.good)?.saturating_sub(others_left),
            });
        }
        Ok(Self {
            payer,
            building,
            need: need.max(ExactRatio::ZERO),
            members,
        })
    }

    /// Asks for the cheapest good as far as `offered` goes and for the next with the rest of the need, each within its room and in
    /// whole units rounded up. What is offered of a good serves the building's other uses of it first, and is counted once. Each part
    /// takes its place in the payer's list as an order of its own. With nothing on offer for the class the order stays as it is.
    /// Returns the units of each good that are now for the class, or nothing where the list did not change.
    pub(super) fn split(
        &self,
        rules: &Rules,
        rows: &mut Vec<Want>,
        offered: &[u128],
    ) -> Result<Vec<(usize, u128)>, DataError> {
        let destination = |good| Destination::BuildingInput {
            building: self.building,
            good,
        };
        // How many units of each good's order are for the building's other uses.
        let others = |member: &ClassMember| {
            let destination = destination(member.good);
            let row = rows.iter().find(|row| row.destination == destination);
            row.map_or(0, |row| row.units.saturating_sub(member.ordered))
        };
        let others: Vec<u128> = self.members.iter().map(others).collect();
        let offers = self.members.iter().zip(&others);
        let offers: Vec<u128> = offers
            .map(|(member, &others)| offered[member.good].saturating_sub(others))
            .collect();
        if offers.iter().all(|&units| units == 0) {
            return Ok(Vec::new());
        }
        let mut left = self.need.clone();
        let mut parts = Vec::with_capacity(self.members.len());
        for (member, offer) in self.members.iter().zip(offers) {
            let lacks = u128::try_from((&left / &member.supply).ceil().to_integer())
                .map_err(|_| overflow())?;
            let units = lacks.min(member.room).min(offer);
            left = (left - &member.supply * BigInt::from(units)).max(ExactRatio::ZERO);
            parts.push(units);
        }
        if parts
            .iter()
            .zip(&self.members)
            .all(|(&units, member)| units == member.ordered)
        {
            return Ok(Vec::new());
        }
        let ours = |row: &Want| {
            let mut members = self.members.iter();
            members.any(|member| row.destination == destination(member.good))
        };
        let at = rows.iter().position(ours).unwrap_or(rows.len());
        let old: Vec<Want> = rows.extract_if(.., |row| ours(row)).collect();
        let mut new = Vec::with_capacity(parts.len());
        for ((member, &units), others) in self.members.iter().zip(&parts).zip(others) {
            let destination = destination(member.good);
            let row = old.iter().find(|row| row.destination == destination);
            // The good's other uses in the building keep their order and what the first list gave them.
            let before = new.len();
            push_good(
                &mut new,
                BUILDING_TIER,
                others.checked_add(units).ok_or_else(overflow)?,
                member.good,
                destination,
                rules,
            )?;
            if let (Some(row), Some(part)) = (row, new.get_mut(before)) {
                let kept = |given: u128| mul_div_floor(given, others, row.units.max(1));
                part.funded = kept(row.funded).ok_or_else(overflow)?;
                part.funded_value = kept(row.funded_value).ok_or_else(overflow)?;
            }
        }
        rows.splice(at..at, new);
        let goods = self.members.iter().map(|member| member.good);
        Ok(goods.zip(parts).collect())
    }
}

/// Whole fuel loads bounded by both funded heat and funded base value.
pub(super) fn fuel_loads(heat: u128, value: u128, supply: u128, base: u64) -> u128 {
    if supply == 0 || base == 0 {
        return 0;
    }
    (heat / supply).min(value / (1000 * u128::from(base)))
}

/// What a unit of a good supplies to the wishes that are for a class of goods.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Supplies {
    /// Heat against the cold.
    pub(super) fuel: u128,
    /// Heat of an extra fire.
    pub(super) comfort: u128,
    /// Clothing, in tenths of person-days.
    pub(super) clothing: u128,
}

impl Supplies {
    pub(super) fn of(good: &crate::Good) -> Self {
        Self {
            fuel: good.category_supplied("fuel", 1),
            comfort: fuel::comfort_heat(good, 1),
            clothing: u128::from(good.clothing_person_days) * 10,
        }
    }

    /// What it supplies to a wish, none if the wish is for one good only.
    fn to(self, destination: Destination) -> u128 {
        match destination {
            Destination::Fuel => self.fuel,
            Destination::ComfortFuel => self.comfort,
            Destination::Clothing => self.clothing,
            Destination::Household(_)
            | Destination::Mend { .. }
            | Destination::Herd { .. }
            | Destination::BuildingInput { .. }
            | Destination::Job { .. } => 0,
        }
    }
}

/// The cheapest fuel, and its loads, for an amount of heat against the cold or, as `destination` says, of an extra fire.
pub(super) fn price_fuel_order(
    rules: &Rules,
    prices: &[u64],
    destination: Destination,
    heat: u128,
    value: u128,
) -> Result<Option<(usize, u128)>, DataError> {
    for good in fuel::fuel_ranking(rules, prices, false)? {
        let definition = &rules.goods[good];
        let loads = fuel_loads(
            heat,
            value,
            Supplies::of(definition).to(destination),
            definition.base_price,
        );
        if loads > 0 {
            return Ok(Some((good, loads)));
        }
    }
    Ok(None)
}

pub(super) fn price_clothing_order(
    rules: &Rules,
    prices: &[u64],
    units: u128,
    value: u128,
) -> Result<Option<(usize, u128)>, DataError> {
    if prices.len() != rules.goods.len() {
        return Err(overflow());
    }
    let mut goods = rules
        .goods
        .iter()
        .enumerate()
        .filter_map(|(i, good)| (good.clothing_person_days > 0).then_some(i))
        .collect::<Vec<_>>();
    goods.sort_by(|&a, &b| {
        (u128::from(prices[a]) * u128::from(rules.goods[b].clothing_person_days))
            .cmp(&(u128::from(prices[b]) * u128::from(rules.goods[a].clothing_person_days)))
            .then_with(|| a.cmp(&b))
    });
    for good in goods {
        let definition = &rules.goods[good];
        let loads = fuel_loads(
            units,
            value,
            u128::from(definition.clothing_person_days) * 10,
            definition.base_price,
        );
        if loads > 0 {
            return Ok(Some((good, loads)));
        }
    }
    Ok(None)
}

/// A receipt is planned against the funded rows and destination room before either party pays.
#[derive(Debug)]
pub(super) struct Route {
    pub(super) rows: Vec<Want>,
    pub(super) deliveries: Vec<(Destination, u128)>,
    pub(super) units: u128,
}

fn active_tier_mask(rows: &[Want]) -> u8 {
    rows.iter()
        .filter(|row| row.tier < 6)
        .fold(0_u8, |mask, row| mask | (1_u8 << row.tier))
}

#[expect(
    clippy::too_many_arguments,
    reason = "The route fixes the good, its fuel value, room and payment destination together."
)]
pub(super) fn route<F>(
    rows: &[Want],
    good: usize,
    supplies: Supplies,
    base: u64,
    limit: u128,
    household_room: u128,
    building_payment: bool,
    fuel_round: u8,
    mut room: F,
) -> Result<Route, DataError>
where
    F: FnMut(Destination) -> u128,
{
    let mut rows = rows.to_vec();
    let mut deliveries = Vec::new();
    let mut left = limit;
    let mut house = household_room;
    let mut fuel_done = [false; 3];
    let tier_mask = active_tier_mask(&rows);
    for tier in 0..6 {
        if left == 0 || tier_mask & (1_u8 << tier) == 0 {
            continue;
        }
        for index in 0..rows.len() {
            if left == 0 {
                break;
            }
            let destination = rows[index].destination;
            if rows[index].tier != tier {
                continue;
            }
            if matches!(
                destination,
                Destination::Fuel | Destination::ComfortFuel | Destination::Clothing
            ) {
                if fuel_round == 1 && destination == Destination::ComfortFuel {
                    continue;
                }
                let fuel_kind = match destination {
                    Destination::Fuel => 0,
                    Destination::ComfortFuel => 1,
                    Destination::Clothing => 2,
                    _ => unreachable!(),
                };
                let supply = supplies.to(destination);
                if fuel_done[fuel_kind] || supply == 0 {
                    continue;
                }
                fuel_done[fuel_kind] = true;
                let mut heat = 0_u128;
                let mut value = 0_u128;
                for row in rows.iter().filter(|row| row.destination == destination) {
                    heat = heat.checked_add(row.funded).ok_or_else(overflow)?;
                    value = value.checked_add(row.funded_value).ok_or_else(overflow)?;
                }
                let take = fuel_loads(heat, value, supply, base).min(left).min(house);
                if take == 0 {
                    continue;
                }
                let mut heat_spent = take.checked_mul(supply).ok_or_else(overflow)?;
                let mut value_spent = take
                    .checked_mul(u128::from(base))
                    .and_then(|v| v.checked_mul(1000))
                    .ok_or_else(overflow)?;
                for row in rows.iter_mut().filter(|row| row.destination == destination) {
                    let h = row.funded.min(heat_spent);
                    row.funded -= h;
                    heat_spent -= h;
                    let v = row.funded_value.min(value_spent);
                    row.funded_value -= v;
                    value_spent -= v;
                }
                deliveries.push((destination, take));
                left -= take;
                house -= take;
                continue;
            }
            let matching = match destination {
                Destination::Household(g) | Destination::Mend { good: g, .. } => g == good,
                Destination::Herd { good: g, .. }
                | Destination::BuildingInput { good: g, .. }
                | Destination::Job { good: g, .. } => g == good && !building_payment,
                Destination::Fuel | Destination::ComfortFuel | Destination::Clothing => false,
            };
            if !matching {
                continue;
            }
            let cap = if destination.is_kept_at_home() {
                house
            } else {
                room(destination)
            };
            let take = rows[index].funded.min(left).min(cap);
            if take == 0 {
                continue;
            }
            rows[index].funded -= take;
            if destination.is_kept_at_home() {
                house -= take;
            }
            left -= take;
            deliveries.push((destination, take));
        }
    }
    Ok(Route {
        rows,
        deliveries,
        units: limit - left,
    })
}

fn overflow() -> DataError {
    missing_data("market.budget".into(), "value overflow")
}

fn add_value(total: &mut u128, units: u128, base: u64) -> Result<(), DataError> {
    let value = units
        .checked_mul(u128::from(base))
        .and_then(|v| v.checked_mul(1000))
        .ok_or_else(overflow)?;
    *total = total.checked_add(value).ok_or_else(overflow)?;
    Ok(())
}

fn push_good(
    rows: &mut Vec<Want>,
    tier: usize,
    units: u128,
    good: usize,
    destination: Destination,
    rules: &Rules,
) -> Result<(), DataError> {
    if units == 0 {
        return Ok(());
    }
    let mut value = 0;
    add_value(&mut value, units, rules.goods[good].base_price)?;
    rows.push(Want {
        tier,
        units,
        value,
        funded: 0,
        funded_value: 0,
        destination,
    });
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "Reuses per-pop prepared targets and fuel/clothing spares alongside live species."
)]
fn surplus_value_with_targets(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    parts: &[u128],
    targets: &[u128],
    fuel_spare: &[u64],
    clothing_spare: &[u64],
    live: &[Option<usize>],
) -> Result<u128, DataError> {
    let mut value = 0_u128;
    for (good, item) in rules.goods.iter().enumerate() {
        if live[good].is_none() {
            add_value(&mut value, parts[good], item.base_price)?;
        }
        if item.category_supplied("fuel", 1) > 0 {
            // A target is set only for a fuel the household also keeps as a comfort (CK-729).
            let beyond = pop_market_holding(place, pop_index, good)?.saturating_sub(targets[good]);
            let spare = u128::from(fuel_spare[good]).min(beyond);
            add_value(&mut value, spare, item.base_price)?;
        } else if item.clothing_person_days > 0 {
            add_value(
                &mut value,
                u128::from(clothing_spare[good]),
                item.base_price,
            )?;
        } else if live[good].is_none() {
            let held = pop_market_holding(place, pop_index, good)?;
            add_value(
                &mut value,
                held.saturating_sub(targets[good]),
                item.base_price,
            )?;
        }
    }
    Ok(value)
}

#[cfg(test)]
fn surplus_value(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    prices: &[u64],
    parts: &[u128],
) -> Result<u128, DataError> {
    let pop = &place.pops[pop_index];
    let target_heat = fuel::fuel_year_target(rules, place, pop)?;
    let fuel_spare = fuel::fuel_spare(
        rules,
        &pop.stock,
        pop.consumption.hearth_milli,
        target_heat
            .checked_add(u128::from(pop.consumption.comfort_milli))
            .ok_or_else(overflow)?,
        prices,
    )?;
    let clothing_target =
        u128::from(crate::clothing::daily_need(&pop.cells).ok_or_else(overflow)?) * 365;
    let clothing_spare = crate::clothing::spare(
        rules,
        &pop.stock,
        pop.clothing_state.balance_tenths,
        clothing_target,
        prices,
    )?;
    let live = live_species(rules);
    let targets = (0..rules.goods.len())
        .map(|good| crate::live_pop_target_units(rules, place, pop_index, good))
        .collect::<Result<Vec<_>, _>>()?;
    surplus_value_with_targets(
        rules,
        place,
        pop_index,
        parts,
        &targets,
        &fuel_spare,
        &clothing_spare,
        &live,
    )
}

/// The fuel with the cheapest heat at base prices for a wish for heat, and the heat of a unit.
fn heat_reference(rules: &Rules, destination: Destination) -> Option<(usize, u128)> {
    rules
        .goods
        .iter()
        .enumerate()
        .filter_map(|(i, good)| {
            let supply = Supplies::of(good).to(destination);
            (supply > 0).then_some((i, supply))
        })
        .min_by(|(a, sa), (b, sb)| {
            (u128::from(rules.goods[*a].base_price) * *sb)
                .cmp(&(u128::from(rules.goods[*b].base_price) * *sa))
        })
}

#[cfg(test)]
type FoodTargets = Vec<Vec<u128>>;
pub(crate) type FundedOrders = Vec<Vec<Want>>;

/// Read-only variant of [`building_plan`] that uses `supply`'s shared `SupplyCache` directly
/// without cloning `PlaceState` whenever the building needs no storehouse-communal or repair-reserve
/// view rewrite.
pub(crate) fn building_plan_readonly(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    index: usize,
    prices: &[u64],
) -> Result<Option<std::sync::Arc<crate::supply::StockPlan>>, DataError> {
    building_plan_for_view(
        rules,
        place,
        supply,
        std::borrow::Cow::Borrowed(&supply.buildings[index]),
        index,
        prices,
    )
}

/// Plan one building from an explicit lock-masked building view (`Cow::Borrowed` or `Cow::Owned`)
/// using `cache_place`'s `supply_cache` and `supply_year` without cloning [`PlaceState`].
pub(crate) fn building_plan_for_view(
    rules: &Rules,
    place: &PlaceState,
    cache_place: &PlaceState,
    building_view: std::borrow::Cow<'_, crate::BuildingState>,
    index: usize,
    prices: &[u64],
) -> Result<Option<std::sync::Arc<crate::supply::StockPlan>>, DataError> {
    let building = &place.buildings[index];
    let definition = rules
        .building_def(&building.kind)
        .ok_or_else(|| missing_data("supply.orders".into(), "unknown building"))?;
    if crate::building_condition::standing_units(definition, building)
        .map_err(|problem| missing_data("supply.orders".into(), problem))?
        == 0
    {
        return Ok(None);
    }
    let has_building_reserve = building
        .condition
        .repair_reserve
        .contains_key(&crate::building_condition::RepairSource::Building);
    if building_view.storehouse_accounts.is_none() && !has_building_reserve {
        return crate::supply::cached_plan_arc_for_building(
            rules,
            cache_place,
            &building_view,
            index,
            prices,
            "supply.orders",
        )
        .map(Some);
    }
    let mut bview = building_view.into_owned();
    if let Some(communal) = bview
        .storehouse_accounts
        .as_ref()
        .map(|accounts| accounts.communal.clone())
    {
        bview.stock = communal;
    }
    crate::supply::credit_repair_reserve(rules, &mut bview, building)?;
    let plan = crate::supply::plan_order_view_with_reserve(
        rules,
        &bview,
        building,
        cache_place.supply_year,
        prices,
    )?;
    Ok(Some(std::sync::Arc::new(plan)))
}

/// What a building sets aside and wants to buy, before anyone's budget or its own room limits it, or nothing for one that does not
/// stand.
/// The building's `view` is left as the stock those wants were planned from.
#[cfg(test)]
pub(crate) fn building_plan(
    rules: &Rules,
    place: &PlaceState,
    view: &mut PlaceState,
    index: usize,
    prices: &[u64],
) -> Result<Option<crate::supply::StockPlan>, DataError> {
    let building = &place.buildings[index];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data("supply.orders".into(), "unknown building"))?;
    if crate::building_condition::standing_units(definition, building)
        .map_err(|problem| missing_data("supply.orders".into(), problem))?
        == 0
    {
        return Ok(None);
    }
    if let Some(communal) = view.buildings[index]
        .storehouse_accounts
        .as_ref()
        .map(|accounts| accounts.communal.clone())
    {
        view.buildings[index].stock = communal;
    }
    crate::supply::credit_repair_reserve(rules, &mut view.buildings[index], building)?;
    let plan = if building
        .condition
        .repair_reserve
        .contains_key(&crate::building_condition::RepairSource::Building)
    {
        crate::supply::plan_order_view_with_reserve(
            rules,
            &view.buildings[index],
            building,
            view.supply_year,
            prices,
        )?
    } else {
        crate::supply::cached_plan(rules, view, index, prices, "supply.orders")?
    };
    Ok(Some(plan))
}

fn add_building_inputs(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    prices: &[u64],
    budgets: &[u128],
    cover: &crate::own_workshops::Cover,
    rows: &mut [Vec<Want>],
) -> Result<(Vec<ClassOrder>, Vec<PaidPlan>), DataError> {
    if budgets.len() != place.pops.len()
        || rows.len() != place.pops.len()
        || supply.buildings.len() != place.buildings.len()
    {
        return Err(overflow());
    }
    let tier_three = rows
        .iter()
        .zip(budgets)
        .map(|(items, &budget)| {
            let earlier = items
                .iter()
                .filter(|row| row.tier < 2)
                .try_fold(0_u128, |sum, row| sum.checked_add(row.value))
                .ok_or_else(overflow)?;
            Ok(budget.saturating_sub(earlier))
        })
        .collect::<Result<Vec<_>, DataError>>()?;
    let mut owners_memo =
        crate::ownership_shares::ReadonlyMemo::new(place.buildings.len(), place.pops.len());
    let mut class_orders = Vec::new();
    let mut plans = vec![None; place.buildings.len()];
    let base_prices: Vec<u64> = rules.goods.iter().map(|item| item.base_price).collect();
    for (index, building) in place.buildings.iter().enumerate() {
        let Some(plan) = building_plan_readonly(rules, place, supply, index, prices)? else {
            continue;
        };
        let owners =
            crate::ownership_shares::owner_shares_readonly_cached(place, index, &mut owners_memo)?;
        let Some(payer) = crate::supply::choose_payer(owners, &tier_three)? else {
            continue;
        };
        let capacity = crate::store_capacity_ml(rules, building)?;
        let room = std::cell::RefCell::new(crate::storage_capacity::BuildingRoomContext::new(
            rules,
            place,
            index,
            capacity,
            &base_prices,
        ));
        // What the owners keep for it elsewhere is no order of the market's (CK-712).
        let covered = |good| cover.get(&(index, good)).copied().unwrap_or(0);
        let up_to = |good, units| {
            let room = room.borrow_mut().room(rules, good, units)?;
            Ok(u128::from(room).saturating_sub(covered(good)))
        };
        for choice in &plan.choices {
            class_orders.push(ClassOrder::new(
                payer,
                index,
                choice,
                &plan.wants,
                covered,
                |good| up_to(good, plan.wants[good]),
                |good| up_to(good, u64::MAX),
            )?);
        }
        for (good, &units) in plan
            .wants
            .iter()
            .enumerate()
            .filter(|(_, units)| **units > 0)
        {
            push_good(
                &mut rows[payer],
                BUILDING_TIER,
                up_to(good, units)?,
                good,
                Destination::BuildingInput {
                    building: index,
                    good,
                },
                rules,
            )?;
        }
        plans[index] = Some((payer, plan));
    }
    Ok((class_orders, plans))
}

/// Fixed funded rows at either the opening price snapshot or the start of exchange.
#[cfg(test)]
pub(super) fn orders_with_food(
    rules: &Rules,
    place: &PlaceState,
    prices: &[u64],
) -> Result<(FundedOrders, FoodTargets), DataError> {
    orders_with_taste(rules, place, prices, None)
}

#[cfg(test)]
pub(super) fn orders_with_taste(
    rules: &Rules,
    place: &PlaceState,
    prices: &[u64],
    taste: Option<&crate::TasteSnapshot<'_>>,
) -> Result<(FundedOrders, FoodTargets), DataError> {
    orders_with_views(rules, place, place, prices, taste, None)
}

/// Non-food target state kept for second sharing when a home has `CK-799` first purchases (`CK-834`).
#[derive(Clone)]
pub(crate) struct MendPopContext {
    pub(crate) comfort_targets: Vec<u128>,
    pub(crate) group_members: Vec<bool>,
}

/// Per-pop precomputed targets, comfort groups, and fuel/clothing spares shared between
/// `daily_market_orders_with_pop_orders`, `orders_with_views_and_parts`, and `swap::Book`.
pub(super) struct PopOrderPrep {
    pub(super) short_of_food: bool,
    pub(super) food_targets: Vec<u128>,
    pub(super) comfort_targets: Option<Vec<u128>>,
    pub(super) member_targets: Vec<u128>,
    pub(super) targets: Vec<u128>,
    pub(super) targets_complete: bool,
    pub(super) groups: Vec<comfort_groups::ComfortGroup>,
    pub(super) heat_target: u128,
    pub(super) fuel_spare: Vec<u64>,
    pub(super) clothing_target: u128,
    pub(super) clothing_spare: Vec<u64>,
    /// The units of food that the home buys first, in their order (CK-799).
    pub(super) mends: Vec<crate::food_energy::mends::Mend>,
}

/// Completes targets for goods whose base `pop_target_from_food` was skipped during
/// `daily_market_orders_with_pop_orders`'s sell loop (fuel, clothing, and comfort-group members),
/// preserving baseline target validation order and retaining member targets for `orders_with_views_and_parts`.
fn finish_deferred_targets(
    rules: &Rules,
    pop: &crate::PopState,
    prep: &mut PopOrderPrep,
) -> Result<(), DataError> {
    if prep.targets_complete {
        return Ok(());
    }
    for (g, good) in rules.goods.iter().enumerate() {
        let is_group_member = comfort_groups::group_of(&prep.groups, g).is_some();
        if good.category_supplied("fuel", 1) == 0
            && good.clothing_person_days == 0
            && !is_group_member
        {
            continue;
        }
        let base = match &prep.comfort_targets {
            Some(comfort) => prep.food_targets[g].max(comfort[g]),
            None => pop_target_from_food(rules, pop, g, prep.food_targets[g], prep.short_of_food)?,
        };
        prep.targets[g] = if is_group_member {
            prep.member_targets[g]
        } else {
            base
        };
    }
    prep.targets_complete = true;
    Ok(())
}

/// The rows of the food that a home buys first, in their order, with their units by good. What the near need of a food takes of them is
/// paid with the near needs, and has no row here.
fn mend_rows(
    rules: &Rules,
    supply: &PlaceState,
    pop_index: usize,
    food_targets: &[u128],
    mends: &[crate::food_energy::mends::Mend],
) -> Result<(Vec<Want>, Vec<u128>), DataError> {
    let mut rows = Vec::new();
    let mut first = vec![0; rules.goods.len()];
    for &crate::food_energy::mends::Mend { good, units, rank } in mends {
        let held = pop_market_holding(supply, pop_index, good)?;
        let near = near_units(food_targets[good], rules.food_near_pm, held)?;
        first[good] = units.saturating_sub(near);
        let destination = Destination::Mend { good, rank };
        push_good(&mut rows, 1, first[good], good, destination, rules)?;
    }
    Ok((rows, first))
}

#[expect(
    clippy::too_many_arguments,
    reason = "Builds household mend and food/comfort rows consistently between pass 1 and pass 2."
)]
fn push_household_food_rows(
    rules: &Rules,
    supply: &PlaceState,
    pop_index: usize,
    live: &[Option<usize>],
    food_targets: &[u128],
    targets: &[u128],
    mends: &[crate::food_energy::mends::Mend],
    is_group_member: impl Fn(usize) -> bool,
    rows: &mut Vec<Want>,
) -> Result<(), DataError> {
    let (mend, first) = mend_rows(rules, supply, pop_index, food_targets, mends)?;
    rows.extend(mend);
    for (g, good) in rules.goods.iter().enumerate() {
        if good.category_supplied("fuel", 1) > 0 || good.clothing_person_days > 0 {
            continue;
        }
        if live[g].is_some() || is_group_member(g) {
            continue;
        }
        let held = pop_market_holding(supply, pop_index, g)?;
        let necessity = food_targets[g];
        let target = targets[g];
        let near_n = near_units(necessity, rules.food_near_pm, held)?;
        let need = necessity.saturating_sub(held);
        let near_all = near_units(target, rules.comfort_near_pm, held)?;
        let total = target.saturating_sub(held);
        let near_comfort = near_all.saturating_sub(need);
        for (tier, units) in [
            (0, near_n),
            (1, need.saturating_sub(near_n).saturating_sub(first[g])),
            (4, near_comfort),
            (5, total.saturating_sub(need).saturating_sub(near_comfort)),
        ] {
            push_good(rows, tier, units, g, Destination::Household(g), rules)?;
        }
    }
    Ok(())
}

/// Replaces a home's mend and household food rows for a revised `CK-834` plan, clearing old funding
/// on all kept non-food rows before re-funding.
#[expect(
    clippy::too_many_arguments,
    reason = "Updates only mend and household-food rows from revised targets while keeping all unrelated wishes."
)]
pub(super) fn rebuild_mend_rows(
    rules: &Rules,
    supply: &PlaceState,
    pop_index: usize,
    live: &[bool],
    home: &crate::food_lots::HomeFood,
    targets: &[u128],
    group_members: &[bool],
    rows: &mut Vec<Want>,
) -> Result<(), DataError> {
    let tail: Vec<Want> = rows
        .drain(..)
        .filter(|row| match row.destination {
            Destination::Mend { .. } => false,
            Destination::Household(g) => {
                rules.goods[g].category_supplied("fuel", 1) > 0
                    || rules.goods[g].clothing_person_days > 0
                    || live[g]
                    || group_members[g]
            }
            Destination::Fuel
            | Destination::ComfortFuel
            | Destination::Clothing
            | Destination::Herd { .. }
            | Destination::BuildingInput { .. }
            | Destination::Job { .. } => true,
        })
        .map(|mut row| {
            row.funded = 0;
            row.funded_value = 0;
            row
        })
        .collect();
    let live_opts: Vec<Option<usize>> = live.iter().map(|&is| is.then_some(0)).collect();
    push_household_food_rows(
        rules,
        supply,
        pop_index,
        &live_opts,
        &home.targets,
        targets,
        &home.mends,
        |g| group_members[g],
        rows,
    )?;
    rows.extend(tail);
    Ok(())
}

/// The units that a home still lacks of the near part of a target.
fn near_units(target: u128, near_pm: u16, held: u128) -> Result<u128, DataError> {
    let near = mul_div_floor(target, near_pm.into(), 1000).ok_or_else(overflow)?;
    Ok(near.saturating_sub(held))
}

/// Computes one pop's budget preparation in exact baseline `orders_with_views_and_parts` order:
/// `fuel_holding`, full `targets`, `comfort_groups`, `set_member_targets`, then `fuel_spare`
/// and `clothing_spare` (preserving `market.budget` error mapping and target-before-price precedence).
fn prepare_budget_pop_order(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    pop_index: usize,
    prices: &[u64],
    taste: Option<&crate::TasteSnapshot<'_>>,
    home: &crate::food_lots::HomeFood,
) -> Result<(PopOrderPrep, u128), DataError> {
    let pop = &place.pops[pop_index];
    let supply_pop = supply.pops.get(pop_index).ok_or_else(overflow)?;
    let short_of_food = swap::short_of_food(rules, place, supply, pop_index)?;
    let food_targets = home.targets.clone();
    let comfort_targets = match taste {
        Some(snapshot) => {
            let culture = snapshot.cultures.get(&pop.culture).ok_or_else(overflow)?;
            Some(crate::live_comfort_targets_cultured(
                rules,
                pop,
                culture,
                snapshot.present,
                short_of_food,
            )?)
        }
        None => None,
    };
    let heat_target = fuel::fuel_year_target(rules, place, pop)?;
    let heat = fuel::fuel_holding(rules, &supply_pop.stock, pop.consumption.hearth_milli)?
        .saturating_sub(u128::from(pop.consumption.comfort_milli));
    let mut targets = food_targets
        .iter()
        .enumerate()
        .map(|(good, &food)| match &comfort_targets {
            Some(comfort) => Ok(food.max(comfort[good])),
            None => pop_target_from_food(rules, pop, good, food, short_of_food),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let groups = comfort_groups::comfort_groups(rules, pop, taste, prices)?;
    comfort_groups::set_member_targets(&groups, place, supply, pop_index, &mut targets)?;
    let fuel_spare = fuel::fuel_spare(
        rules,
        &supply_pop.stock,
        pop.consumption.hearth_milli,
        heat_target
            .checked_add(u128::from(pop.consumption.comfort_milli))
            .ok_or_else(overflow)?,
        prices,
    )?;
    let clothing_target =
        u128::from(crate::clothing::daily_need(&pop.cells).ok_or_else(overflow)?) * 365;
    let clothing_spare = crate::clothing::spare(
        rules,
        &supply_pop.stock,
        pop.clothing_state.balance_tenths,
        clothing_target,
        prices,
    )?;
    Ok((
        PopOrderPrep {
            short_of_food,
            food_targets,
            comfort_targets,
            member_targets: Vec::new(),
            targets,
            targets_complete: true,
            groups,
            heat_target,
            fuel_spare,
            clothing_target,
            clothing_spare,
            mends: home.mends.clone(),
        },
        heat,
    ))
}

/// Funded orders together with the resident-only (`visitors = 0`) herd wants and building parts
/// computed alongside them, for reuse by resident-only market snapshots (CK-532).
pub(super) struct OrdersWithParts {
    pub(super) funded: FundedOrders,
    #[cfg(test)]
    pub(super) food_by_pop: FoodTargets,
    pub(super) pop_preps: Vec<PopOrderPrep>,
    pub(super) herds: Vec<Vec<Vec<u64>>>,
    pub(super) building_parts: swap::BuildingParts,
    /// Each pop's budget for the day, in thousandths of base prices.
    pub(super) budgets: Vec<u128>,
    pub(super) class_orders: Vec<ClassOrder>,
    pub(super) plans: Vec<PaidPlan>,
}

#[cfg(test)]
pub(super) fn orders_with_views(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    prices: &[u64],
    taste: Option<&crate::TasteSnapshot<'_>>,
    locks: Option<&crate::contracts::PlaceEstateLocks>,
) -> Result<(FundedOrders, FoodTargets), DataError> {
    let parts =
        orders_with_views_and_parts(rules, place, supply, prices, taste, locks, None, None)?;
    Ok((parts.funded, parts.food_by_pop))
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "One snapshot keeps the shared budget and its six destination tiers together."
)]
pub(super) fn orders_with_views_and_parts(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    prices: &[u64],
    taste: Option<&crate::TasteSnapshot<'_>>,
    locks: Option<&crate::contracts::PlaceEstateLocks>,
    building_parts: Option<swap::BuildingParts>,
    precomputed_pops: Option<Vec<PopOrderPrep>>,
) -> Result<OrdersWithParts, DataError> {
    let live = live_species(rules);
    let empty = crate::contracts::PlaceEstateLocks::default();
    let locks = locks.unwrap_or(&empty);
    let herds = crate::herd_wants_with_status(rules, place, locks)?;
    let building_parts = match building_parts {
        Some(parts) => parts,
        None => {
            swap::BuildingParts::new_with_status(rules, place, supply, prices, 0, locks, taste)?
        }
    };
    let mut parts = vec![vec![0_u128; rules.goods.len()]; place.pops.len()];
    for building in &building_parts.spare {
        for (pop, shares) in building.iter().enumerate() {
            for (good, share) in shares.iter().enumerate() {
                if live[good].is_none() {
                    parts[pop][good] = parts[pop][good].checked_add(*share).ok_or_else(overflow)?;
                }
            }
        }
    }
    let reference = heat_reference(rules, Destination::Fuel);
    let comfort_reference = heat_reference(rules, Destination::ComfortFuel);
    let clothing_reference = rules
        .goods
        .iter()
        .enumerate()
        .filter(|(_, good)| good.clothing_person_days > 0)
        .min_by(|(_, a), (_, b)| {
            (u128::from(a.base_price) * u128::from(b.clothing_person_days))
                .cmp(&(u128::from(b.base_price) * u128::from(a.clothing_person_days)))
        });
    let mut precomputed = precomputed_pops.map(Vec::into_iter);
    let mut pop_preps = Vec::with_capacity(place.pops.len());
    let mut result = Vec::with_capacity(place.pops.len());
    #[cfg(test)]
    let mut food_by_pop = Vec::with_capacity(place.pops.len());
    let mut budgets = Vec::with_capacity(place.pops.len());
    for (pop_index, pop) in place.pops.iter().enumerate() {
        let (prep, heat) = match precomputed.as_mut().and_then(Iterator::next) {
            Some(mut prep) => {
                let supply_pop = supply.pops.get(pop_index).ok_or_else(overflow)?;
                let heat =
                    fuel::fuel_holding(rules, &supply_pop.stock, pop.consumption.hearth_milli)?
                        .saturating_sub(u128::from(pop.consumption.comfort_milli));
                finish_deferred_targets(rules, pop, &mut prep)?;
                (prep, heat)
            }
            None => prepare_budget_pop_order(
                rules,
                place,
                supply,
                pop_index,
                prices,
                taste,
                building_parts.food.home(pop_index)?,
            )?,
        };
        let supply_pop = supply.pops.get(pop_index).ok_or_else(overflow)?;
        let heat_target = prep.heat_target;
        let budget = surplus_value_with_targets(
            rules,
            supply,
            pop_index,
            &parts[pop_index],
            &prep.targets,
            &prep.fuel_spare,
            &prep.clothing_spare,
            &live,
        )?;
        let mut rows = Vec::new();
        push_household_food_rows(
            rules,
            supply,
            pop_index,
            &live,
            &prep.food_targets,
            &prep.targets,
            &prep.mends,
            |g| comfort_groups::group_of(&prep.groups, g).is_some(),
            &mut rows,
        )?;
        for group in &prep.groups {
            // The near and the full lack are both the class's, whatever its members (CK-729).
            let held = group.held(place, pop_index)?;
            let (near, lack) = group.lack(held, rules.comfort_near_pm)?;
            if let Some(g) = group.chosen {
                for (tier, units) in [(4, near), (5, lack.saturating_sub(near))] {
                    push_good(&mut rows, tier, units, g, Destination::Household(g), rules)?;
                }
            }
        }
        if let Some((_, reference_good)) = clothing_reference {
            let target = prep.clothing_target;
            let held = crate::clothing::holding(
                rules,
                &supply_pop.stock,
                pop.clothing_state.balance_tenths,
            )?;
            let near = mul_div_floor(target, u128::from(rules.clothing_near_pm), 1000)
                .ok_or_else(overflow)?
                .saturating_sub(held);
            let short = target.saturating_sub(held);
            let supply = u128::from(reference_good.clothing_person_days) * 10;
            for (tier, units) in [(0, near), (1, short.saturating_sub(near))] {
                if units == 0 {
                    continue;
                }
                let value = units
                    .checked_mul(u128::from(reference_good.base_price))
                    .and_then(|v| v.checked_mul(1000))
                    .ok_or_else(overflow)?
                    .div_ceil(supply);
                rows.push(Want {
                    tier,
                    units,
                    value,
                    funded: 0,
                    funded_value: 0,
                    destination: Destination::Clothing,
                });
            }
        }
        if let Some((reference_good, supply)) = reference {
            let near = mul_div_floor(heat_target, u128::from(rules.fuel_near_pm), 1000)
                .ok_or_else(overflow)?
                .saturating_sub(heat);
            let short = heat_target.saturating_sub(heat);
            for (tier, units) in [(0, near), (1, short.saturating_sub(near))] {
                if units == 0 {
                    continue;
                }
                let numerator = units
                    .checked_mul(u128::from(rules.goods[reference_good].base_price))
                    .and_then(|v| v.checked_mul(1000))
                    .ok_or_else(overflow)?;
                let value = numerator.div_ceil(supply);
                rows.push(Want {
                    tier,
                    units,
                    value,
                    funded: 0,
                    funded_value: 0,
                    destination: Destination::Fuel,
                });
            }
        }
        if let Some((reference_good, supply)) = comfort_reference {
            let comfort_target = fuel::comfort_target(rules, place, pop)?;
            let held = u128::from(pop.consumption.comfort_milli);
            let near = mul_div_floor(comfort_target, u128::from(rules.fuel_near_pm), 1000)
                .ok_or_else(overflow)?
                .saturating_sub(held);
            let short = comfort_target.saturating_sub(held);
            for (tier, units) in [(4, near), (5, short.saturating_sub(near))] {
                if units == 0 {
                    continue;
                }
                let numerator = units
                    .checked_mul(u128::from(rules.goods[reference_good].base_price))
                    .and_then(|v| v.checked_mul(1000))
                    .ok_or_else(overflow)?;
                rows.push(Want {
                    tier,
                    units,
                    value: numerator.div_ceil(supply),
                    funded: 0,
                    funded_value: 0,
                    destination: Destination::ComfortFuel,
                });
            }
        }
        for (good, species) in live
            .iter()
            .enumerate()
            .filter_map(|(g, s)| s.map(|s| (g, s)))
        {
            for (building, wants) in herds.iter().enumerate() {
                push_good(
                    &mut rows,
                    2,
                    u128::from(wants[pop_index][species]),
                    good,
                    Destination::Herd {
                        building,
                        species,
                        good,
                    },
                    rules,
                )?;
            }
        }
        for (job_index, job) in place
            .trade
            .jobs
            .iter()
            .enumerate()
            .filter(|(_, job)| job.pop as usize == pop_index)
        {
            for (good, species) in live.iter().copied().enumerate() {
                let lack = species.map_or_else(|| job.lack(good), |s| job.animal_lack(s));
                push_good(
                    &mut rows,
                    3,
                    u128::from(lack),
                    good,
                    Destination::Job {
                        job: job_index,
                        good,
                        species,
                    },
                    rules,
                )?;
            }
        }
        result.push(rows);
        budgets.push(budget);
        #[cfg(test)]
        food_by_pop.push(prep.food_targets.clone());
        pop_preps.push(prep);
    }
    let (class_orders, plans) = add_building_inputs(
        rules,
        place,
        supply,
        prices,
        &budgets,
        &building_parts.cover,
        &mut result,
    )?;
    for (rows, &budget) in result.iter_mut().zip(&budgets) {
        fund(rows, budget)?;
    }
    Ok(OrdersWithParts {
        funded: result,
        #[cfg(test)]
        food_by_pop,
        pop_preps,
        herds,
        building_parts,
        budgets,
        class_orders,
        plans,
    })
}

#[cfg(test)]
pub(super) fn orders(
    rules: &Rules,
    place: &PlaceState,
    prices: &[u64],
) -> Result<Vec<Vec<Want>>, DataError> {
    orders_with_food(rules, place, prices).map(|(orders, _)| orders)
}

#[cfg(test)]
mod tests;
