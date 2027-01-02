//! Food targets.

#[cfg(test)]
use super::resolved_owner_shares_readonly;
use super::{
    BTreeMap, DataError, PlaceState, PopState, Rules, TasteSnapshot, culture_goods, diet_classes,
    food_energy, largest_remainder, missing_data,
    pop_diets::{class_diet, class_orders, diet_kcal},
    pop_market_holding, spoilage,
};
use crate::food_lots::{FoodLots, HomeFood};
use crate::home_goods::HomeParts;

/// A place's yearly units of a food: the sum of its pops' amounts, which the start's orders
/// (`projected_pop_order_units`) are built from.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn projected_buy_units(
    rules: &Rules,
    pops: &[PopState],
    good_id: &str,
) -> Result<u128, DataError> {
    let good_index = rules
        .goods
        .iter()
        .position(|good| good.id == good_id)
        .ok_or_else(|| missing_data(format!("goods.{good_id}"), "definition is missing"))?;
    let mut total = 0_u128;
    for pop in pops {
        total = total
            .checked_add(projected_pop_food_units(rules, pop, good_index)?)
            .ok_or_else(|| missing_data("projection".to_owned(), "diet demand sum overflow"))?;
    }
    Ok(total)
}

/// The whole units of a food one pop's diet asks for in a year, rounded down.
pub(super) fn projected_pop_food_units(
    rules: &Rules,
    pop: &PopState,
    good_index: usize,
) -> Result<u128, DataError> {
    let good = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("projection".to_owned(), "good index is outside rules"))?;
    if good.kcal == 0 {
        return Ok(0);
    }
    let shares = rules
        .diet_profiles
        .get(&pop.kind)
        .ok_or_else(|| missing_data(format!("diet_profiles.{}", pop.kind), "profile is missing"))?;
    if shares
        .keys()
        .any(|id| !rules.goods.iter().any(|good| &good.id == id))
    {
        let people = pop
            .workers
            .checked_add(pop.dependents)
            .ok_or_else(|| missing_data("projection".into(), "population sum overflow"))?;
        return default_class_food_orders(rules, shares, people, 365)?
            .get(good_index)
            .copied()
            .ok_or_else(|| missing_data("projection".into(), "good index is outside rules"));
    }
    let normalized = normalized_diet_shares(rules, shares)?;
    let share = normalized.get(good_index).copied().unwrap_or(0);
    if share == 0 {
        return Ok(0);
    }
    let people = pop
        .workers
        .checked_add(pop.dependents)
        .ok_or_else(|| missing_data("projection".to_owned(), "population sum overflow"))?;
    let numerator = u128::from(people)
        .checked_mul(365)
        .and_then(|value| value.checked_mul(2400))
        .and_then(|value| value.checked_mul(u128::from(share)))
        .ok_or_else(|| missing_data("projection".to_owned(), "diet demand overflow"))?;
    let denominator = 1000_u128
        .checked_mul(u128::from(good.kcal))
        .ok_or_else(|| missing_data("projection".to_owned(), "diet denominator overflow"))?;
    Ok(numerator / denominator)
}

/// The whole units of a good one pop orders for a year when the opening places levels: the larger
/// of its food amount and its comfort amount, as the live market takes the larger within a pop.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn projected_pop_order_units(
    rules: &Rules,
    pop: &PopState,
    good_index: usize,
) -> Result<u128, DataError> {
    let people = pop
        .workers
        .checked_add(pop.dependents)
        .ok_or_else(|| missing_data("projection".to_owned(), "population sum overflow"))?;
    let food = projected_pop_food_units(rules, pop, good_index)?;
    let comfort = tier_target_units_for_days(rules, &pop.kind, people, good_index, 1, 365)?.max(
        tier_target_units_for_days(rules, &pop.kind, people, good_index, 2, 365)?,
    );
    let salt = food_energy::table_salt_for_a_year(&rules.goods[good_index], people);
    Ok(food.max(comfort).max(salt))
}

/// Compute the complete yearly order once, sharing a class allocation across goods.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn projected_pop_orders(rules: &Rules, pop: &PopState) -> Result<Vec<u128>, DataError> {
    let people = pop
        .workers
        .checked_add(pop.dependents)
        .ok_or_else(|| missing_data("projection".into(), "population sum overflow"))?;
    let profile = rules
        .diet_profiles
        .get(&pop.kind)
        .ok_or_else(|| missing_data(format!("diet_profiles.{}", pop.kind), "profile is missing"))?;
    let class_food = if profile
        .keys()
        .any(|id| !rules.goods.iter().any(|good| &good.id == id))
    {
        Some(default_class_food_orders(rules, profile, people, 365)?)
    } else {
        None
    };
    projected_orders_with(rules, pop, |index| match &class_food {
        Some(food) => Ok(food[index]),
        None => projected_pop_food_units(rules, pop, index),
    })
}

/// A pop's yearly order of every good when its diet asks for `food` of it: the larger of its food, its comfort and its table
/// salt, as the live market takes the larger within a pop.
pub(super) fn projected_orders_with(
    rules: &Rules,
    pop: &PopState,
    food: impl Fn(usize) -> Result<u128, DataError>,
) -> Result<Vec<u128>, DataError> {
    let people = pop
        .workers
        .checked_add(pop.dependents)
        .ok_or_else(|| missing_data("projection".into(), "population sum overflow"))?;
    (0..rules.goods.len())
        .map(|index| {
            let comfort = tier_target_units_for_days(rules, &pop.kind, people, index, 1, 365)?.max(
                tier_target_units_for_days(rules, &pop.kind, people, index, 2, 365)?,
            );
            let salt = food_energy::table_salt_for_a_year(&rules.goods[index], people);
            Ok(food(index)?.max(comfort).max(salt))
        })
        .collect()
}

pub(super) fn food_target_units(
    rules: &Rules,
    pop_kind: &str,
    people: u64,
    good_index: usize,
    days: u64,
) -> Result<u128, DataError> {
    let good = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("market.good".to_owned(), "good index is outside rules"))?;
    if good.kcal == 0 || people == 0 {
        return Ok(0);
    }
    let profile = rules
        .diet_profiles
        .get(pop_kind)
        .ok_or_else(|| missing_data(format!("diet_profiles.{pop_kind}"), "profile is missing"))?;
    if profile
        .keys()
        .any(|id| !rules.goods.iter().any(|good| &good.id == id))
    {
        return default_class_food_orders(rules, profile, people, days)?
            .get(good_index)
            .copied()
            .ok_or_else(|| missing_data("market.good".into(), "good index is outside rules"));
    }
    let shares = normalized_diet_shares(rules, profile)?;
    let share = u128::from(shares[good_index]);
    if share == 0 {
        return Ok(0);
    }
    let need = u128::from(people)
        .checked_mul(2400)
        .ok_or_else(|| missing_data("market.need".to_owned(), "daily need overflow"))?;
    let numerator = share
        .checked_mul(need)
        .and_then(|value| value.checked_mul(u128::from(days)))
        .ok_or_else(|| {
            missing_data("market.food_target".to_owned(), "target numerator overflow")
        })?;
    let denominator = 1000_u128
        .checked_mul(u128::from(good.kcal))
        .ok_or_else(|| {
            missing_data(
                "market.food_target".to_owned(),
                "target denominator overflow",
            )
        })?;
    let whole = numerator / denominator;
    whole
        .checked_add(u128::from(numerator % denominator != 0))
        .ok_or_else(|| missing_data("market.food_target".to_owned(), "target units overflow"))
}

pub(super) fn default_class_food_orders(
    rules: &Rules,
    profile: &BTreeMap<String, u16>,
    people: u64,
    days: u64,
) -> Result<Vec<u128>, DataError> {
    class_orders(
        rules,
        people,
        &class_diet(rules, profile, diet_kcal(people, days)?)?,
        &[],
    )
}

/// The units of a good that a pop wants in one tier.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn tier_target_units(
    rules: &Rules,
    pop_kind: &str,
    people: u64,
    good_index: usize,
    tier: usize,
) -> Result<u128, DataError> {
    let good = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("market.good".into(), "good index is outside rules"))?;
    let days = spoilage::keep_days(good.spoil_ppm)
        .ok_or_else(|| missing_data("market.good".into(), "invalid spoilage rate"))?
        .map_or(240, |keep| u128::from(keep).min(240));
    tier_target_units_for_days(rules, pop_kind, people, good_index, tier, days)
}

/// A comfort tier's target units for `days` of the pop's need.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn tier_target_units_for_days(
    rules: &Rules,
    pop_kind: &str,
    people: u64,
    good_index: usize,
    tier: usize,
    days: u128,
) -> Result<u128, DataError> {
    let good = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("market.good".to_owned(), "good index is outside rules"))?;
    let pop_type = rules
        .pop_types
        .iter()
        .find(|pop| pop.id == pop_kind)
        .ok_or_else(|| {
            missing_data(
                format!("pop_types.{pop_kind}"),
                "population type is missing",
            )
        })?;
    let (tier_name, expectation, value) = match tier {
        1 => (
            "niceties",
            pop_type.niceties_expectation_pm,
            good.niceties_centi,
        ),
        2 => (
            "luxuries",
            pop_type.luxuries_expectation_pm,
            good.luxuries_centi,
        ),
        _ => {
            return Err(missing_data(
                "market.tier".to_owned(),
                "tier index must be 1 or 2",
            ));
        }
    };
    let share = rules
        .comfort_profiles
        .get(pop_kind)
        .and_then(|profile| profile.get(tier_name))
        .and_then(|shares| {
            shares.get(&good.id).or_else(|| {
                // A class's share is ordered as its first member at the rules' prices (CK-729).
                let (class, share) = shares
                    .iter()
                    .find(|(class, _)| good.category_supplied(class, 1) > 0)?;
                let members = crate::meal_energy::class_burning_order(rules, class, &[]);
                (members.first()?.0 == good_index).then_some(share)
            })
        })
        .copied()
        .unwrap_or(0);
    if expectation == 0 || share == 0 || value == 0 || people == 0 {
        return Ok(0);
    }
    let need = u128::from(people)
        .checked_mul(100)
        .ok_or_else(|| missing_data("market.need".to_owned(), "daily need overflow"))?;
    if days < 240 {
        let numerator = need
            .checked_mul(u128::from(expectation))
            .and_then(|n| n.checked_mul(days))
            .and_then(|n| n.checked_mul(u128::from(share)))
            .ok_or_else(|| missing_data("market.tier_want".into(), "want numerator overflow"))?;
        let denominator = 1_000_000_u128
            .checked_mul(u128::from(value))
            .ok_or_else(|| missing_data("market.tier_want".into(), "want denominator overflow"))?;
        return Ok(numerator / denominator + u128::from(numerator % denominator != 0));
    }
    let tier_target = u128::from(expectation)
        .checked_mul(need)
        .and_then(|target| target.checked_mul(days))
        .ok_or_else(|| missing_data("market.tier_target".to_owned(), "target overflow"))?
        / 1000;
    let numerator = u128::from(share)
        .checked_mul(tier_target)
        .ok_or_else(|| missing_data("market.tier_want".to_owned(), "want numerator overflow"))?;
    let denominator = 1000_u128
        .checked_mul(u128::from(value))
        .ok_or_else(|| missing_data("market.tier_want".to_owned(), "want denominator overflow"))?;
    let whole = numerator / denominator;
    whole
        .checked_add(u128::from(numerator % denominator != 0))
        .ok_or_else(|| missing_data("market.tier_want".to_owned(), "want units overflow"))
}

/// A pop's target for a good: the larger of its 240-day food target and its comfort target.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn pop_target_units(
    rules: &Rules,
    pop_kind: &str,
    people: u64,
    good_index: usize,
) -> Result<u128, DataError> {
    let target = food_target_units(rules, pop_kind, people, good_index, 240)?;
    let comfort_target = tier_target_units(rules, pop_kind, people, good_index, 1)?
        .max(tier_target_units(rules, pop_kind, people, good_index, 2)?);
    Ok(target.max(comfort_target))
}

/// A home's food target in kcal, and its daily use.
pub(crate) fn food_total(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
) -> Result<(u128, u64), DataError> {
    let burn = home_burn(rules, place, pop_index)?;
    food_total_at(rules, place, pop_index, burn.total, (None, None))
}

/// The same with the home's lots in the buildings as they are divided here, and once these have left its own store and accounts.
fn food_total_after(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    lots: &FoodLots,
    deductions: Option<&[HomeParts]>,
) -> Result<(u128, u64), DataError> {
    let burn = home_burn(rules, place, pop_index)?.total;
    food_total_at(rules, place, pop_index, burn, (Some(lots), deductions))
}

fn home_burn(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
) -> Result<food_energy::HouseholdBurn, DataError> {
    if pop_index >= place.pops.len() {
        return Err(missing_data("market.pop".into(), "unknown pop"));
    }
    food_energy::household_burn(rules, place, pop_index)
        .ok_or_else(|| missing_data("market.food".into(), "invalid cohort"))
}

/// The same for a home whose day's burn is known.
fn food_total_at(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    burn: u64,
    (lots, deductions): (Option<&FoodLots>, Option<&[HomeParts]>),
) -> Result<(u128, u64), DataError> {
    let all_home = if burn == 0 {
        food_energy::all_home_burn(rules, place, pop_index)
            .ok_or_else(|| missing_data("market.food".into(), "invalid home cohort"))?
    } else {
        burn
    };
    let ahead = food_energy::FoodAhead::after(rules, place, pop_index, lots, deductions)
        .ok_or_else(|| missing_data("market.food".into(), "invalid inbound cargo or date"))?;
    let target = food_energy::household_target(&rules.food_energy, burn, all_home, &ahead)
        .ok_or_else(|| missing_data("market.food".into(), "invalid target"))?;
    let daily = if burn == 0 { all_home } else { burn };
    Ok((target, daily))
}

/// What a home counts on beside its own store and accounts, by good in kcal: its opened food, and its lots in the buildings.
struct Beside {
    pantry: Vec<u128>,
    /// The opened food and the lots together. The opened food is spent first.
    all: Vec<u128>,
}

impl Beside {
    fn of(rules: &Rules, pop: &PopState, pop_index: usize, lots: &FoodLots) -> Option<Self> {
        let opened = |good: usize| {
            let opened = pop.consumption.pantry_kcal.get(good).copied();
            rules.goods[good].ready_part(opened.unwrap_or(0))
        };
        let pantry: Vec<_> = (0..rules.goods.len())
            .map(|good| u128::from(opened(good)))
            .collect();
        let barn = crate::food_lots::lots_kcal(lots, rules, pop_index)?;
        let all = barn.iter().zip(&pantry);
        let all = all
            .map(|(barn, pantry)| barn.checked_add(*pantry))
            .collect::<Option<_>>()?;
        Some(Self { pantry, all })
    }

    /// A home's food, from its targets and the kcal it counts on beside its own store.
    fn home(&self, targets: Vec<u128>, counted: impl Iterator<Item = u128>) -> HomeFood {
        HomeFood {
            targets,
            barn: counted
                .zip(&self.pantry)
                .map(|(counted, pantry)| counted.saturating_sub(*pantry))
                .collect(),
            mends: Vec::new(),
            mend_plan: None,
            orders: Vec::new(),
            known: None,
            grain: crate::food_plan::Kept::default(),
        }
    }
}

/// First-pass inputs and rule 4d ranking preserved for a home that has `CK-799` first purchases,
/// so `GroupMarket::share_out_again` can walk the same order bounded by live offers (CK-834).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeMendPlan {
    pub(crate) needs: food_energy::plate::Needs,
    pub(crate) burn: u64,
    pub(crate) kcal: u128,
    pub(crate) daily: u64,
    pub(crate) short: [bool; 5],
    pub(crate) counted: Vec<u128>,
    pub(crate) room: Vec<u128>,
    pub(crate) ranking: Vec<food_energy::mends::RankedFood>,
    pub(crate) culture: Vec<culture_goods::CultureGood>,
    pub(crate) present: Vec<bool>,
}

/// What the diet's orders are made for: the plan's calories and each food's limit, less what a home short of a nutrient buys first.
struct DietRoom {
    kcal: u128,
    daily: u64,
    /// Units of each good that the home buys first.
    first: Vec<u128>,
    /// Whether the noon may order again for the classes (CK-874).
    keep: bool,
}

fn holding_after_deductions(
    place: &PlaceState,
    pop_index: usize,
    good: usize,
    deductions: Option<&[HomeParts]>,
) -> Result<u128, DataError> {
    let held = pop_market_holding(place, pop_index, good)?;
    let drawn = deductions.and_then(|rows| rows.get(good));
    held.checked_sub(drawn.map_or(0, HomeParts::units).into())
        .ok_or_else(|| missing_data("market.food".into(), "food target overflow"))
}

/// What a home's food target makes of its lots, opened food, store and accounts, with its culture's taste where there is one.
pub(crate) fn home_food(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    taste: Option<&TasteSnapshot<'_>>,
    lots: &FoodLots,
) -> Result<HomeFood, DataError> {
    home_food_with_plan(rules, place, pop_index, taste, lots, false, None)
}

/// Same as [`home_food`], deducting already-drawn personal/account whole units without cloning `PlaceState`.
pub(crate) fn home_food_with_deductions(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    taste: Option<&TasteSnapshot<'_>>,
    lots: &FoodLots,
    deductions: Option<&[HomeParts]>,
) -> Result<HomeFood, DataError> {
    home_food_with_plan(rules, place, pop_index, taste, lots, false, deductions)
}

/// Like [`home_food`], retaining `HomeMendPlan` when `mends` is non-empty for live exchange second sharing (`CK-834`).
pub(crate) fn home_food_for_exchange(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    taste: Option<&TasteSnapshot<'_>>,
    lots: &FoodLots,
) -> Result<HomeFood, DataError> {
    home_food_with_plan(rules, place, pop_index, taste, lots, true, None)
}

fn home_food_with_plan(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    taste: Option<&TasteSnapshot<'_>>,
    lots: &FoodLots,
    keep_mend_plan: bool,
    deductions: Option<&[HomeParts]>,
) -> Result<HomeFood, DataError> {
    let mut home = ordinary_home_food(
        rules,
        place,
        pop_index,
        taste,
        lots,
        keep_mend_plan,
        deductions,
    )?;
    crate::food_plan::keep_grain(rules, place, pop_index, lots, deductions, &mut home)?;
    Ok(home)
}

/// The same without the grain that it keeps for its last resort (CK-894).
fn ordinary_home_food(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    taste: Option<&TasteSnapshot<'_>>,
    lots: &FoodLots,
    keep_mend_plan: bool,
    deductions: Option<&[HomeParts]>,
) -> Result<HomeFood, DataError> {
    let pop = place
        .pops
        .get(pop_index)
        .ok_or_else(|| missing_data("market.pop".into(), "unknown pop"))?;
    if let Some(taste) = taste {
        let culture = taste
            .cultures
            .get(&pop.culture)
            .ok_or_else(|| missing_data("market.culture".into(), "culture is missing"))?;
        return cultured_home_food(
            rules,
            place,
            pop_index,
            culture,
            taste,
            lots,
            keep_mend_plan,
            deductions,
        );
    }
    let profile = rules
        .diet_profiles
        .get(&pop.kind)
        .ok_or_else(|| missing_data(format!("diet_profiles.{}", pop.kind), "profile is missing"))?;
    if profile
        .keys()
        .any(|id| !rules.goods.iter().any(|good| &good.id == id))
    {
        let culture = vec![
            culture_goods::CultureGood {
                known: true,
                factor_pm: 1000,
                used_year: 0,
                wanted_year: 0,
                arrival: None,
                comparison: None,
                skipped_year: None,
            };
            rules.goods.len()
        ];
        let (kcal, daily) = food_total_after(rules, place, pop_index, lots, deductions)?;
        let first = vec![0; rules.goods.len()];
        let keep = keep_mend_plan;
        let room = DietRoom {
            kcal,
            daily,
            first,
            keep,
        };
        let present = vec![false; rules.goods.len()];
        return class_home_food(
            rules,
            place,
            pop_index,
            (&culture, &present),
            lots,
            &room,
            deductions,
        );
    }
    let shares = normalized_diet_shares(rules, profile)?;
    let (target, daily) = food_total_after(rules, place, pop_index, lots, deductions)?;
    let beside = Beside::of(rules, pop, pop_index, lots)
        .ok_or_else(|| missing_data("market.food".into(), "food target overflow"))?;
    direct_food(rules, &shares, target, &beside, daily)
}

/// The home's food targets without a culture's taste, against the lots of the place as it stands.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn live_food_targets(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
) -> Result<Vec<u128>, DataError> {
    let lots = crate::food_lots::divide_lots(rules, place, &place.prices_milli)?;
    Ok(home_food(rules, place, pop_index, None, &lots)?.targets)
}

/// The whole units of each good a pop wants of a diet of direct goods (CK-538 rules 3, 18 and 19): the kcal target
/// shared among the goods by their shares by the largest remainder, each held to its keep days' allowance, which is
/// kept exact up to the one rounding up to a whole unit, less what is already held.
fn direct_food(
    rules: &Rules,
    shares: &[u64],
    target: u128,
    beside: &Beside,
    daily: u64,
) -> Result<HomeFood, DataError> {
    let overflow = || missing_data("market.food".into(), "target overflow");
    let weights = rules
        .goods
        .iter()
        .zip(shares)
        .map(|(good, &share)| if good.kcal == 0 { 0 } else { u128::from(share) })
        .collect::<Vec<_>>();
    let parts = diet_classes::share_out(target, &weights).ok_or_else(overflow)?;
    let rows = rules
        .goods
        .iter()
        .enumerate()
        .map(|(i, good)| {
            if good.kcal == 0 || shares[i] == 0 {
                return Ok((0, 0));
            }
            let mut share_target = parts[i];
            if let Some(days) = spoilage::keep_days(good.spoil_ppm)
                .ok_or_else(|| missing_data("market.food".into(), "invalid spoilage rate"))?
                && days < 366
            {
                let units = u128::from(daily)
                    .checked_mul(u128::from(shares[i]))
                    .and_then(|kcal| kcal.checked_mul(u128::from(days)))
                    .ok_or_else(overflow)?
                    .div_ceil(
                        1000_u128
                            .checked_mul(u128::from(good.kcal))
                            .ok_or_else(overflow)?,
                    );
                share_target = share_target.min(
                    units
                        .checked_mul(u128::from(good.kcal))
                        .ok_or_else(overflow)?,
                );
            }
            let counted = share_target.min(beside.all[i]);
            let units = (share_target - counted).div_ceil(u128::from(good.kcal));
            Ok((units, counted))
        })
        .collect::<Result<Vec<_>, DataError>>()?;
    let (targets, counted): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
    Ok(beside.home(targets, counted.into_iter()))
}

/// The direct foods' targets where a home counts on `other` kcal beside its own store.
#[cfg(test)]
pub(super) fn direct_food_targets(
    rules: &Rules,
    shares: &[u64],
    target: u128,
    other: &[u128],
    daily: u64,
) -> Result<Vec<u128>, DataError> {
    let beside = Beside {
        pantry: vec![0; other.len()],
        all: other.to_vec(),
    };
    Ok(direct_food(rules, shares, target, &beside, daily)?.targets)
}

/// The live food targets for a cultural profile and this snapshot's presence signals.
///
/// # Errors
/// Rejects missing profile data, invalid populations, and arithmetic overflow.
pub fn live_food_targets_cultured(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    culture: &[culture_goods::CultureGood],
    present: &[bool],
) -> Result<Vec<u128>, DataError> {
    let lots = if crate::food_plan::milling_active(rules) {
        crate::food_plan::work::lots_of(&place.food_day, rules, place)?
    } else {
        std::sync::Arc::new(crate::food_lots::divide_lots(
            rules,
            place,
            &place.prices_milli,
        )?)
    };
    let (kcal, daily) = food_total_after(rules, place, pop_index, &lots, None)?;
    let first = vec![0; rules.goods.len()];
    let room = DietRoom {
        kcal,
        daily,
        first,
        keep: false,
    };
    Ok(diet_home_food(
        rules,
        place,
        pop_index,
        (culture, present),
        &lots,
        &room,
        None,
    )?
    .targets)
}

/// A home's food with its culture's taste: first what mends a nutrient its body is short of (CK-799), then the diet on the calories
/// that are left.
#[expect(
    clippy::too_many_arguments,
    reason = "Passes optional mend-plan retention and zero-clone deductions through the home food planner."
)]
fn cultured_home_food(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    culture: &[culture_goods::CultureGood],
    taste: &TasteSnapshot<'_>,
    lots: &FoodLots,
    keep_mend_plan: bool,
    deductions: Option<&[HomeParts]>,
) -> Result<HomeFood, DataError> {
    let burn = home_burn(rules, place, pop_index)?;
    let after = (Some(lots), deductions);
    let (kcal, daily) = food_total_at(rules, place, pop_index, burn.total, after)?;
    let known = (culture, taste.present);
    let (mends, mend_plan) = home_mends_with_plan(
        rules,
        place,
        pop_index,
        known,
        taste.latitude_e4,
        lots,
        (kcal, daily, &burn),
        keep_mend_plan,
        deductions,
    )?;
    if mends.is_empty() {
        let room = DietRoom {
            kcal,
            daily,
            first: vec![0; rules.goods.len()],
            keep: keep_mend_plan,
        };
        return diet_home_food(rules, place, pop_index, known, lots, &room, deductions);
    }
    apply_mends_to_diet(
        rules,
        place,
        pop_index,
        known,
        lots,
        (kcal, daily, keep_mend_plan),
        mends,
        mend_plan,
        deductions,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Applies rule 5 diet targets after removing either pass-1 or pass-2 mend calories."
)]
fn apply_mends_to_diet(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    known: (&[culture_goods::CultureGood], &[bool]),
    lots: &FoodLots,
    (kcal, daily, keep): (u128, u64, bool),
    mends: Vec<food_energy::mends::Mend>,
    mend_plan: Option<Box<HomeMendPlan>>,
    deductions: Option<&[HomeParts]>,
) -> Result<HomeFood, DataError> {
    let mut room = DietRoom {
        kcal,
        daily,
        first: vec![0; rules.goods.len()],
        keep,
    };
    let overflow = || missing_data("market.food".into(), "food target overflow");
    for mend in &mends {
        room.first[mend.good] = mend.units;
        let kcal = mend.units.checked_mul(rules.goods[mend.good].kcal.into());
        room.kcal = kcal
            .and_then(|kcal| room.kcal.checked_sub(kcal))
            .ok_or_else(overflow)?;
    }
    let mut home = diet_home_food(rules, place, pop_index, known, lots, &room, deductions)?;
    let lots = crate::food_lots::lots_kcal(lots, rules, pop_index).ok_or_else(overflow)?;
    for mend in &mends {
        // On top of what it holds, of which it sells none, from its part of the buildings neither.
        let held = holding_after_deductions(place, pop_index, mend.good, deductions)?;
        let target = &mut home.targets[mend.good];
        let ordered = target.saturating_sub(held);
        *target = held
            .checked_add(mend.units)
            .and_then(|sum| sum.checked_add(ordered))
            .ok_or_else(overflow)?;
        home.barn[mend.good] = lots[mend.good];
    }
    home.mends = mends;
    home.mend_plan = mend_plan;
    Ok(home)
}

/// Recomputes a home's rule 4d/rule 5 `HomeFood` with its first food bounded by live offers (`CK-834`). Returns `None`
/// if no offered food gains any first units over `first_mends`.
///
/// # Errors
/// Returns an error for a home that does not fit the rules.
#[expect(
    clippy::too_many_arguments,
    reason = "Reuses the home's original unlocked holdings, rule 4d ranking and barn lots."
)]
pub fn revised_home_food(
    rules: &Rules,
    supply: &PlaceState,
    pop_index: usize,
    foods: &food_energy::plate::Foods,
    lots: &FoodLots,
    plan_data: &HomeMendPlan,
    first_mends: &[food_energy::mends::Mend],
    offered: &[u128],
) -> Result<Option<HomeFood>, DataError> {
    let fail = || missing_data("market.food".into(), "invalid revised mends or overflow");
    let plan = food_energy::mends::Plan {
        goods: &rules.goods,
        foods,
        needs: plan_data.needs,
        burn: plan_data.burn,
        kcal: plan_data.kcal,
        short: plan_data.short,
        counted: &plan_data.counted,
        room: &plan_data.room,
        prices: &supply.prices_milli,
    };
    let revised = plan
        .mends_on_offer(&plan_data.ranking, offered)
        .ok_or_else(fail)?;
    let gains_units = revised.iter().any(|mend| {
        let first = first_mends
            .iter()
            .find(|first| first.good == mend.good)
            .map_or(0, |first| first.units);
        mend.units > first
    });
    if !gains_units {
        return Ok(None);
    }
    let mut home = apply_mends_to_diet(
        rules,
        supply,
        pop_index,
        (&plan_data.culture, &plan_data.present),
        lots,
        (plan_data.kcal, plan_data.daily, true),
        revised,
        None,
        None,
    )?;
    crate::food_plan::keep_grain(rules, supply, pop_index, lots, None, &mut home)?;
    Ok(Some(home))
}

/// What a home buys before its diet's orders, where its body is short of a nutrient that its plan does not give it. Empty where nothing is
/// lacking, where the home is short of food to live on, and in the opening.
#[expect(
    clippy::too_many_arguments,
    reason = "Optionally retains pass-1 inputs and rule 4d ranking only for live exchange second sharing."
)]
fn home_mends_with_plan(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    (culture, present): (&[culture_goods::CultureGood], &[bool]),
    latitude_e4: Option<i32>,
    lots: &FoodLots,
    (kcal, daily, burn): (u128, u64, &food_energy::HouseholdBurn),
    keep_mend_plan: bool,
    deductions: Option<&[HomeParts]>,
) -> Result<(Vec<food_energy::mends::Mend>, Option<Box<HomeMendPlan>>), DataError> {
    let pop = &place.pops[pop_index];
    let short = food_energy::mends::short_of(&pop.consumption.nutrients);
    let Some(latitude) = latitude_e4 else {
        return Ok((Vec::new(), None));
    };
    if burn.total == 0
        || !short.contains(&true)
        || crate::food_plan::short_of_food_at_with_deductions(
            rules, place, pop_index, burn.total, deductions,
        )?
    {
        return Ok((Vec::new(), None));
    }
    let fail = || missing_data("market.food".into(), "invalid need or arithmetic overflow");
    if culture.len() != rules.goods.len() || present.len() != rules.goods.len() {
        return Err(fail());
    }
    let month = place.now.date().map_err(|_| fail())?.month;
    let needs = food_energy::plate::Needs {
        amounts: food_energy::household_needs(&rules.food_energy, burn).ok_or_else(fail)?,
        sun: food_energy::sun_millionths(&rules.food_energy, latitude, month).ok_or_else(fail)?,
    };
    let beside = Beside::of(rules, pop, pop_index, lots).ok_or_else(fail)?;
    let people = pop.workers.checked_add(pop.dependents).ok_or_else(fail)?;
    let mut counted = beside.all;
    let mut may = vec![0_u128; rules.goods.len()];
    let live = crate::live_species(rules);
    for (index, good) in rules
        .goods
        .iter()
        .enumerate()
        .filter(|(_, good)| good.kcal > 0)
    {
        let held = holding_after_deductions(place, pop_index, index, deductions)?;
        counted[index] = held
            .checked_mul(good.kcal.into())
            .and_then(|kcal| kcal.checked_add(counted[index]))
            .ok_or_else(fail)?;
        let bought = crate::food_lots::is_market_food(rules, &live, index);
        if bought && culture[index].known && present[index] {
            let limit = u128::from(good.pop_limit_milli) * u128::from(people) / 1000;
            may[index] = limit.saturating_sub(held);
        }
    }
    let foods = food_energy::plate::Foods::new(&rules.goods).ok_or_else(fail)?;
    let plan = food_energy::mends::Plan {
        goods: &rules.goods,
        foods: &foods,
        needs,
        burn: burn.total,
        kcal,
        short,
        counted: &counted,
        room: &may,
        prices: &place.prices_milli,
    };
    if !keep_mend_plan {
        let mends = plan.mends().ok_or_else(fail)?;
        return Ok((mends, None));
    }
    let (mends, ranking) = plan.mends_and_ranking().ok_or_else(fail)?;
    let mend_plan = (!mends.is_empty()).then(|| {
        Box::new(HomeMendPlan {
            needs,
            burn: burn.total,
            kcal,
            daily,
            short,
            counted,
            room: may,
            ranking,
            culture: culture.to_vec(),
            present: present.to_vec(),
        })
    });
    Ok((mends, mend_plan))
}

/// The orders of a diet that names goods only: what each `direct` target has above the units `held` of it.
fn named_orders(
    rows: &[culture_goods::ProfileRow],
    direct: &[u128],
    held: &[(usize, u128)],
) -> Vec<diet_classes::FoodOrder> {
    let lacking = held.iter().filter(|&&(good, held)| direct[good] > held);
    let mut orders: Vec<_> = lacking
        .map(|&(good, held)| diet_classes::FoodOrder {
            kind: if rows[good].known {
                diet_classes::FoodUseKind::Direct
            } else {
                diet_classes::FoodUseKind::Trial
            },
            good,
            units: direct[good] - held,
        })
        .collect();
    orders.sort_by_key(|order| order.kind);
    orders
}

/// A home's food by its culture's diet.
fn diet_home_food(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    (culture, present): (&[culture_goods::CultureGood], &[bool]),
    lots: &FoodLots,
    room: &DietRoom,
    deductions: Option<&[HomeParts]>,
) -> Result<HomeFood, DataError> {
    let fail = || {
        missing_data(
            "market.food".into(),
            "invalid cultural target or arithmetic overflow",
        )
    };
    let pop = place.pops.get(pop_index).ok_or_else(fail)?;
    let profile = rules.diet_profiles.get(&pop.kind).ok_or_else(fail)?;
    if profile
        .keys()
        .any(|id| !rules.goods.iter().any(|good| &good.id == id))
    {
        return class_home_food(
            rules,
            place,
            pop_index,
            (culture, present),
            lots,
            room,
            deductions,
        );
    }
    let rows = culture_goods::profile_rows(rules, profile, culture, present).ok_or_else(fail)?;
    let has_trial = rows.iter().any(|row| {
        !row.known && row.present && row.share_pm > 0 && rules.goods_foundation.trial_pm > 0
    });
    if profile.keys().any(|id| {
        rules.goods.iter().find(|good| &good.id == id).is_some_and(
            |good| matches!(spoilage::keep_days(good.spoil_ppm), Some(Some(days)) if days < 366),
        )
    }) {
        return class_home_food(
            rules,
            place,
            pop_index,
            (culture, present),
            lots,
            room,
            deductions,
        );
    }
    let shares = culture_goods::known_shares(&rows).ok_or_else(fail)?;
    let wealth = 500_u16
        .checked_add(pop.consumption.luxuries_pm / 2)
        .ok_or_else(fail)?;
    let total = room.kcal;
    let beside = Beside::of(rules, pop, pop_index, lots).ok_or_else(fail)?;
    let nominal = culture_goods::targets(total, &rows, rules.goods_foundation.trial_pm, wealth)
        .ok_or_else(fail)?;
    let mut direct = vec![0_u128; rules.goods.len()];
    let mut selected = Vec::new();
    let mut exact_rows = Vec::new();
    let mut all_counted = 0_u128;
    let mut counted = vec![0_u128; rules.goods.len()];
    for (index, good) in rules.goods.iter().enumerate() {
        if good.kcal == 0 {
            continue;
        }
        let held_units = holding_after_deductions(place, pop_index, index, deductions)?;
        // Food beyond the good's own target earns nothing.
        counted[index] = nominal[index].min(beside.all[index]);
        direct[index] = (nominal[index] - counted[index]).div_ceil(u128::from(good.kcal));
        let held = direct[index]
            .min(held_units)
            .checked_mul(u128::from(good.kcal))
            .and_then(|kcal| kcal.checked_add(counted[index]))
            .ok_or_else(fail)?;
        all_counted = all_counted.checked_add(held).ok_or_else(fail)?;
        selected.push((index, held_units));
        exact_rows.push(culture_goods::FoodRow {
            target_kcal: nominal[index],
            held_kcal: held,
            unit_kcal: good.kcal,
            share_ppm: u32::try_from(shares[index]).map_err(|_| fail())?,
            trial: !rows[index].known && rows[index].present && rows[index].share_pm > 0,
        });
    }
    if !has_trial {
        let orders = named_orders(&rows, &direct, &selected);
        let home = beside.home(direct, counted.into_iter());
        return Ok(HomeFood { orders, ..home });
    }
    let room = total.saturating_sub(all_counted);
    let orders = culture_goods::joint_food_orders(room, &exact_rows).ok_or_else(fail)?;
    for (&(index, held), order) in selected.iter().zip(orders) {
        direct[index] = if order == 0 {
            direct[index].min(held)
        } else {
            held.checked_add(order).ok_or_else(fail)?
        };
    }
    let orders = named_orders(&rows, &direct, &selected);
    let home = beside.home(direct, counted.into_iter());
    Ok(HomeFood { orders, ..home })
}

fn class_home_food(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    (culture, present): (&[culture_goods::CultureGood], &[bool]),
    lots: &FoodLots,
    room: &DietRoom,
    deductions: Option<&[HomeParts]>,
) -> Result<HomeFood, DataError> {
    let fail = || {
        missing_data(
            "market.food".into(),
            "invalid class target or arithmetic overflow",
        )
    };
    let pop = place.pops.get(pop_index).ok_or_else(fail)?;
    let profile = rules.diet_profiles.get(&pop.kind).ok_or_else(fail)?;
    if culture.len() != rules.goods.len() || present.len() != rules.goods.len() {
        return Err(fail());
    }
    let knowledge = culture
        .iter()
        .zip(present)
        .map(|(good, &present)| diet_classes::Knowledge {
            known: good.known,
            present,
            factor_pm: good.factor_pm,
        })
        .collect::<Vec<_>>();
    let wealth = 500_u16
        .checked_add(pop.consumption.luxuries_pm / 2)
        .ok_or_else(fail)?;
    let (total, daily_burn) = (room.kcal, room.daily);
    let beside = Beside::of(rules, pop, pop_index, lots).ok_or_else(fail)?;
    let prepared = diet_classes::prepare_diet(
        rules,
        profile,
        &knowledge,
        &place.prices_milli,
        total,
        rules.goods_foundation.trial_pm,
        wealth,
    )
    .ok_or_else(fail)?;
    let kcal = rules.goods.iter().map(|good| good.kcal).collect::<Vec<_>>();
    let held = (0..rules.goods.len())
        .map(|index| holding_after_deductions(place, pop_index, index, deductions))
        .collect::<Result<Vec<_>, _>>()?;
    let people = pop.workers.checked_add(pop.dependents).ok_or_else(fail)?;
    let limits = rules
        .goods
        .iter()
        .zip(&room.first)
        .map(|(good, first)| {
            (u128::from(good.pop_limit_milli) * u128::from(people) / 1000).saturating_sub(*first)
        })
        .collect::<Vec<_>>();
    let rates = rules
        .goods
        .iter()
        .map(|good| good.spoil_ppm)
        .collect::<Vec<_>>();
    // What the home has goes by its taste, and what it buys by the price of the calories (CK-874).
    let buying = prepared
        .to_buy(&kcal, &rates, &place.prices_milli)
        .ok_or_else(fail)?;
    let input = diet_classes::FoodConversion {
        total,
        kcal: &kcal,
        held: &held,
        other_kcal: &beside.all,
        person_limits: &limits,
        entries: &prepared.entries,
        trials: &prepared.targets.trials,
        buying: &buying,
    };
    let spoils =
        |good: &usize| matches!(spoilage::keep_days(rates[*good]), Some(Some(days)) if days < 366);
    let mut members = prepared.weights.iter().flat_map(|entry| &entry.members);
    let food = if input.trials.is_empty() || members.any(spoils) {
        let daily = diet_classes::daily_entry_use(
            u128::from(daily_burn),
            &prepared.weights,
            &knowledge,
            rules.goods_foundation.trial_pm,
            wealth,
        )
        .ok_or_else(fail)?;
        let keep = diet_classes::KeepRoom {
            rates: &rates,
            daily: &daily,
        };
        if input.trials.is_empty() {
            diet_classes::food_without_trials(&input, keep)
        } else {
            diet_classes::trial_orders_with_keep_days(&input, &prepared, keep)
        }
    } else {
        diet_classes::convert_food(&input)
    }
    .ok_or_else(fail)?;
    class_food(food, &beside, room.keep).ok_or_else(fail)
}

/// A home's food by a diet with classes. With `keep` it has what the noon needs to order again for them.
fn class_food(food: diet_classes::FoodUse, beside: &Beside, keep: bool) -> Option<HomeFood> {
    let targets = food
        .orders
        .iter()
        .zip(&food.units)
        .map(|(orders, units)| orders.checked_add(*units))
        .collect::<Option<Vec<_>>>()?;
    let of_class =
        |order: &diet_classes::FoodOrder| matches!(order.kind, diet_classes::FoodUseKind::Class(_));
    let kept = keep && food.by_use.iter().any(of_class);
    Some(HomeFood {
        orders: food.by_use,
        known: food.known.filter(|_| kept).map(Box::new),
        ..beside.home(targets, food.other.into_iter())
    })
}

pub(super) fn normalized_diet_shares(
    rules: &Rules,
    shares: &BTreeMap<String, u16>,
) -> Result<Vec<u64>, DataError> {
    let weights = rules
        .goods
        .iter()
        .map(|good| u64::from(shares.get(&good.id).copied().unwrap_or(0)))
        .collect::<Vec<_>>();
    largest_remainder(1000, &weights)
        .map_err(|problem| missing_data("diet profile".to_owned(), problem))
}

pub(crate) fn live_food_target_units(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    good_index: usize,
) -> Result<u128, DataError> {
    live_food_targets(rules, place, pop_index)?
        .get(good_index)
        .copied()
        .ok_or_else(|| missing_data("market.good".into(), "unknown good"))
}

/// How much of a good a home wants to hold.
///
/// # Errors
/// Returns an error for an inconsistent place.
pub fn live_pop_target_units(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    good_index: usize,
) -> Result<u128, DataError> {
    let food = live_food_target_units(rules, place, pop_index, good_index)?;
    let short_of_food = crate::food_plan::short_of_food(rules, place, place, pop_index)?;
    pop_target_from_food(
        rules,
        &place.pops[pop_index],
        good_index,
        food,
        short_of_food,
    )
}

/// What a pop wishes to hold of a good: the largest of its `food` target, its comforts and, unless it is short of food, a year of
/// table salt.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn pop_target_from_food(
    rules: &Rules,
    pop: &PopState,
    good_index: usize,
    food: u128,
    short_of_food: bool,
) -> Result<u128, DataError> {
    let people = pop
        .workers
        .checked_add(pop.dependents)
        .ok_or_else(|| missing_data("market.pop.size".into(), "population overflow"))?;
    let comfort = tier_target_units(rules, &pop.kind, people, good_index, 1)?
        .max(tier_target_units(rules, &pop.kind, people, good_index, 2)?);
    let salt = if short_of_food {
        0
    } else {
        food_energy::table_salt_for_a_year(&rules.goods[good_index], people)
    };
    Ok(food.max(comfort).max(salt))
}

#[cfg(test)]
mod parity_tests {
    use super::*;

    #[test]
    fn readonly_owner_shares_match_the_written_ones_and_a_bad_cohort_fails_first() {
        let rules = ck_economy::fixtures::shipped();
        let oats = ck_economy::fixtures::good(&rules, "oats");
        let mut place = ck_economy::fixtures::place(&rules, 3);
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 0);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        place.buildings[farm].stock[oats] = 25;
        place.pops[0].stock[oats] = 10;
        // Add a stocked collapsed ruin with two equal ruin owners and a chained storehouse.
        let ruin = crate::swap_tests::add_building(&rules, &mut place, "farm", 0);
        place.buildings[ruin].condition.ruins_only = true;
        place.buildings[ruin].condition.ruin_owners = BTreeMap::from([(0, 500), (1, 500)]);
        place.buildings[ruin].stock[oats] = 40;
        let store = crate::swap_tests::add_building(&rules, &mut place, "storehouse", 0);
        place.buildings[store].stock[oats] = 20;
        crate::tests::prepare_test_people(&mut place);

        // `resolved_owner_shares_readonly` must match `resolve_owner_shares` on every building,
        // including stocked ruins and chained storehouses.
        let mut resolved_copy = place.clone();
        for index in 0..place.buildings.len() {
            let expected = crate::resolve_owner_shares(&mut resolved_copy, index).unwrap();
            let (actual, abandoned) = resolved_owner_shares_readonly(&place, index).unwrap();
            assert_eq!(actual, expected);
            assert_eq!(abandoned, resolved_copy.buildings[index].abandoned);
        }
        assert_eq!(
            resolved_owner_shares_readonly(&place, ruin).unwrap().0,
            vec![500, 500, 0]
        );

        let culture = vec![
            culture_goods::CultureGood {
                known: true,
                factor_pm: 1000,
                used_year: 0,
                wanted_year: 0,
                arrival: None,
                comparison: None,
                skipped_year: None,
            };
            rules.goods.len()
        ];
        let present = vec![true; rules.goods.len()];
        // A missing employment entry fails where the farm's food is divided, before any home is read, and for every reader alike.
        let mut bad_emp = place.clone();
        bad_emp.buildings[farm].employment.pop();
        let err = live_food_targets(&rules, &bad_emp, 2).unwrap_err();
        assert_eq!(err.entry, "ownership");
        let err_cultured =
            live_food_targets_cultured(&rules, &bad_emp, 2, &culture, &present).unwrap_err();
        assert_eq!(err_cultured, err);
    }

    #[test]
    fn chained_unowned_storehouses_memoize_without_exponential_blowup() {
        let rules = ck_economy::fixtures::shipped();
        let mut place = ck_economy::fixtures::place(&rules, 3);
        // 25 initially unowned, unstaffed storehouses resolve in strictly O(N) calls (one per
        // building) via cumulative `served_prefix`, with zero predecessor revisits or clones.
        for _ in 0..25 {
            crate::swap_tests::add_building(&rules, &mut place, "storehouse", 0);
        }
        crate::tests::prepare_test_people(&mut place);
        let mut resolved_copy = place.clone();
        let mut memo =
            crate::ownership_shares::ReadonlyMemo::new(place.buildings.len(), place.pops.len());
        for index in 0..place.buildings.len() {
            let expected = crate::resolve_owner_shares(&mut resolved_copy, index).unwrap();
            let actual =
                ck_economy::internal::consumption_tests::ownership_shares::resolved_owner_shares_cached(&place, index, &mut memo)
                    .unwrap();
            assert_eq!(actual, expected.as_slice());
            let (standalone, abandoned) = resolved_owner_shares_readonly(&place, index).unwrap();
            assert_eq!(standalone, expected);
            assert_eq!(abandoned, resolved_copy.buildings[index].abandoned);
        }
        assert_eq!(
            ck_economy::internal::consumption_tests::memo_resolutions(&memo),
            place.buildings.len(),
            "shared traversal must resolve each building at most once"
        );
        let ctx = food_energy::PlaceFoodContext::new(&rules, &place).unwrap();
        for pop_index in 0..place.pops.len() {
            assert!(ctx.held_kcal(&rules, &place, pop_index).is_some());
        }
        // Market traversal (`OwnershipRead::Existing`) must also stay O(N) on storehouse chains.
        let mut market_memo =
            crate::ownership_shares::ReadonlyMemo::new(place.buildings.len(), place.pops.len());
        crate::ownership_shares::owner_shares_readonly_all_into(
            &place,
            crate::ownership_shares::OwnershipRead::Existing,
            &mut market_memo,
        )
        .unwrap();
        assert_eq!(
            ck_economy::internal::consumption_tests::memo_resolutions(&market_memo),
            place.buildings.len(),
            "market Existing traversal must resolve each building at most once"
        );
        let market_entries = ck_economy::internal::consumption_tests::memo_entries(market_memo);
        assert_eq!(
            market_entries,
            crate::ownership_shares::owner_shares_readonly_all(&place).unwrap()
        );
    }
}
