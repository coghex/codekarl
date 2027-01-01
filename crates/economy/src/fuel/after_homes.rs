//! Fuel for a method that burns only what the homes leave (CK-809).
//!
//! Before a day's work, or on entry to a look ahead, the building is asked once whether every owner's home has a month of heat, and
//! what home fuel it holds that no other purpose of its own claims. The method burns no more than that, whatever comes in later.

use std::collections::BTreeMap;

use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;

use super::{fuel_holding, fuel_year_target, is_home_fuel};
use crate::{
    BuildingState, DataError, Method, PlaceState, Recipe, RecipeInput, Rules,
    contracts::PlaceEstateLocks, missing_data, supply,
};

/// A building's hold of one home fuel, in thousandths.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Spare {
    /// What the building's other purposes still claim.
    pub claimed: u64,
    /// What is left for the method.
    pub left: u64,
    /// The account of a look ahead.
    pub look: Reckoning,
}

/// What a look ahead has charged for one home fuel (CK-809 rule 6), in thousandths. Other work pays a whole unit when it opens one;
/// a method on spare fuel pays for what it burns, also of what lay open before, and nothing for the rest of a unit it opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reckoning {
    /// The opened stock that other work has already paid for.
    paid: u64,
    /// The opened stock that the method opened, not paid for yet.
    unpaid: u64,
    /// What is to be paid by use.
    charged: u64,
    /// What the method opened, in whole units, which is not to be paid as opened.
    opened: u64,
    /// What the method burnt.
    burnt: u64,
}

/// What one piece of work takes of a fuel in a look ahead.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Taken {
    /// The opened stock before it, in thousandths.
    pub opened: u64,
    /// What it takes, in thousandths.
    pub milli: u64,
    /// The whole units it opens.
    pub units: u64,
    /// How much of `milli` the building made in the same month, which its output leaves out already.
    pub internal: u64,
}

impl Reckoning {
    /// Reckon one take, by the method itself (`own`) or by other work. Returns what it pays by use.
    fn take(&mut self, taken: Taken, own: bool) -> Option<u64> {
        // Upkeep may have used opened stock in between.
        self.paid = self.paid.min(taken.opened);
        self.unpaid = self.unpaid.min(taken.opened - self.paid);
        let from_opened = taken.milli.min(taken.opened);
        let from_stock = taken.milli - from_opened;
        let rest = taken.units.checked_mul(1000)?.checked_sub(from_stock)?;
        // What lay open at the start goes first, then what the method opened, last what is paid for.
        let first = from_opened.min(taken.opened - self.paid - self.unpaid);
        let second = (from_opened - first).min(self.unpaid);
        self.unpaid -= second;
        self.paid -= from_opened - first - second;
        let pays = if own {
            self.unpaid = self.unpaid.checked_add(rest)?;
            self.opened = self.opened.checked_add(taken.units)?;
            self.burnt = self.burnt.checked_add(taken.milli)?;
            (first + second + from_stock).saturating_sub(taken.internal)
        } else {
            self.paid = self.paid.checked_add(rest)?;
            second
        };
        self.charged = self.charged.checked_add(pays)?;
        Some(pays)
    }
}

/// A building's daily tallow allowance for soap on spare fuel, in thousandths (CK-820).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SpareTallow {
    /// Good index of tallow.
    pub good: u32,
    /// What other purposes at the building claimed at the first morning plan.
    pub claimed: u64,
    /// Personal + church light month reserve frozen at the first morning plan.
    pub reserve: u64,
    /// Remaining soap allowance for the day (or look ahead).
    pub left: u64,
    /// The whole units that soap opened in a look ahead. They are paid as opened, but heat nothing.
    pub opened: u64,
}

/// The home fuels and tallow allowance left by the morning's check of the homes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MorningSpare {
    pub fuels: SpareFuel,
    pub tallow: Option<SpareTallow>,
}

/// What the homes' answer of the morning leaves for the looks of the same day.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum LookFuel {
    /// Nobody has asked, as in a look outside a day's sequence.
    #[default]
    NotAsked,
    /// A home lacked a month of heat this morning.
    Refused,
    /// What the method may still burn and boil.
    Spare(MorningSpare),
}

/// The spare home fuels of a building, by good.
pub(crate) type SpareFuel = BTreeMap<u32, Spare>;

fn is_comfort_good(rules: &Rules, good: &crate::Good) -> bool {
    rules
        .comfort_profiles
        .values()
        .flat_map(|tiers| tiers.values())
        .flat_map(|classes| classes.iter())
        .any(|(class, &share)| share > 0 && good.category_supplied(class, 1) > 0)
}

/// Whether `input` is the fuel of a method that burns only what the homes leave.
pub(crate) fn only_spare_fuel(method: &Method, input: &supply::Input) -> bool {
    method.fuel_after_homes && matches!(input, supply::Input::Class { id, .. } if id == "fuel")
}

/// Whether `input` takes zero annual procurement or storage capacity: fuel or comfort goods on a `fuel_after_homes` method, and anything on
/// a method that works to order, as nobody knows a year ahead what will be ordered (CK-877).
pub(crate) fn is_zero_procurement_input(
    rules: &Rules,
    method: &Method,
    input: &supply::Input,
) -> bool {
    if method.made_to_order.is_some() {
        return true;
    }
    if !method.fuel_after_homes {
        return false;
    }
    match input {
        supply::Input::Class { id, .. } => id == "fuel",
        supply::Input::Good(index) => rules
            .goods
            .get(*index)
            .is_some_and(|good| is_comfort_good(rules, good)),
        supply::Input::BuildingClass(_) => false,
    }
}

/// Recipe-AST sibling of [`is_zero_procurement_input`].
pub(crate) fn is_zero_procurement_recipe_input(
    rules: &Rules,
    method: &Method,
    input: &RecipeInput,
) -> bool {
    if method.made_to_order.is_some() {
        return true;
    }
    if !method.fuel_after_homes {
        return false;
    }
    match input {
        RecipeInput::Class(id) => id == "fuel",
        RecipeInput::Good(id) => rules
            .goods
            .iter()
            .find(|good| &good.id == id)
            .is_some_and(|good| is_comfort_good(rules, good)),
        _ => false,
    }
}

/// Whether `building` is of a kind that has such a method.
fn could_work_on_spare(rules: &Rules, building: &BuildingState) -> bool {
    let mut kinds = rules.buildings.iter();
    let definition = kinds.find(|kind| kind.id == building.kind);
    definition.is_some_and(|kind| kind.methods.iter().any(|method| method.fuel_after_homes))
}

/// Whether a level of such a method stands at `building` and works.
pub(crate) fn works_on_spare(rules: &Rules, building: &BuildingState) -> bool {
    let definition = rules.buildings.iter().find(|kind| kind.id == building.kind);
    definition.is_some_and(|definition| {
        building.level_records.iter().any(|record| {
            let method = definition.methods.get(record.method as usize);
            !record.paused && method.is_some_and(|method| method.fuel_after_homes)
        })
    })
}

/// Whether every owner's home holds a month of its year's heat, by the evening draw's own line, before anything is drawn.
/// A home's own tallow counts, what it has set aside for comfort does not. A building without owners passes.
///
/// # Errors
/// Returns an error for invalid shares, stock, locks or year records.
pub(crate) fn homes_have_a_month(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    locks: &PlaceEstateLocks,
) -> Result<bool, DataError> {
    let overflow = || missing_data("fuel.after_homes".into(), "invalid home heat");
    let (shares, _) = crate::resolved_owner_shares_readonly(place, index)?;
    for (owner, _) in shares.iter().enumerate().filter(|(_, share)| **share > 0) {
        let pop = place.pops.get(owner).ok_or_else(overflow)?;
        let free = pop
            .stock
            .iter()
            .enumerate()
            .map(|(good, &units)| locks.personal_available(owner, good, units))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(overflow)?;
        let heat = fuel_holding(rules, &free, pop.consumption.hearth_milli)?
            .saturating_sub(u128::from(pop.consumption.comfort_milli));
        let year = fuel_year_target(rules, place, pop)?;
        let month = crate::mul_div_floor(year, u128::from(rules.fuel_near_pm), 1000)
            .ok_or_else(overflow)?;
        if heat < month {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The home fuels that `building` holds free, less what its own purposes claim of whole and opened stock.
///
/// `building` is the building as its estate locks leave it.
///
/// # Errors
/// Returns an error for invalid rules, records, prices or stock.
#[cfg(test)]
pub(crate) fn spare_fuel(
    rules: &Rules,
    building: &BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<SpareFuel, DataError> {
    let claims = supply::claimed_stock(rules, building, year, prices)?;
    spare_fuel_with_claims(rules, building, &claims)
}

fn spare_fuel_with_claims(
    rules: &Rules,
    building: &BuildingState,
    claims: &supply::Claims,
) -> Result<SpareFuel, DataError> {
    let overflow = || missing_data("fuel.after_homes".into(), "invalid building fuel");
    let mut spare = SpareFuel::new();
    for (good, item) in rules.goods.iter().enumerate() {
        if !is_home_fuel(item) {
            continue;
        }
        let opened = building.recipe_state.pantry_milli.get(&item.id).copied();
        let reserved = crate::building_condition::reserved_building_pantry(building, good);
        let opened = opened
            .unwrap_or(0)
            .checked_sub(reserved.ok_or_else(overflow)?);
        let held = building.stock[good].checked_mul(1000);
        let held = held
            .and_then(|whole| whole.checked_add(opened?))
            .ok_or_else(overflow)?;
        // A claim is rounded up, so that the method never takes a part of a thousandth that another purpose has.
        let claimed = (&claims.total[good] * BigInt::from(1000)).ceil();
        let claimed = u64::try_from(claimed.to_integer())
            .map_err(|_| overflow())?
            .min(held);
        let left = held - claimed;
        if held > 0 {
            let good = u32::try_from(good).map_err(|_| overflow())?;
            let look = Reckoning::default();
            spare.insert(
                good,
                Spare {
                    claimed,
                    left,
                    look,
                },
            );
        }
    }
    Ok(spare)
}

/// The tallow that a church keeps for its month of light (CK-801), in thousandths, out of the whole units that nothing in the building
/// claims, as CK-801 counts them: what a purpose takes of an opened unit takes nothing off the whole ones. Light already opened, and
/// goods that burn before tallow, count first.
fn church_light_tallow_reserve_milli(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    building: &BuildingState,
    year: u16,
    prices: &[u64],
    claims: &supply::Claims,
) -> Result<u64, DataError> {
    let overflow = || missing_data("fuel.after_homes".into(), "invalid church light");
    let Some(&lamps) = crate::church_light::lamps(rules, place)?.get(&index) else {
        return Ok(0);
    };
    let free = |good: usize| building.stock[good].saturating_sub(claims.whole[good]);
    let (kept, _) = crate::church_light::kept(rules, building, lamps, year, prices, free);
    let tallow = kept
        .iter()
        .find(|(good, _)| rules.goods[*good].id == "tallow");
    tallow.map_or(Ok(0), |(_, units)| {
        units.checked_mul(1000).ok_or_else(overflow)
    })
}

fn spare_tallow_with_claims(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    building: &BuildingState,
    year: u16,
    prices: &[u64],
    claims: &supply::Claims,
) -> Result<Option<SpareTallow>, DataError> {
    let overflow = || missing_data("fuel.after_homes".into(), "invalid tallow reserve");
    let Some((tallow_good, tallow_item)) = rules
        .goods
        .iter()
        .enumerate()
        .find(|(_, g)| g.id == "tallow")
    else {
        return Ok(None);
    };
    let opened = building
        .recipe_state
        .pantry_milli
        .get(&tallow_item.id)
        .copied()
        .unwrap_or(0)
        .checked_sub(
            crate::building_condition::reserved_building_pantry(building, tallow_good)
                .ok_or_else(overflow)?,
        )
        .ok_or_else(overflow)?;
    let held = building.stock[tallow_good]
        .checked_mul(1000)
        .and_then(|whole| whole.checked_add(opened))
        .ok_or_else(overflow)?;
    let claimed = (&claims.total[tallow_good] * BigInt::from(1000)).ceil();
    let claimed = u64::try_from(claimed.to_integer())
        .map_err(|_| overflow())?
        .min(held);
    let free_tallow = held - claimed;

    let (shares, _) = crate::resolved_owner_shares_readonly(place, index)?;
    let mut personal_reserve = 0_u128;
    for (owner, &share) in shares.iter().enumerate() {
        if share == 0 {
            continue;
        }
        let pop = place.pops.get(owner).ok_or_else(overflow)?;
        let groups = crate::comfort_groups::comfort_groups(rules, pop, None, prices)?;
        if let Some(group) = crate::comfort_groups::group_of(&groups, tallow_good)
            && let Some(tallow_supply) = group.supply(tallow_good)
        {
            let near = group
                .store
                .checked_mul(u128::from(rules.comfort_near_pm))
                .ok_or_else(overflow)?
                .div_ceil(1000);
            let pop_held = group.held(place, owner)?;
            let gap = near.saturating_sub(pop_held).div_ceil(tallow_supply);
            personal_reserve = personal_reserve
                .checked_add(gap.checked_mul(1000).ok_or_else(overflow)?)
                .ok_or_else(overflow)?;
        }
    }
    let personal_reserve = u64::try_from(personal_reserve).map_err(|_| overflow())?;
    let church_reserve =
        church_light_tallow_reserve_milli(rules, place, index, building, year, prices, claims)?;
    let reserve = personal_reserve
        .checked_add(church_reserve)
        .ok_or_else(overflow)?;
    Ok(Some(SpareTallow {
        good: u32::try_from(tallow_good).map_err(|_| overflow())?,
        claimed,
        reserve,
        left: free_tallow.saturating_sub(reserve),
        opened: 0,
    }))
}

/// Strict per-fuel margin filter (CK-820 rule 10): true when either the rule does not apply or the fuel's heat cost is
/// strictly below the recipe's margin over its primary input.
pub(crate) fn fuel_margin_allows(
    rules: &Rules,
    prices: &[u64],
    method: &Method,
    recipe: &Recipe,
    fuel_index: usize,
) -> bool {
    if !method.fuel_after_homes || !is_zero_procurement_recipe_input(rules, method, &recipe.input) {
        return true;
    }
    let Some(fuel_good) = rules.goods.get(fuel_index) else {
        return false;
    };
    if !is_home_fuel(fuel_good) {
        return false;
    }
    let RecipeInput::Good(primary_id) = &recipe.input else {
        return false;
    };
    let Some(primary_idx) = rules.goods.iter().position(|g| &g.id == primary_id) else {
        return false;
    };
    let Some(fuel_extra) = recipe
        .extra_inputs
        .iter()
        .find(|extra| matches!(&extra.input, RecipeInput::Class(id) if id == "fuel"))
    else {
        return false;
    };
    if recipe.input_denominator == 0 || fuel_extra.quantity.denominator == 0 {
        return false;
    }
    let mut output_value = ExactRatio::ZERO;
    for (out_id, &amount_milli) in &recipe.outputs_milli {
        let Some(out_idx) = rules.goods.iter().position(|g| &g.id == out_id) else {
            return false;
        };
        output_value +=
            ExactRatio::from_signed(i128::from(amount_milli), 1000) * BigInt::from(prices[out_idx]);
    }
    let primary_cost = ExactRatio::from_signed(
        i128::from(recipe.input_units),
        i128::from(recipe.input_denominator),
    ) * BigInt::from(prices[primary_idx]);
    let gap = output_value - primary_cost;
    if gap <= ExactRatio::ZERO {
        return false;
    }
    let quality = method
        .input_quality_pm
        .get(&fuel_good.id)
        .copied()
        .unwrap_or(1000);
    let heat_per_unit = ExactRatio::new(
        BigInt::from(fuel_good.category_supplied("fuel", 1)) * BigInt::from(quality),
        1_000_000.into(),
    );
    if heat_per_unit <= ExactRatio::ZERO {
        return false;
    }
    let heat_needed = ExactRatio::new(
        BigInt::from(fuel_extra.quantity.numerator),
        BigInt::from(fuel_extra.quantity.denominator) * BigInt::from(1000),
    );
    let fuel_cost = (heat_needed / heat_per_unit) * BigInt::from(prices[fuel_index]);
    fuel_cost < gap
}

/// What a method on spare fuel may take of each good that is `available`, in thousandths:
/// of a home fuel what is left and profitable for the recipe, of tallow for soap's named input its allowance above reserve,
/// of any other fuel nothing, and of everything else all.
pub(crate) fn within_spare_for(
    rules: &Rules,
    spare: &SpareFuel,
    tallow: Option<&SpareTallow>,
    method: &Method,
    recipe: &Recipe,
    prices: &[u64],
    available: &[u64],
) -> Vec<u64> {
    let goods = available.iter().zip(&rules.goods).enumerate();
    goods
        .map(|(good, (&free, item))| {
            if item.category_supplied("fuel", 1) == 0 {
                return free;
            }
            if let Some(tallow) = tallow
                && usize::try_from(tallow.good).ok() == Some(good)
                && matches!(&recipe.input, RecipeInput::Good(id) if id == &item.id)
            {
                return tallow.left.min(
                    free.saturating_sub(tallow.claimed)
                        .saturating_sub(tallow.reserve),
                );
            }
            if !is_home_fuel(item) || !fuel_margin_allows(rules, prices, method, recipe, good) {
                return 0;
            }
            let held = u32::try_from(good).ok().and_then(|good| spare.get(&good));
            held.map_or(0, |held| held.left.min(free.saturating_sub(held.claimed)))
        })
        .collect()
}

/// Take `milli` of a good out of the account: the method's own use from what is left for it, any other use from its claim first.
pub(crate) fn spend(spare: &mut SpareFuel, good: usize, milli: u64, own: bool) {
    let held = u32::try_from(good)
        .ok()
        .and_then(|good| spare.get_mut(&good));
    if let Some(held) = held {
        let from_claim = if own { 0 } else { milli.min(held.claimed) };
        held.claimed -= from_claim;
        held.left = held.left.saturating_sub(milli - from_claim);
    }
}

/// Take `milli` of tallow out of the soap tallow allowance, crediting non-spare claims first.
pub(crate) fn spend_tallow(tallow: Option<&mut SpareTallow>, good: usize, milli: u64, own: bool) {
    let Some(tallow) = tallow else { return };
    if usize::try_from(tallow.good).ok() != Some(good) {
        return;
    }
    let from_claim = if own { 0 } else { milli.min(tallow.claimed) };
    tallow.claimed -= from_claim;
    tallow.left = tallow.left.saturating_sub(milli - from_claim);
}

/// The answer for a building of `place`: none if a home lacks a month of heat, otherwise the fuel and tallow the method may use.
///
/// # Errors
/// Returns an error for invalid shares, stock, locks, rules or prices.
pub(crate) fn answer(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    locks: &PlaceEstateLocks,
    year: u16,
    prices: &[u64],
) -> Result<Option<MorningSpare>, DataError> {
    if !homes_have_a_month(rules, place, index, locks)? {
        return Ok(None);
    }
    let view = if locks.is_empty() {
        None
    } else {
        let view = locks.supply_view(place, rules);
        Some(view.ok_or_else(|| missing_data("fuel.after_homes".into(), "invalid estate view"))?)
    };
    let building = &view.as_ref().unwrap_or(place).buildings[index];
    let claims = supply::claimed_stock(rules, building, year, prices)?;
    let fuels = spare_fuel_with_claims(rules, building, &claims)?;
    let tallow = spare_tallow_with_claims(rules, place, index, building, year, prices, &claims)?;
    Ok(Some(MorningSpare { fuels, tallow }))
}

/// The buildings whose homes are asked today: every one where such a method works, and of those `looked` at every one where it could.
pub(crate) fn to_ask(rules: &Rules, place: &PlaceState, looked: &[bool]) -> Vec<bool> {
    let buildings = place.buildings.iter().zip(looked);
    buildings
        .map(|(building, &looked)| {
            works_on_spare(rules, building)
                || (looked && !building.abandoned && could_work_on_spare(rules, building))
        })
        .collect()
}

/// Ask the homes of the buildings in `asked` in the morning, before any work, for the work of the day and for its looks.
///
/// # Errors
/// Returns an error for invalid shares, stock, locks, rules or prices.
pub(crate) fn ask_in_the_morning(
    rules: &Rules,
    place: &mut PlaceState,
    asked: &[bool],
    locks: &PlaceEstateLocks,
    year: u16,
    prices: &[u64],
) -> Result<(), DataError> {
    for (index, _) in asked.iter().enumerate().filter(|(_, asked)| **asked) {
        let answer = answer(rules, place, index, locks, year, prices)?;
        place.buildings[index].recipe_state.look_fuel =
            answer.map_or(LookFuel::Refused, LookFuel::Spare);
    }
    Ok(())
}

/// Whether any building of `place` had fuel to spare this morning.
pub(crate) fn any_spare(place: &PlaceState) -> bool {
    let mut buildings = place.buildings.iter();
    buildings.any(|building| matches!(building.recipe_state.look_fuel, LookFuel::Spare(_)))
}

/// Before the looks of the day: of the fuel spare in the morning, only what is still held and free counts. What came during the day
/// does not.
///
/// # Errors
/// Returns an error for invalid stock, locks, rules or prices.
pub(crate) fn keep_for_the_looks(
    rules: &Rules,
    place: &mut PlaceState,
    locks: &PlaceEstateLocks,
    year: u16,
    prices: &[u64],
) -> Result<(), DataError> {
    let overflow = || missing_data("fuel.after_homes".into(), "invalid look fuel");
    for index in 0..place.buildings.len() {
        let LookFuel::Spare(morning) = &place.buildings[index].recipe_state.look_fuel else {
            continue;
        };
        let morning = morning.clone();
        let view = if locks.is_empty() {
            None
        } else {
            let view = locks.supply_view(place, rules);
            Some(view.ok_or_else(overflow)?)
        };
        let building = &view.as_ref().unwrap_or(place).buildings[index];
        let claims = supply::claimed_stock(rules, building, year, prices)?;
        let mut fuels = spare_fuel_with_claims(rules, building, &claims)?;
        for (good, held) in &mut fuels {
            held.left = held
                .left
                .min(morning.fuels.get(good).map_or(0, |held| held.left));
        }
        let tallow = if let Some(morning_tallow) = morning.tallow {
            let tallow_good = usize::try_from(morning_tallow.good).map_err(|_| overflow())?;
            let tallow_item = rules.goods.get(tallow_good).ok_or_else(overflow)?;
            let opened = building
                .recipe_state
                .pantry_milli
                .get(&tallow_item.id)
                .copied()
                .unwrap_or(0)
                .checked_sub(
                    crate::building_condition::reserved_building_pantry(building, tallow_good)
                        .ok_or_else(overflow)?,
                )
                .ok_or_else(overflow)?;
            let held = building.stock[tallow_good]
                .checked_mul(1000)
                .and_then(|whole| whole.checked_add(opened))
                .ok_or_else(overflow)?;
            let claimed = (&claims.total[tallow_good] * BigInt::from(1000)).ceil();
            let claimed = u64::try_from(claimed.to_integer())
                .map_err(|_| overflow())?
                .min(held);
            let free_now = held - claimed;
            Some(SpareTallow {
                good: morning_tallow.good,
                claimed,
                reserve: morning_tallow.reserve,
                left: free_now
                    .saturating_sub(morning_tallow.reserve)
                    .min(morning_tallow.left),
                opened: 0,
            })
        } else {
            None
        };
        place.buildings[index].recipe_state.look_fuel =
            LookFuel::Spare(MorningSpare { fuels, tallow });
    }
    Ok(())
}

/// The day is over: its answer, what its noon had for sale and what it was asked to make hold no longer.
pub(crate) fn forget(place: &mut PlaceState) {
    for building in &mut place.buildings {
        building.recipe_state.look_fuel = LookFuel::NotAsked;
        building.recipe_state.look_lots.clear();
        building.recipe_state.to_order.orders.clear();
        building.recipe_state.to_order.homes.clear();
    }
}

/// What a look ahead pays for `good` by use, as far as [`reckon`] has recorded it: the thousandths to pay, and the whole units among
/// those opened that are not to be paid as such.
pub(crate) fn paid_by_use(spare: Option<&SpareFuel>, good: usize) -> (u64, u64) {
    let held = u32::try_from(good).ok().and_then(|good| spare?.get(&good));
    held.map_or((0, 0), |held| (held.look.charged, held.look.opened))
}

/// The heat that the method burnt in a look ahead, in millionths of a unit of heat.
pub(crate) fn burnt_heat(rules: &Rules, spare: Option<&SpareFuel>) -> u128 {
    heat_of(rules, spare, |held| held.look.burnt)
}

fn heat_of(rules: &Rules, spare: Option<&SpareFuel>, part: impl Fn(&Spare) -> u64) -> u128 {
    let held = spare.into_iter().flatten();
    held.filter_map(|(&good, held)| {
        let item = rules.goods.get(usize::try_from(good).ok()?)?;
        Some(u128::from(part(held)) * item.category_supplied("fuel", 1))
    })
    .sum()
}

/// Reckon in a look ahead what one piece of work pays for a fuel by use, in thousandths.
///
/// # Errors
/// Returns an error if the account overflows or more is taken than opened.
pub(crate) fn reckon(
    spare: &mut SpareFuel,
    good: usize,
    taken: Taken,
    own: bool,
) -> Result<u64, DataError> {
    let held = u32::try_from(good)
        .ok()
        .and_then(|good| spare.get_mut(&good));
    held.map_or(Some(0), |held| held.look.take(taken, own))
        .ok_or_else(|| missing_data("fuel.after_homes".into(), "invalid fuel account"))
}

/// The answer for a building of `place` when work is weighed rather than done: this morning's, or if nobody asked then, the one the
/// place gives now. None when no method of its kind works on spare fuel, none is spare, or a home lacks a month of heat.
///
/// A look outside a day's sequence has no book of contracts at hand, so it knows no locks.
///
/// # Errors
/// Returns an error for invalid shares, stock, rules or prices.
pub(crate) fn weighed(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    year: u16,
    prices: &[u64],
) -> Result<Option<MorningSpare>, DataError> {
    let building = &place.buildings[index];
    if !could_work_on_spare(rules, building) {
        return Ok(None);
    }
    match &building.recipe_state.look_fuel {
        LookFuel::Refused => return Ok(None),
        LookFuel::Spare(spare) => {
            let some = spare.fuels.values().any(|held| held.left > 0);
            return Ok(some.then(|| spare.clone()));
        }
        LookFuel::NotAsked => {}
    }
    let holds = rules
        .goods
        .iter()
        .zip(&building.stock)
        .any(|(good, &units)| {
            is_home_fuel(good)
                && (units > 0
                    || building
                        .recipe_state
                        .pantry_milli
                        .get(&good.id)
                        .is_some_and(|&n| n > 0))
        });
    if !holds {
        return Ok(None);
    }
    let claims = supply::claimed_stock(rules, building, year, prices)?;
    let fuels = spare_fuel_with_claims(rules, building, &claims)?;
    if fuels.values().all(|held| held.left == 0)
        || !homes_have_a_month(rules, place, index, &PlaceEstateLocks::default())?
    {
        return Ok(None);
    }
    let tallow = spare_tallow_with_claims(rules, place, index, building, year, prices, &claims)?;
    Ok(Some(MorningSpare { fuels, tallow }))
}

/// Store a [`weighed`] answer on `building`'s recipe state.
pub(crate) fn set_weighed(building: &mut BuildingState, spare: Option<MorningSpare>) {
    if let Some(spare) = spare {
        building.recipe_state.spare_fuel = Some(spare.fuels);
        building.recipe_state.spare_tallow = spare.tallow;
    } else {
        building.recipe_state.spare_fuel = None;
        building.recipe_state.spare_tallow = None;
    }
}

/// `place`'s building with the answer in it, for a look ahead: every projection of the look starts from a copy of it, so that the
/// answer and the fuel are those of the day of the look. None as in [`weighed`].
///
/// # Errors
/// Returns an error for invalid shares, stock, rules or prices.
pub(crate) fn asked(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    year: u16,
    prices: &[u64],
) -> Result<Option<BuildingState>, DataError> {
    let spare = weighed(rules, place, index, year, prices)?;
    Ok(spare.map(|spare| {
        let mut asked = place.buildings[index].clone();
        set_weighed(&mut asked, Some(spare));
        asked
    }))
}

/// What `building` holds of each fuel of an account, in thousandths of whole and opened stock.
pub(crate) fn held(
    rules: &Rules,
    building: &BuildingState,
    spare: Option<&SpareFuel>,
) -> BTreeMap<usize, u64> {
    let goods = spare.into_iter().flat_map(BTreeMap::keys);
    goods
        .filter_map(|&good| {
            let good = usize::try_from(good).ok()?;
            let id = &rules.goods.get(good)?.id;
            let opened = building.recipe_state.pantry_milli.get(id).copied();
            let whole = building.stock.get(good)?.checked_mul(1000)?;
            Some((good, whole.checked_add(opened.unwrap_or(0))?))
        })
        .collect()
}

/// Take what upkeep used between `before` and `now` out of the account, from what other work claims first.
pub(crate) fn spend_upkeep(
    spare: Option<&mut SpareFuel>,
    before: &BTreeMap<usize, u64>,
    now: &BTreeMap<usize, u64>,
) {
    let Some(spare) = spare else { return };
    for (good, &was) in before {
        let used = was.saturating_sub(now.get(good).copied().unwrap_or(0));
        spend(spare, *good, used, false);
    }
}
