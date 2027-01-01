//! A building's orders that any of several goods may fill (CK-802, CK-813), and a household's noon plan for them, in which every
//! unit on offer is counted for one use (CK-872).

use super::{BUILDING_TIER, Destination, Supplies, Want, fuel_loads, overflow, push_good};
use crate::supply::{Choice, fill};
use crate::{DataError, Rules, fuel, mul_div_floor};
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;
use std::collections::BTreeMap;

/// Who orders for a building, and its room.
#[derive(Clone, Copy, Debug)]
pub(super) struct Buyer {
    /// The household that pays.
    pub(super) payer: usize,
    pub(super) building: usize,
    /// The volume still free in the building.
    pub(super) free_ml: u128,
}

/// A building's order that any of several goods may fill, as the day's first list has it: a class (CK-802), or the materials of
/// alternative recipes, counted in days of work (CK-813).
#[derive(Clone, Debug)]
pub(crate) struct ClassOrder {
    buyer: Buyer,
    /// What the building lacks of the class, less what its owners keep for it, in the class's own units.
    need: ExactRatio,
    /// The goods that serve, the first to be asked for at the front.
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
    /// Units of the good that take their room before the class: what the owners keep, and what the building's other uses lack.
    before: u128,
}

impl ClassOrder {
    /// The order of a building whose plan has this need. `units` gives what its order of a good comes to and `room` what it can take
    /// of a good, both less what the owners keep for it elsewhere, `covered`.
    pub(super) fn new(
        buyer: Buyer,
        choice: &Choice,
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
                before: covered.saturating_add(others_left),
            });
        }
        Ok(Self {
            buyer,
            need: need.max(ExactRatio::ZERO),
            members,
        })
    }

    pub(crate) fn payer(&self) -> usize {
        self.buyer.payer
    }

    fn member(&self, good: usize) -> Option<&ClassMember> {
        self.members.iter().find(|member| member.good == good)
    }

    /// The member whose order this row has.
    fn member_of(&self, row: &Want) -> Option<&ClassMember> {
        match row.destination {
            Destination::BuildingInput { building, good } if building == self.buyer.building => {
                self.member(good)
            }
            _ => None,
        }
    }

    /// The most units of a member that fit beside `others_ml` of other goods planned for the building.
    fn room_beside(&self, member: &ClassMember, others_ml: u128, unit_ml: u128) -> u128 {
        let free = self.buyer.free_ml.saturating_sub(others_ml);
        let fits = free.checked_div(unit_ml).unwrap_or(u128::MAX);
        member.room.min(fits.saturating_sub(member.before))
    }

    /// Puts these units of the members in the place of what the payer's list has for the class, each as an order of its own. The
    /// goods' other uses in the building keep their order and what the first list gave them. Returns whether the list changed.
    fn replace(
        &self,
        rules: &Rules,
        rows: &mut Vec<Want>,
        parts: &[u128],
    ) -> Result<bool, DataError> {
        let mut both = self.members.iter().zip(parts);
        if both.all(|(member, &units)| units == member.ordered) {
            return Ok(false);
        }
        let ours = |row: &Want| self.member_of(row).is_some();
        let at = rows.iter().position(ours).unwrap_or(rows.len());
        let old: Vec<Want> = rows.extract_if(.., |row| ours(row)).collect();
        let mut new = Vec::with_capacity(parts.len());
        for (member, &units) in self.members.iter().zip(parts) {
            let destination = Destination::BuildingInput {
                building: self.buyer.building,
                good: member.good,
            };
            let row = old.iter().find(|row| row.destination == destination);
            let others = row.map_or(0, |row| row.units.saturating_sub(member.ordered));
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
                (part.funded, part.funded_value) = award_of(row, others)?;
            }
        }
        rows.splice(at..at, new);
        Ok(true)
    }

    /// Takes back what the first list gave the class, whose order stands though other uses have all there is on offer for it.
    fn take_back(&self, rows: &mut [Want]) -> Result<(), DataError> {
        for row in rows {
            if let Some(member) = self.member_of(row) {
                let others = row.units.saturating_sub(member.ordered);
                (row.funded, row.funded_value) = award_of(row, others)?;
            }
        }
        Ok(())
    }
}

/// What the first list gave this many of a row's units, and its value.
fn award_of(row: &Want, units: u128) -> Result<(u128, u128), DataError> {
    let part = |given| mul_div_floor(given, units, row.units.max(1)).ok_or_else(overflow);
    Ok((part(row.funded)?, part(row.funded_value)?))
}

/// The units of a building's order that a household can count on.
#[derive(Clone, Copy, Debug, Default)]
struct Planned {
    /// For its other uses of the good.
    others: u128,
    /// For the class.
    class: u128,
    /// Whether the noon changed what the list has for the class.
    changed: bool,
}

/// What a household's noon plan comes to for its buildings' orders of the goods that one of them has a choice of.
#[derive(Debug, Default)]
pub(crate) struct NoonPlan {
    /// By building and good.
    planned: BTreeMap<(usize, usize), Planned>,
    /// The rows, by their place in the list, of which earlier uses leave the household fewer units on offer than it asks for, with
    /// the units left. A row with nothing on offer from the start is not among them.
    pub(crate) limits: BTreeMap<usize, u128>,
    /// Whether an order in the list changed.
    pub(crate) changed: bool,
}

impl NoonPlan {
    /// How many units of a row are for a class, if the noon changed the class's order or the row is limited. Otherwise they are as in
    /// the building's plan.
    pub(crate) fn for_class(&self, at: usize, building: usize, good: usize) -> Option<u128> {
        let planned = self.planned.get(&(building, good))?;
        (planned.changed || self.limits.contains_key(&at)).then_some(planned.class)
    }
}

/// Plans one household's orders for the classes of goods that its buildings lack, `orders`, by what is on `offered` to it.
///
/// Every unit on offer is counted for one use, in this order: what the household's food, clothing and heat are funded for, what its
/// buildings order of the goods for other uses, and then the orders for a class, building by building. Of each class it asks for the
/// first good as far as that goes and for the next with the rest of the need. A class with nothing left keeps its order as a wish.
/// Nothing is reserved, and another household counts the same offers for itself. `food` has the units that rows for food take, by
/// their place in the list, where that is not all they are funded for (CK-874).
pub(crate) fn plan_noon(
    rules: &Rules,
    prices: &[u64],
    orders: &[&ClassOrder],
    rows: &mut Vec<Want>,
    offered: &[u128],
    food: &BTreeMap<usize, u128>,
) -> Result<NoonPlan, DataError> {
    let mut plan = NoonPlan::default();
    if orders.is_empty() {
        return Ok(plan);
    }
    let volume = |good: usize, units: u128| {
        let unit_ml = unit_ml(rules, good);
        units.checked_mul(unit_ml).ok_or_else(overflow)
    };
    let mut left = offered.to_vec();
    leave_to_the_home(rules, prices, rows, food, &mut left)?;
    // What is planned for each building, in millilitres.
    let mut planned_ml = BTreeMap::<usize, u128>::new();
    // The list has the rows by building, and so has the day the orders.
    for row in rows.iter() {
        let Destination::BuildingInput { building, good } = row.destination else {
            continue;
        };
        if !orders.iter().any(|order| order.member(good).is_some()) {
            continue;
        }
        let here = orders.iter().filter_map(|order| order.member_of(row));
        let for_class: u128 = here.map(|member| member.ordered).sum();
        let others = row.units.saturating_sub(for_class).min(left[good]);
        left[good] -= others;
        // Also for a building without a choice, and also none: the list pays for no more than is counted here.
        plan.planned.entry((building, good)).or_default().others = others;
        *planned_ml.entry(building).or_default() += volume(good, others)?;
    }
    for order in orders {
        let building = order.buyer.building;
        let planned_ml = planned_ml.entry(building).or_default();
        let supplies = order.members.iter().map(|member| &member.supply);
        let filled = fill(&order.need, supplies, |at, asked| {
            let member = &order.members[at];
            let good = member.good;
            // The good's own other uses are in what comes before the class.
            let own = plan.planned.get(&(building, good));
            let own_ml = volume(good, own.map_or(0, |planned| planned.others))?;
            let others_ml = planned_ml.saturating_sub(own_ml);
            let room = order.room_beside(member, others_ml, unit_ml(rules, good));
            let units = asked.min(left[good]).min(room);
            left[good] -= units;
            *planned_ml += volume(good, units)?;
            Ok(units)
        })?;
        let mut changed = false;
        if filled.covered > ExactRatio::ZERO {
            changed = order.replace(rules, rows, &filled.units)?;
        } else if order.members.iter().any(|member| offered[member.good] > 0) {
            order.take_back(rows)?;
        }
        plan.changed |= changed;
        for (member, units) in order.members.iter().zip(filled.units) {
            let planned = plan.planned.entry((building, member.good)).or_default();
            planned.class += units;
            planned.changed |= changed;
        }
    }
    for (at, row) in rows.iter().enumerate() {
        if let Destination::BuildingInput { building, good } = row.destination
            && let Some(planned) = plan.planned.get(&(building, good))
            && offered[good] > 0
            && planned.others + planned.class < row.units
        {
            plan.limits.insert(at, planned.others + planned.class);
        }
    }
    Ok(plan)
}

/// The room that a unit of a good takes in a store.
fn unit_ml(rules: &Rules, good: usize) -> u128 {
    let item = &rules.goods[good];
    if item.stacked_outside {
        0
    } else {
        item.volume_ml.into()
    }
}

/// Takes from what is on offer what the first sharing funds of the home's own needs, in the order of the list.
fn leave_to_the_home(
    rules: &Rules,
    prices: &[u64],
    rows: &[Want],
    food: &BTreeMap<usize, u128>,
    left: &mut [u128],
) -> Result<(), DataError> {
    let mut classes = Vec::new();
    let needs = rows.iter().enumerate();
    for (at, row) in needs.filter(|(_, row)| row.tier < BUILDING_TIER) {
        match row.destination {
            Destination::Household(good) | Destination::Mend { good, .. } => {
                let units = food.get(&at).copied().unwrap_or(row.funded);
                left[good] = left[good].saturating_sub(units);
            }
            class @ (Destination::Fuel | Destination::Clothing) => {
                if !classes.contains(&class) {
                    classes.push(class);
                    leave_a_basket(rules, prices, class, rows, left)?;
                }
            }
            Destination::ComfortFuel
            | Destination::Herd { .. }
            | Destination::BuildingInput { .. }
            | Destination::Job { .. } => {}
        }
    }
    Ok(())
}

/// Takes what the home would buy against the cold or to wear if it bought the cheapest first, by the reckoning of `route`: the near
/// and the later need together, as far as both the funded amount and its value go. What it does buy the market settles.
fn leave_a_basket(
    rules: &Rules,
    prices: &[u64],
    class: Destination,
    rows: &[Want],
    left: &mut [u128],
) -> Result<(), DataError> {
    let (mut amount, mut value) = (0_u128, 0_u128);
    for row in rows.iter().filter(|row| row.destination == class) {
        amount = amount.checked_add(row.funded).ok_or_else(overflow)?;
        value = value.checked_add(row.funded_value).ok_or_else(overflow)?;
    }
    if amount == 0 {
        return Ok(());
    }
    let mut members: Vec<(usize, u128)> = Vec::new();
    for (good, item) in rules.goods.iter().enumerate() {
        let supply = Supplies::of(item).to(class);
        if supply > 0 && left[good] > 0 {
            members.push((good, supply));
        }
    }
    members.sort_by(|&a, &b| fuel::compare_effective_rate(prices, a, b));
    for (good, supply) in members {
        let base = rules.goods[good].base_price;
        let units = fuel_loads(amount, value, supply, base).min(left[good]);
        left[good] -= units;
        // No more than the amount and its value, by which the units are bounded.
        amount -= units * supply;
        value -= units * u128::from(base) * 1000;
    }
    Ok(())
}
