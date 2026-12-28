//! Household meals, salt iodine, noon diet onset and vulnerability effects.

use super::{
    ExactRatio, FoodEnergyRules, HouseholdBurn, MealPlaceCache, NutrientStatus, Sex, Stage,
    apply_weight, draw_kcal_in_turn_cached, drawable_kcal, eat_kcal_with_diet, eat_kcal_with_locks,
    floor_div, held_kcal_at_prices, held_kcal_with_protected, household_burn, household_staffing,
    meal_diet_with_shares, nearest, requested_intake, sustainability,
};

/// A person's intake and burn at one noon for a fed group (CK-538 rule 14): the group's burn over its people, and that
/// burn times the kcal eaten over the household's burn, each rounded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellEnergy {
    /// Food eaten per person.
    pub intake: i64,
    /// Physiological burn per person.
    pub burn: i64,
}

/// What a person of each fed group burns and eats at one meal (CK-538 rule 14): the group's burn over its people, and
/// that group's share of the kcal eaten over its people, each rounded once from its own exact value.
#[must_use]
pub(crate) fn cell_energies(
    household: &HouseholdBurn,
    realised: u64,
) -> Option<Vec<Option<CellEnergy>>> {
    household
        .cells
        .iter()
        .map(|cell| {
            if cell.people == 0 {
                return Some(None);
            }
            let people = i128::from(cell.people);
            let each = nearest(i128::from(cell.burn), people)?;
            let intake = nearest(
                i128::from(cell.burn).checked_mul(i128::from(realised))?,
                people.checked_mul(i128::from(household.total))?,
            )?;
            Some(Some(CellEnergy {
                intake: i64::try_from(intake).ok()?,
                burn: i64::try_from(each).ok()?,
            }))
        })
        .collect()
}

/// Exact result of one household meal, shared by the explicit noon helper and supper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoonMeal {
    /// Whole kilocalories eaten from each good, including its open pantry.
    pub eaten_by_good: Vec<u128>,
    /// Food burn in kcal.
    pub burn: u64,
    /// Sustainability in millionths, absent when nobody at home needs food.
    pub sustainability: Option<u128>,
    /// Kcal requested.
    pub requested: u64,
    /// Kcal actually eaten.
    pub realised: u64,
    /// Sea salt actually used, in thousandths of a pound.
    pub salt_used_milli: u64,
    /// Per-person energy, absent for groups without feeding people.
    pub cells: Vec<Option<CellEnergy>>,
}

/// The sea salt a person's meals use in a day, in thousandths of a pound: 1/40 of a pound.
const SALT_MILLI_A_DAY: u64 = 25;

/// The good a household salts its meals with, if the rules have it.
pub(crate) fn is_table_salt(good: &crate::Good) -> bool {
    good.id == "sea_salt"
}

/// The pounds of `good` that so many people use in a year to salt their meals, rounded up: 0 for any good but table salt.
pub(crate) fn table_salt_for_a_year(good: &crate::Good, people: u64) -> u128 {
    if !is_table_salt(good) {
        return 0;
    }
    (u128::from(people) * u128::from(SALT_MILLI_A_DAY) * 365).div_ceil(1000)
}

/// Draw up to 1/40 pound per person from the household's held salt.
/// The returned amount is in thousandths of a pound.
pub(crate) fn use_household_salt(
    rules: &crate::Rules,
    pop: &mut crate::PopState,
    people: u64,
    ledger: &mut crate::DailyConsumptionLedger,
) -> Option<u64> {
    let Some(index) = rules.goods.iter().position(is_table_salt) else {
        return Some(0);
    };
    let stock = pop.stock.get_mut(index)?;
    let need = people.checked_mul(SALT_MILLI_A_DAY)?;
    let pantry = &mut pop.consumption.salt_pantry_milli;
    let shortage = need.saturating_sub(*pantry);
    let opened = shortage.div_ceil(1000).min(*stock);
    *stock -= opened;
    *pantry = pantry.checked_add(opened.checked_mul(1000)?)?;
    let used = need.min(*pantry);
    *pantry -= used;
    let recorded = ledger.opened.get_mut(index)?;
    *recorded = recorded.checked_add(opened)?;
    Some(used)
}

/// Feed one household atomically after ownership has been resolved.
/// Inbound kcal is food cargo still in transit, never an edible holding.
#[expect(
    clippy::too_many_arguments,
    reason = "The atomic meal updates the same pop, allowances and ledger together."
)]
pub fn feed_noon(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    inbound: u128,
    latitude_e4: i32,
    month: u8,
    ledger: &mut crate::DailyConsumptionLedger,
) -> Option<NoonMeal> {
    let prices = place.prices_milli.clone();
    feed_noon_at_prices(
        rules,
        place,
        pop,
        owners,
        allowances,
        inbound,
        latitude_e4,
        month,
        ledger,
        &prices,
        None,
        &crate::contracts::PlaceEstateLocks::default(),
        &mut crate::OwnerTurn::outside(),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "The meal shares the opening prices, holdings and ledger atomically."
)]
pub(crate) fn feed_noon_at_prices(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    inbound: u128,
    latitude_e4: i32,
    month: u8,
    ledger: &mut crate::DailyConsumptionLedger,
    prices: &[u64],
    culture: Option<&[crate::culture_goods::CultureGood]>,
    locks: &crate::contracts::PlaceEstateLocks,
    turn: &mut crate::OwnerTurn<'_>,
) -> Option<NoonMeal> {
    feed_at_prices(
        rules,
        place,
        pop,
        owners,
        allowances,
        inbound,
        latitude_e4,
        month,
        ledger,
        prices,
        culture,
        locks,
        turn,
        true,
    )
}

/// Caller owns a private place and ledger snapshot and discards them on failure.
#[expect(
    clippy::too_many_arguments,
    reason = "The staged meal shares the opening prices, holdings, cache and ledger in place."
)]
pub(crate) fn feed_noon_at_prices_in_place(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    inbound: u128,
    latitude_e4: i32,
    month: u8,
    ledger: &mut crate::DailyConsumptionLedger,
    prices: &[u64],
    culture: Option<&[crate::culture_goods::CultureGood]>,
    locks: &crate::contracts::PlaceEstateLocks,
    turn: &mut crate::OwnerTurn<'_>,
    cache: &mut MealPlaceCache,
) -> Option<NoonMeal> {
    feed_at_prices_in_place(
        rules,
        place,
        pop,
        owners,
        allowances,
        inbound,
        latitude_e4,
        month,
        ledger,
        prices,
        culture,
        locks,
        turn,
        Some(cache),
        true,
    )
}

/// Caller owns a private place and ledger snapshot and discards them on failure.
#[expect(
    clippy::too_many_arguments,
    reason = "The staged supper shares the frozen prices, holdings, cache and ledger in place."
)]
pub(crate) fn feed_supper_at_prices_in_place(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    inbound: u128,
    latitude_e4: i32,
    month: u8,
    ledger: &mut crate::DailyConsumptionLedger,
    prices: &[u64],
    culture: Option<&[crate::culture_goods::CultureGood]>,
    locks: &crate::contracts::PlaceEstateLocks,
    turn: &mut crate::OwnerTurn<'_>,
    cache: &mut MealPlaceCache,
) -> Option<NoonMeal> {
    feed_at_prices_in_place(
        rules,
        place,
        pop,
        owners,
        allowances,
        inbound,
        latitude_e4,
        month,
        ledger,
        prices,
        culture,
        locks,
        turn,
        Some(cache),
        false,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "One atomic meal wrapper over the staged in-place pass."
)]
fn feed_at_prices(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    inbound: u128,
    latitude_e4: i32,
    month: u8,
    ledger: &mut crate::DailyConsumptionLedger,
    prices: &[u64],
    culture: Option<&[crate::culture_goods::CultureGood]>,
    locks: &crate::contracts::PlaceEstateLocks,
    turn: &mut crate::OwnerTurn<'_>,
    immediate_health: bool,
) -> Option<NoonMeal> {
    let mut next = place.clone();
    let mut next_allowances = allowances.to_vec();
    let mut next_ledger = ledger.clone();
    let meal = feed_at_prices_in_place(
        rules,
        &mut next,
        pop,
        owners,
        &mut next_allowances,
        inbound,
        latitude_e4,
        month,
        &mut next_ledger,
        prices,
        culture,
        locks,
        turn,
        None,
        immediate_health,
    )?;
    *place = next;
    allowances.clone_from_slice(&next_allowances);
    *ledger = next_ledger;
    Some(meal)
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "One staged meal with explicit timing of health checks."
)]
fn feed_at_prices_in_place(
    rules: &crate::Rules,
    next: &mut crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    next_allowances: &mut [Vec<u64>],
    inbound: u128,
    latitude_e4: i32,
    month: u8,
    next_ledger: &mut crate::DailyConsumptionLedger,
    prices: &[u64],
    culture: Option<&[crate::culture_goods::CultureGood]>,
    locks: &crate::contracts::PlaceEstateLocks,
    turn: &mut crate::OwnerTurn<'_>,
    mut cache: Option<&mut MealPlaceCache>,
    immediate_health: bool,
) -> Option<NoonMeal> {
    let household = household_burn(rules, next, pop)?;
    let burn = household.total;
    if burn == 0 {
        let consumption = &mut next.pops.get_mut(pop)?.consumption;
        consumption.last_food_burn = 0;
        consumption.last_food_eaten = 0;
        consumption.meal_meat_alcohol_millionths = 0;
        consumption.meal_salt_milli_g = 0;
        consumption.sustainability = None;
        consumption.food_part_pm = 1000;
        return Some(NoonMeal {
            eaten_by_good: vec![0; rules.goods.len()],
            burn,
            sustainability: None,
            requested: 0,
            realised: 0,
            salt_used_milli: 0,
            cells: vec![None; 10],
        });
    }
    let mut owned_supply = if locks.is_empty() || cache.is_some() {
        None
    } else {
        Some(locks.supply_view(next, rules)?)
    };
    let held = if locks.is_empty() {
        if let Some(cache) = cache.as_deref_mut() {
            let protected = cache.protected_day(rules, next, prices)?;
            held_kcal_with_protected(rules, next, pop, owners, protected)?
        } else {
            held_kcal_at_prices(rules, next, pop, owners, prices)?
        }
    } else if let Some(cache) = cache.as_deref_mut() {
        let (supply, protected) = cache.locked_protected_day(rules, next, prices, locks, pop)?;
        held_kcal_with_protected(rules, supply, pop, owners, protected)?
    } else {
        held_kcal_at_prices(
            rules,
            owned_supply.as_ref().unwrap_or(next),
            pop,
            owners,
            prices,
        )?
    };
    let consumption = &next.pops[pop].consumption;
    let expected = consumption
        .food_history
        .net_expected_kcal(&consumption.food_out_history)
        .checked_add(i128::try_from(inbound).ok()?)?;
    let available =
        u128::try_from(i128::try_from(held).ok()?.checked_add(expected)?.max(0)).ok()?;
    let sustained = sustainability(&rules.food_energy, u128::from(burn), available)?;
    let requested = requested_intake(&rules.food_energy, burn, available)?;
    let target = u128::from(burn).checked_mul(u128::from(rules.food_energy.target_min_days))?;
    let building_mutated = draw_kcal_in_turn_cached(
        rules,
        next,
        pop,
        owners,
        next_allowances,
        target,
        prices,
        locks,
        turn,
        owned_supply.as_ref(),
        cache.as_deref_mut(),
    )?;
    let floor = u128::from(burn.div_ceil(2));
    let drawable = if locks.is_empty() {
        drawable_kcal(rules, &next.pops[pop])?
    } else if let Some(cache) = cache.as_deref_mut() {
        let supply = cache.ensure_locked_supply(rules, next, locks, pop)?;
        drawable_kcal(rules, &supply.pops[pop])?
    } else {
        if building_mutated {
            owned_supply = Some(locks.supply_view(next, rules)?);
        }
        drawable_kcal(rules, &owned_supply.as_ref().unwrap_or(next).pops[pop])?
    };
    let mut butchered = false;
    if drawable < floor {
        crate::butcher_emergency_with_locks(rules, next, pop, floor, next_ledger, locks, turn)
            .ok()?;
        butchered = true;
        if locks.is_empty()
            && let Some(cache) = cache.as_deref_mut()
        {
            cache.invalidate();
        }
    }
    let before = next.pops[pop].stock.clone();
    let pantry_before = next.pops[pop].consumption.pantry_kcal.clone();
    let diet = if locks.is_empty() {
        if let Some(cache) = cache {
            cache.meal_diet_for(rules, next, pop, prices, culture)?
        } else {
            let mut shares = None;
            meal_diet_with_shares(rules, next, pop, prices, culture, &mut shares)?
        }
    } else if let Some(cache) = cache {
        let diet = cache.locked_meal_diet(rules, next, pop, prices, culture, locks, !butchered)?;
        if butchered {
            cache.invalidate();
        }
        diet
    } else {
        let mut shares = None;
        meal_diet_with_shares(
            rules,
            owned_supply.as_ref().unwrap_or(next),
            pop,
            prices,
            culture,
            &mut shares,
        )?
    };
    let eaten = if locks.is_empty() {
        eat_kcal_with_diet(rules, &mut next.pops[pop], requested, Some(&diet))?
    } else {
        eat_kcal_with_locks(
            rules,
            &mut next.pops[pop],
            pop,
            locks,
            requested,
            Some(&diet),
        )?
    };
    let after = next.pops[pop].stock.clone();
    let mut opened_units = Vec::with_capacity(before.len());
    for (index, (&old, &new)) in before.iter().zip(&after).enumerate() {
        let opened = old.checked_sub(new)?;
        opened_units.push(opened);
        let entry = next_ledger.opened.get_mut(index)?;
        *entry = entry.checked_add(opened)?;
        let good = &rules.goods[index];
        for (tier, value) in [(1, good.niceties_centi), (2, good.luxuries_centi)] {
            let added = opened.checked_mul(u64::from(value))?;
            let balance = if tier == 1 {
                &mut next.pops[pop].consumption.food_niceties_centi
            } else {
                &mut next.pops[pop].consumption.luxuries_centi
            };
            *balance = balance.checked_add(added)?;
            next_ledger.opened_benefits_centi[tier] =
                next_ledger.opened_benefits_centi[tier].checked_add(u128::from(added))?;
        }
    }
    next_ledger.record_pantry_meal(rules, next, pop, pantry_before, opened_units, &eaten)?;
    let realised_wide = eaten
        .iter()
        .try_fold(0_u128, |sum, &amount| sum.checked_add(amount))?;
    let realised = u64::try_from(realised_wide).ok()?;
    next_ledger.kcal_eaten = next_ledger.kcal_eaten.checked_add(realised_wide)?;
    let nutrient_items = rules
        .goods
        .iter()
        .zip(&eaten)
        .map(|(good, &amount)| (good, amount))
        .collect::<Vec<_>>();
    let mut nutrients = meal_nutrients(&nutrient_items)?;
    let people = household.people();
    let salt = use_household_salt(rules, &mut next.pops[pop], people, next_ledger)?;
    if salt > 0 {
        let iodine = rules
            .goods
            .iter()
            .find(|good| good.id == "sea_salt")?
            .iodine_ug;
        // Thousandths of a pound at the good's micrograms a pound: thousandths of a microgram.
        nutrients.amounts[3] =
            nutrients.amounts[3].checked_add(u128::from(salt).checked_mul(u128::from(iodine))?)?;
    }
    apply_weight(rules, &mut next.pops[pop], &household, realised)?;
    apply_meal_nutrients(
        &rules.food_energy,
        &mut next.pops[pop],
        &household,
        realised,
        &nutrients,
        latitude_e4,
        month,
    )?;
    record_meal_exposure(
        rules,
        &mut next.pops[pop].consumption,
        &eaten,
        realised,
        salt,
        people,
    )?;
    if immediate_health {
        apply_noon_meal_health(rules, next, pop)?;
    }
    let cell_energy = cell_energies(&household, realised)?;
    let food_pm = floor_div(i128::from(realised) * 1000, i128::from(burn))?.min(1000);
    let consumption = &mut next.pops[pop].consumption;
    consumption.food_part_pm = u16::try_from(food_pm).ok()?;
    // The childhood record moves only on a day the pop feeds children (CK-459 section 1.1), after the day's meal and
    // nutrients and before ageing, with food and protein 0 on a day nothing was eaten.
    record_childhood_meal(rules, &mut next.pops[pop], &cell_energy)?;
    let consumption = &mut next.pops[pop].consumption;
    consumption.last_food_burn = burn;
    consumption.last_food_eaten = realised;
    consumption.sustainability = Some(sustained);
    Some(NoonMeal {
        eaten_by_good: eaten,
        burn,
        sustainability: Some(sustained),
        requested,
        realised,
        salt_used_milli: salt,
        cells: cell_energy,
    })
}

/// Record one actual intake day for a household with children at its meal.
pub(crate) fn record_childhood_meal(
    rules: &crate::Rules,
    pop: &mut crate::PopState,
    cells: &[Option<CellEnergy>],
) -> Option<()> {
    if cells.iter().take(4).any(Option::is_some)
        && !crate::body::record_day(
            rules,
            &pop.genetics,
            &mut pop.cell_weights,
            pop.consumption.food_part_pm,
            pop.consumption.protein_pm,
        )
    {
        return None;
    }
    Some(())
}

/// Record the quantities needed by the next noon's diet checks.
pub(crate) fn record_meal_exposure(
    rules: &crate::Rules,
    consumption: &mut crate::PopConsumption,
    eaten: &[u128],
    realised: u64,
    salt: u64,
    people: u64,
) -> Option<()> {
    let meat_alcohol_kcal = rules
        .goods
        .iter()
        .zip(eaten)
        .filter(|(good, _)| {
            rules.body.meat_goods.contains(&good.id) || rules.body.alcohol_goods.contains(&good.id)
        })
        .fold(0_u128, |sum, (_, &amount)| sum + amount);
    let meat_alcohol_share = if realised == 0 {
        0
    } else {
        i64::try_from(floor_div(
            i128::try_from(meat_alcohol_kcal)
                .ok()?
                .checked_mul(1_000_000)?,
            i128::from(realised),
        )?)
        .ok()?
    };
    // Salt used is in thousandths of a pound of the good's grams, for the whole household: thousandths of a gram a
    // person, rounded.
    let salt_milli_g = if people == 0 {
        0
    } else {
        let grams = rules
            .goods
            .iter()
            .find(|good| good.id == "sea_salt")
            .map_or(0, |good| good.weight_g);
        u64::try_from(nearest(
            i128::from(salt).checked_mul(i128::from(grams))?,
            i128::from(people),
        )?)
        .ok()?
    };
    consumption.meal_meat_alcohol_millionths = meat_alcohol_share;
    consumption.meal_salt_milli_g = salt_milli_g;
    Some(())
}

/// Apply the last completed meal's diet exposures and today's strength at noon.
pub(crate) fn apply_noon_meal_health(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop: usize,
) -> Option<()> {
    let (feeding_counts, staffed) = household_staffing(rules, place, pop)?;
    if feeding_counts.iter().all(|count| *count == 0) {
        return Some(());
    }
    let target = &mut place.pops[pop];
    if !crate::body::strength_day(rules, target, &feeding_counts, &staffed) {
        return None;
    }
    let meat_alcohol_share = target.consumption.meal_meat_alcohol_millionths;
    let salt_milli_g = target.consumption.meal_salt_milli_g;
    crate::diet_rows::onsets(
        rules,
        target,
        &crate::diet_rows::DietDay {
            counts: &feeding_counts,
            jobs: &staffed,
            meat_alcohol_share_millionths: meat_alcohol_share,
            salt_milli_g,
        },
    )
    .then_some(())
}

/// Nutrients in a realised meal, in thousandths of the unit each good's value is authored in (CK-538 rule 16).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MealNutrients {
    /// Protein in thousandths of a gram.
    pub protein_milli_g: u128,
    /// Vitamin C mg, A µg, iron mg, iodine µg, vitamin D µg, calcium mg, each in thousandths.
    pub amounts: [u128; 6],
}

/// Sum nutrients from each food's eaten kcal, including partially opened units: for each good and nutrient,
/// `kcal eaten x content / the good's kcal`, rounded to a thousandth of the unit.
#[must_use]
pub fn meal_nutrients(items: &[(&crate::Good, u128)]) -> Option<MealNutrients> {
    let mut result = MealNutrients::default();
    for (good, eaten) in items {
        if good.kcal == 0 && *eaten != 0 {
            return None;
        }
        if *eaten == 0 {
            continue;
        }
        let eaten = i128::try_from(*eaten).ok()?;
        let kcal = i128::from(good.kcal);
        let share = |content: u64| -> Option<u128> {
            u128::try_from(nearest(
                eaten.checked_mul(i128::from(content))?.checked_mul(1000)?,
                kcal,
            )?)
            .ok()
        };
        result.protein_milli_g = result.protein_milli_g.checked_add(share(good.protein_g)?)?;
        let values = [
            good.vitamin_c_mg,
            good.vitamin_a_ug,
            good.iron_mg,
            good.iodine_ug,
            good.vitamin_d_ug,
            good.calcium_mg,
        ];
        for (total, content) in result.amounts.iter_mut().zip(values) {
            *total = total.checked_add(share(content)?)?;
        }
    }
    Some(result)
}

/// The household's need for each of the six nutrients, in thousandths of the unit (CK-538 rule 16): the sum, over the
/// groups fed, of the reference need scaled by the group's burn over the reference burn, with the adult women's iron
/// and the nursing women's iodine as authored, the nursing share being the nursing infants over the adult women, at
/// most one. Rounded once.
#[must_use]
pub fn household_needs(rules: &FoodEnergyRules, burn: &HouseholdBurn) -> Option<[u64; 6]> {
    if !rules.valid() || burn.cells.len() != 10 {
        return None;
    }
    let women = crate::deaths::DeathPlans::index(Sex::Woman, Stage::Adult);
    let adult_women = i128::from(burn.cells[women].people);
    let denominator = i128::from(rules.nursing_fraction_denominator);
    // Over the common denominator `reference kcal x infants' denominator x adult women` (a nonzero factor).
    let factor = if adult_women == 0 {
        1
    } else {
        denominator * adult_women
    };
    let mut result = [0_u64; 6];
    for (nutrient, need) in result.iter_mut().enumerate() {
        let mut numerator = 0_i128;
        for (index, cell) in burn.cells.iter().enumerate() {
            let reference = if index == women && nutrient == 2 {
                rules.iron_women
            } else {
                rules.nutrient_reference[nutrient]
            };
            numerator = numerator.checked_add(
                i128::from(cell.burn)
                    .checked_mul(i128::from(reference))?
                    .checked_mul(1000)?
                    .checked_mul(factor)?,
            )?;
        }
        if nutrient == 3 && adult_women > 0 {
            let nursing = i128::from(burn.infants()).min(denominator * adult_women);
            numerator = numerator.checked_add(
                i128::from(burn.cells[women].burn)
                    .checked_mul(nursing)?
                    .checked_mul(i128::from(
                        rules.iodine_nursing - rules.nutrient_reference[3],
                    ))?
                    .checked_mul(1000)?,
            )?;
        }
        *need = u64::try_from(nearest(
            numerator,
            i128::from(rules.nutrient_reference_kcal).checked_mul(factor)?,
        )?)
        .ok()?;
    }
    Some(result)
}

/// Move the pop's six stores toward how well the day's meal met the household's needs (CK-538 rule 16): each ratio is
/// `amount x 1,000,000 / need`, rounded down; vitamin D takes the sun, and the combined D and calcium store the
/// greater of the two; calcium alone is kept separately. Also saves the protein share of the meal's kcal.
pub fn apply_meal_nutrients(
    rules: &FoodEnergyRules,
    pop: &mut crate::PopState,
    burn: &HouseholdBurn,
    eaten: u64,
    nutrients: &MealNutrients,
    latitude_e4: i32,
    month: u8,
) -> Option<()> {
    let needs = household_needs(rules, burn)?;
    let sun = sun_millionths(rules, latitude_e4, month)?;
    let mut ratios = [0_i64; 6];
    for (index, ratio) in ratios.iter_mut().enumerate() {
        if needs[index] == 0 {
            continue;
        }
        *ratio = i64::try_from(floor_div(
            i128::try_from(nutrients.amounts[index])
                .ok()?
                .checked_mul(1_000_000)?,
            i128::from(needs[index]),
        )?)
        .ok()?;
    }
    let values = [
        ratios[0],
        ratios[1],
        ratios[2],
        ratios[3],
        (ratios[4] + sun).max(ratios[5]),
        ratios[5],
    ];
    let mut next = pop.consumption.nutrients;
    if !next.day(&values, rules.nutrient_store_days.map(u32::from)) {
        return None;
    }
    let protein = if eaten == 0 {
        0
    } else {
        u16::try_from(
            floor_div(
                i128::try_from(nutrients.protein_milli_g)
                    .ok()?
                    .checked_mul(4)?,
                i128::from(eaten),
            )?
            .min(1000),
        )
        .ok()?
    };
    pop.consumption.nutrients = next;
    pop.consumption.protein_pm = protein;
    Some(())
}

/// The sun's share of the vitamin D need at a latitude and calendar month, in whole millionths. Latitude is in
/// ten-thousandths of a degree; months are one-based.
#[must_use]
pub fn sun_millionths(rules: &FoodEnergyRules, latitude_e4: i32, month: u8) -> Option<i64> {
    if !rules.valid() || !(-900_000..=900_000).contains(&latitude_e4) || !(1..=12).contains(&month)
    {
        return None;
    }
    let month = if latitude_e4 < 0 {
        (month + 5) % 12 + 1
    } else {
        month
    };
    let latitude = latitude_e4.unsigned_abs();
    let [a, b, c] = rules.sun_latitude_e4;
    let band = if latitude < a {
        0
    } else if latitude < b {
        1
    } else if latitude <= c {
        2
    } else {
        3
    };
    Some(i64::from(rules.sun_half_needs[band][usize::from(month - 1)]) * 500_000)
}

/// Weighted fulfilment of the four necessities, in per-mille.
#[must_use]
pub fn necessities(rules: &FoodEnergyRules, parts: [u16; 4]) -> Option<ExactRatio> {
    if !rules.valid() || parts.iter().any(|&p| p > 1000) {
        return None;
    }
    let sum = parts
        .iter()
        .zip(rules.necessities_weights_pm)
        .map(|(&part, weight)| u64::from(part) * u64::from(weight))
        .sum::<u64>();
    Some(ExactRatio::from_signed(i128::from(sum), 1000))
}

/// Niceties food half from eating above burn, in per-mille: full at 1.5 times burn, rounded down.
#[must_use]
pub fn surplus_niceties_pm(eaten: u64, burn: u64) -> Option<u16> {
    if burn == 0 {
        return None;
    }
    let above = i128::from(eaten) - i128::from(burn);
    let value = floor_div(above.checked_mul(2000)?, i128::from(burn))?.clamp(0, 1000);
    u16::try_from(value).ok()
}

/// Monthly scurvy onset rate as a fraction, interpolated through the r6 points, from a store in whole millionths
/// (CK-538 rule 25: the rate is worked as it is today, on the whole value).
#[must_use]
pub fn scurvy_onset(rules: &FoodEnergyRules, status_millionths: i64) -> Option<ExactRatio> {
    if !rules.valid() || !(0..=1_000_000).contains(&status_millionths) {
        return None;
    }
    let status_pm = ExactRatio::from_signed(i128::from(status_millionths), 1000);
    let integer = |value: i64| ExactRatio::from(value);
    for index in 0..2 {
        let low = i64::from(rules.scurvy_status_pm[index]);
        let high = i64::from(rules.scurvy_status_pm[index + 1]);
        if status_pm <= integer(high) {
            let a = i64::from(rules.scurvy_onset_pm_month[index]);
            let b = i64::from(rules.scurvy_onset_pm_month[index + 1]);
            return Some(
                (integer(a)
                    + (status_pm - integer(low))
                        * ExactRatio::from_signed(i128::from(b - a), i128::from(high - low)))
                    / integer(1000),
            );
        }
    }
    Some(integer(i64::from(rules.scurvy_onset_pm_month[2])) / integer(1000))
}

/// Linear shortage severity, zero at the threshold and one (1,000,000) at zero status, in whole millionths.
#[must_use]
pub fn shortage(status_millionths: i64, threshold_pm: u16) -> Option<i64> {
    if threshold_pm == 0 || !(0..=1_000_000).contains(&status_millionths) {
        return None;
    }
    let threshold = i128::from(threshold_pm) * 1000;
    let short = i128::from(status_millionths);
    if short >= threshold {
        return Some(0);
    }
    i64::try_from(nearest((threshold - short) * 1_000_000, threshold)?).ok()
}

/// A non-negative exact fraction `numerator / denominator` of whole numbers, with a positive denominator.
type Fraction = (i128, i128);

fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.abs().max(1)
}

/// The product of two exact fractions, cancelled crosswise before the checked products.
fn frac_mul(a: Fraction, b: Fraction) -> Option<Fraction> {
    let (g1, g2) = (gcd(a.0, b.1), gcd(b.0, a.1));
    Some((
        (a.0 / g1).checked_mul(b.0 / g2)?,
        (a.1 / g2).checked_mul(b.1 / g1)?,
    ))
}

/// A fraction rounded once to whole millionths, halves away from zero.
fn frac_millionths(value: Fraction) -> Option<i64> {
    let scaled = frac_mul(value, (1_000_000, 1))?;
    i64::try_from(nearest(scaled.0, scaled.1)?).ok()
}

/// How short a store is of its threshold, exactly: zero at or above it, one at nothing.
pub(crate) fn shortage_fraction(status_millionths: i64, threshold_pm: u16) -> Option<Fraction> {
    if threshold_pm == 0 || !(0..=1_000_000).contains(&status_millionths) {
        return None;
    }
    let threshold = i128::from(threshold_pm) * 1000;
    Some((
        (threshold - i128::from(status_millionths)).max(0),
        threshold,
    ))
}

/// `1 + shortage x (maximum - 1000) / 1000` as an exact fraction.
fn shortage_factor(short: Fraction, maximum_pm: u16) -> Option<Fraction> {
    let extra = i128::from(maximum_pm) - 1000;
    Some((
        short
            .1
            .checked_mul(1000)?
            .checked_add(short.0.checked_mul(extra)?)?,
        short.1.checked_mul(1000)?,
    ))
}

/// The exact multiplier of a death's chance from low A, C and D stores, or none for a cause with no authored
/// multiplier (which is one).
fn vulnerability_fraction(
    rules: &FoodEnergyRules,
    cause: &str,
    status: &NutrientStatus,
) -> Option<Fraction> {
    let Some(maximum) = rules.vulnerabilities.get(cause) else {
        return Some((1, 1));
    };
    let mut result = (1, 1);
    for (position, index) in [1_usize, 0, 4].into_iter().enumerate() {
        let short = shortage_fraction(
            status.millionths(index),
            rules.vulnerability_threshold_pm[position],
        )?;
        result = frac_mul(result, shortage_factor(short, maximum[position])?)?;
    }
    Some(result)
}

/// The multiplier of a death's chance from low A, C and D stores, in whole millionths, one million when the cause has
/// no authored multiplier (CK-538 rule 17): the product of `1 + shortage x (maximum - 1)` for the three, kept exact
/// and rounded once.
#[must_use]
pub fn vulnerability(rules: &FoodEnergyRules, cause: &str, status: &NutrientStatus) -> Option<i64> {
    if !rules.valid() {
        return None;
    }
    vulnerability_validated(rules, cause, status)
}

/// Same as [`vulnerability`], for callers that have already verified `rules.valid()`.
#[must_use]
pub fn vulnerability_validated(
    rules: &FoodEnergyRules,
    cause: &str,
    status: &NutrientStatus,
) -> Option<i64> {
    frac_millionths(vulnerability_fraction(rules, cause, status)?)
}

/// Selected mother's mortality multiplier, stillbirth multiplier and independent iodine disability probability, each
/// in whole millionths and each rounded once from its own exact value (CK-538 rule 17).
#[must_use]
pub fn delivery_effects(
    rules: &FoodEnergyRules,
    status: &NutrientStatus,
    marked: bool,
    obesity_pm: u16,
) -> Option<(i64, i64, i64)> {
    let iron = shortage_fraction(status.millionths(2), rules.anaemia_threshold_pm)?;
    let iodine = shortage_fraction(status.millionths(3), rules.iodine_threshold_pm)?;
    let mut maternal = frac_mul(
        vulnerability_fraction(rules, "childbirth", status)?,
        shortage_factor(iron, rules.anaemia_maternal_pm)?,
    )?;
    let mut stillbirth = shortage_factor(iodine, rules.iodine_stillbirth_pm)?;
    if marked {
        maternal = frac_mul(maternal, (i128::from(rules.pelvis_delivery_pm[0]), 1000))?;
        stillbirth = frac_mul(stillbirth, (i128::from(rules.pelvis_delivery_pm[1]), 1000))?;
    }
    maternal = frac_mul(maternal, (i128::from(obesity_pm), 1000))?;
    let disability = frac_mul(iodine, (i128::from(rules.iodine_disability_pm), 1000))?;
    Some((
        frac_millionths(maternal)?,
        frac_millionths(stillbirth)?,
        frac_millionths(disability)?,
    ))
}
