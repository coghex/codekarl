//! Overflow routes.

use super::{
    BuildingState, DataError, PlaceProductionLedger, PlaceState, PopState, Rules, bigint,
    building_target_cap, food_credit,
    fuel::{Origin, SurplusDay},
    is_craft_workshop, missing_data, receive_building, receive_pop, receive_storehouse,
    resolve_owner_shares_for, settle_own_output, split_with_caps, spoilage, store_capacity_ml,
    switching,
    workshop_earnings::makes,
    workshop_store::made_room_ml,
};

/// A pop's held kcal over its daily burn, kept as the two whole numbers and compared by cross-multiplying.
struct AlmsRatio(u128, u128);

impl AlmsRatio {
    fn below_sixty(&self) -> bool {
        self.0 / self.1 < 60
    }

    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        if let (Some(left), Some(right)) =
            (self.0.checked_mul(other.1), other.0.checked_mul(self.1))
        {
            return left.cmp(&right);
        }
        (num_bigint::BigUint::from(self.0) * num_bigint::BigUint::from(other.1))
            .cmp(&(num_bigint::BigUint::from(other.0) * num_bigint::BigUint::from(self.1)))
    }
}

pub(super) fn alms_order(
    rules: &Rules,
    pops: &[PopState],
    storehouse: Option<&BuildingState>,
) -> Result<Vec<usize>, DataError> {
    let mut order = Vec::new();
    for (index, _) in pops
        .iter()
        .enumerate()
        .filter(|(_, pop)| pop.kind == "labourer")
    {
        order.push(index);
    }
    let mut hungry = Vec::<(AlmsRatio, usize)>::new();
    for (index, pop) in pops
        .iter()
        .enumerate()
        .filter(|(_, pop)| pop.kind != "labourer")
    {
        let people = pop.workers.checked_add(pop.dependents).ok_or_else(|| {
            missing_data("alms.population".to_owned(), "population size overflow")
        })?;
        if people == 0 {
            continue;
        }
        let mut food = 0_u128;
        for (good_index, good) in rules.goods.iter().enumerate() {
            if good.kcal == 0 {
                continue;
            }
            let held = u128::from(pop.stock.get(good_index).copied().unwrap_or(0))
                + storehouse
                    .and_then(|building| building.storehouse_accounts.as_ref())
                    .and_then(|accounts| accounts.pops.get(index))
                    .and_then(|account| account.get(good_index))
                    .copied()
                    .map_or(0, u128::from);
            food = food
                .checked_add(
                    held.checked_mul(u128::from(good.kcal)).ok_or_else(|| {
                        missing_data("alms.food".to_owned(), "food value overflow")
                    })?,
                )
                .ok_or_else(|| missing_data("alms.food".to_owned(), "food total overflow"))?;
        }
        let pantry = pop
            .consumption
            .pantry_kcal
            .iter()
            .map(|&value| u128::from(value))
            .sum::<u128>();
        food = food
            .checked_add(pantry)
            .ok_or_else(|| missing_data("alms.food".into(), "food total overflow"))?;
        let burn = pop.consumption.last_food_burn;
        let ratio = if burn > 0 {
            AlmsRatio(food, u128::from(burn))
        } else {
            AlmsRatio(food, u128::from(people) * 2400)
        };
        if ratio.below_sixty() {
            hungry.push((ratio, index));
        }
    }
    hungry.sort_unstable_by(|(left, left_index), (right, right_index)| {
        left.compare(right)
            .then_with(|| left_index.cmp(right_index))
    });
    order.extend(hungry.into_iter().map(|(_, index)| index));
    Ok(order)
}

pub(super) fn receive_storehouse_at(
    rules: &Rules,
    buildings: &mut [BuildingState],
    storehouse_index: usize,
    account_pop: Option<usize>,
    good_index: usize,
    offered: u64,
) -> Result<u64, DataError> {
    let building = buildings
        .get_mut(storehouse_index)
        .ok_or_else(|| missing_data("storehouse".to_owned(), "storehouse index is missing"))?;
    receive_storehouse(rules, building, account_pop, good_index, offered)
}

// Pass a pop's surplus to its account, eligible buildings and other pops.
pub(super) fn route_pop_surplus(
    rules: &Rules,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    giver: usize,
    good: usize,
    remaining: u64,
) -> Result<u64, DataError> {
    route_pop_surplus_excluding(
        rules,
        pops,
        buildings,
        giver,
        good,
        remaining,
        None,
        &[],
        None,
    )
}

pub(super) fn route_pop_surplus_aged(
    rules: &Rules,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    giver: usize,
    good: usize,
    remaining: u64,
    age: &mut spoilage::Ages,
) -> Result<u64, DataError> {
    route_pop_surplus_excluding(
        rules,
        pops,
        buildings,
        giver,
        good,
        remaining,
        None,
        &[],
        Some(age),
    )
}

/// Route daily raw output through its source, the homes' need of fuel, alms and the communal storehouse.
/// Units retained at their source become make; food credits follow where units land.
///
/// # Errors
/// Returns an error for invalid dimensions, overflowing food credit or failed routing.
pub fn route_daily_raw(
    rules: &Rules,
    place: &mut PlaceState,
    source: usize,
    output: &[u64],
    date: ck_sim::Date,
    ledger: &mut PlaceProductionLedger,
) -> Result<(), DataError> {
    if output.len() != rules.goods.len() || source >= place.buildings.len() {
        return Err(missing_data(
            "production.raw".into(),
            "invalid output dimensions",
        ));
    }
    let day = SurplusDay {
        origin: Origin::Raw,
        date,
        anchor: date.month,
        degree_hours: &place.dh_months,
        days: &place.dh_month_days,
    };
    for (good, &units) in output.iter().enumerate() {
        if units == 0 {
            continue;
        }
        let lot = food_credit::CreditLot {
            units,
            per_unit: rules.goods[good].kcal,
            extra: 0,
            spoilage_age: 0,
            owner_move: None,
            own_make: true,
        };
        settle_own_output(
            rules,
            &mut place.pops,
            &mut place.buildings,
            source,
            good,
            &[(None, lot)],
            &mut place.counters,
            ledger,
            true,
            Some(&day),
        )?;
    }
    Ok(())
}

/// Route daily recipe output with the building kind's exact CK-517 gain rate.
/// Retained units join the month's make and food credit follows the landing.
///
/// # Errors
/// Returns an error for invalid dimensions, rates or overflowing credit.
pub fn route_daily_recipe(
    rules: &Rules,
    place: &mut PlaceState,
    source: usize,
    output: &[u64],
    rates: &[Option<switching::Fraction>],
    date: ck_sim::Date,
    ledger: &mut PlaceProductionLedger,
) -> Result<(), DataError> {
    let fail = || {
        missing_data(
            "production.recipe".into(),
            "invalid recipe output or credit",
        )
    };
    if output.len() != rules.goods.len()
        || rates.len() != output.len()
        || source >= place.buildings.len()
    {
        return Err(fail());
    }
    let day = SurplusDay {
        origin: Origin::Recipe,
        date,
        anchor: date.month,
        degree_hours: &place.dh_months,
        days: &place.dh_month_days,
    };
    for (good, &units) in output.iter().enumerate() {
        if units == 0 {
            continue;
        }
        let kcal = if let Some(rate) = &rates[good] {
            if rate.denominator == bigint::Big::default() {
                return Err(fail());
            }
            let total = rate
                .numerator
                .mul(&bigint::Big::new(u128::from(units)))
                .divmod(&rate.denominator)
                .0
                .to_u128()
                .ok_or_else(fail)?;
            u64::try_from(total).map_err(|_| fail())?
        } else {
            0
        };
        let mut lot = food_credit::CreditLot::new(units, kcal).ok_or_else(fail)?;
        lot.own_make = true;
        settle_own_output(
            rules,
            &mut place.pops,
            &mut place.buildings,
            source,
            good,
            &[(None, lot)],
            &mut place.counters,
            ledger,
            true,
            Some(&day),
        )?;
    }
    Ok(())
}

pub(super) fn needs_draw_order(buildings: &[BuildingState]) -> Vec<usize> {
    let mut order = (0..buildings.len()).collect::<Vec<_>>();
    order.sort_by_key(|&index| {
        let building = &buildings[index];
        let tier = match building.kind.as_str() {
            "barn" if building.storage.is_some() => 1,
            "granary" if building.storage.is_some() => 2,
            _ => 0,
        };
        (tier, index)
    });
    order
}

#[expect(
    clippy::too_many_arguments,
    reason = "Liquidation carries its excluded debtor and owners through every surplus route."
)]
pub(super) fn route_pop_surplus_excluding(
    rules: &Rules,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    giver: usize,
    good: usize,
    mut remaining: u64,
    excluded_building: Option<usize>,
    excluded_pops: &[usize],
    mut age: Option<&mut spoilage::Ages>,
) -> Result<u64, DataError> {
    if remaining == 0 {
        return Ok(0);
    }
    let storehouse = storehouse_index(buildings, excluded_building);
    let key = u32::try_from(good)
        .map_err(|_| missing_data("spoilage.route".into(), "good index overflow"))?;
    if let Some(index) = storehouse {
        let before = buildings[index]
            .storehouse_accounts
            .as_ref()
            .and_then(|a| a.pops.get(giver))
            .and_then(|a| a.get(good))
            .copied()
            .unwrap_or(0);
        let source = remaining;
        remaining = receive_storehouse_at(rules, buildings, index, Some(giver), good, remaining)?;
        if let Some(ages) = age.as_deref_mut() {
            let owner = u32::try_from(giver)
                .map_err(|_| missing_data("spoilage.route".into(), "pop index overflow"))?;
            let target = buildings[index]
                .recipe_state
                .account_spoilage
                .entry(owner)
                .or_default();
            ages.transfer(target, key, source, source - remaining, before, 1)
                .ok_or_else(|| missing_data("spoilage.route".into(), "invalid account age"))?;
            if target.is_empty() {
                buildings[index]
                    .recipe_state
                    .account_spoilage
                    .remove(&owner);
            }
        }
    }
    route_past_account(
        rules,
        pops,
        buildings,
        giver,
        good,
        remaining,
        excluded_building,
        excluded_pops,
        age,
    )
}

fn storehouse_index(buildings: &[BuildingState], excluded: Option<usize>) -> Option<usize> {
    buildings
        .iter()
        .enumerate()
        .find_map(|(i, b)| (Some(i) != excluded && b.storehouse_accounts.is_some()).then_some(i))
}

/// Whether surplus of this good may enter an ordinary building. A workshop or lumber camp takes only what it makes or uses, because
/// other goods would take the room of its own products.
fn has_use(rules: &Rules, building: &BuildingState, good: usize) -> Result<bool, DataError> {
    if !is_craft_workshop(&building.kind) && building.kind != "lumber_camp" {
        return Ok(true);
    }
    Ok(makes(rules, &building.kind, good) || building_target_cap(rules, building, good)? > 0)
}

/// How much of `offered` surplus may enter the building at all, before its caps. What a workshop only uses enters only the room that its
/// own products do not need: its store without the room for two months of its make (CK-821). Goods outside take no room.
pub(crate) fn open_to_surplus(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
    offered: u64,
) -> Result<u64, DataError> {
    if !has_use(rules, building, good)? {
        return Ok(0);
    }
    let item = &rules.goods[good];
    if !is_craft_workshop(&building.kind)
        || makes(rules, &building.kind, good)
        || item.stacked_outside
        || item.volume_ml == 0
    {
        return Ok(offered);
    }
    let materials = rules
        .goods
        .iter()
        .zip(&building.stock)
        .enumerate()
        .filter(|(index, (item, _))| !item.stacked_outside && !makes(rules, &building.kind, *index))
        .map(|(_, (item, units))| u128::from(item.volume_ml) * u128::from(*units))
        .sum::<u128>();
    let room = store_capacity_ml(rules, building)?
        .saturating_sub(made_room_ml(rules, building)?)
        .saturating_sub(materials);
    Ok(
        u64::try_from(room / u128::from(item.volume_ml))
            .map_or(offered, |units| units.min(offered)),
    )
}

/// The surplus route after the giver's own account. Nothing comes back to a giver with nobody left: it owns and works in no building,
/// and alms pass it by.
#[expect(
    clippy::too_many_arguments,
    reason = "Liquidation carries its excluded debtor and owners through every surplus route."
)]
#[expect(
    clippy::too_many_lines,
    reason = "The surplus route keeps ownership and overflow ordering together."
)]
pub(super) fn route_past_account(
    rules: &Rules,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    giver: usize,
    good: usize,
    mut remaining: u64,
    excluded_building: Option<usize>,
    excluded_pops: &[usize],
    mut age: Option<&mut spoilage::Ages>,
) -> Result<u64, DataError> {
    let storehouse = storehouse_index(buildings, excluded_building);
    let key = u32::try_from(good)
        .map_err(|_| missing_data("spoilage.route".into(), "good index overflow"))?;
    let mut owner_shares = Vec::with_capacity(buildings.len());
    for index in 0..buildings.len() {
        owner_shares.push(resolve_owner_shares_for(pops, buildings, index)?);
    }
    let owns = owner_shares.iter().any(|shares| shares[giver] > 0);
    let mut tried = vec![false; buildings.len()];
    for church in [false, true] {
        if remaining == 0 {
            return Ok(0);
        }
        let mut indexes = Vec::new();
        let mut weights = Vec::new();
        let mut caps = Vec::new();
        for (index, building) in buildings.iter().enumerate() {
            if Some(index) == excluded_building {
                continue;
            }
            if building.storage.is_some() {
                continue;
            }
            let weight = if church {
                if tried[index]
                    || !rules
                        .buildings
                        .iter()
                        .any(|b| b.id == building.kind && b.church)
                {
                    0
                } else {
                    u64::from(building.levels)
                }
            } else if owns {
                owner_shares[index][giver]
            } else {
                building
                    .employment
                    .get(giver)
                    .map_or(0, |entry| entry.workers)
            };
            if weight == 0 {
                continue;
            }
            tried[index] = true;
            let mut copy = building.clone();
            let offered = open_to_surplus(rules, building, good, remaining)?;
            let left = if copy.storehouse_accounts.is_some() {
                receive_storehouse(rules, &mut copy, None, good, offered)?
            } else {
                receive_building(rules, &mut copy, good, offered)?
            };
            indexes.push(index);
            weights.push(weight);
            caps.push(offered - left);
        }
        let shares = split_with_caps(remaining, &weights, &caps)
            .map_err(|error| missing_data("surplus.split".to_owned(), error))?;
        for (index, share) in indexes.into_iter().zip(shares) {
            let building = &mut buildings[index];
            let before = building
                .storehouse_accounts
                .as_ref()
                .map_or(building.stock[good], |a| a.communal[good]);
            let left = if building.storehouse_accounts.is_some() {
                receive_storehouse(rules, building, None, good, share)?
            } else {
                receive_building(rules, building, good, share)?
            };
            let received = share - left;
            if let Some(ages) = age.as_deref_mut() {
                let target = if building.storehouse_accounts.is_some() {
                    &mut building.recipe_state.communal_spoilage
                } else {
                    &mut building.recipe_state.stock_spoilage
                };
                ages.transfer(target, key, remaining, received, before, 1)
                    .ok_or_else(|| missing_data("spoilage.route".into(), "invalid building age"))?;
            }
            remaining -= received;
        }
        if !church && owns && remaining > 0 {
            let mut storage = buildings
                .iter()
                .enumerate()
                .filter_map(|(index, building)| {
                    if Some(index) == excluded_building
                        || building.storage.is_none()
                        || owner_shares[index][giver] == 0
                    {
                        return None;
                    }
                    let tier = u8::from(building.kind != "granary");
                    Some((tier, std::cmp::Reverse(owner_shares[index][giver]), index))
                })
                .collect::<Vec<_>>();
            storage.sort_unstable();
            for (_, _, index) in storage {
                let building = &mut buildings[index];
                let before = building.stock[good];
                let source = remaining;
                remaining = receive_building(rules, building, good, remaining)?;
                if let Some(ages) = age.as_deref_mut() {
                    ages.transfer(
                        &mut building.recipe_state.stock_spoilage,
                        key,
                        source,
                        source - remaining,
                        before,
                        1,
                    )
                    .ok_or_else(|| missing_data("spoilage.route".into(), "invalid storage age"))?;
                }
                if remaining == 0 {
                    break;
                }
            }
        }
    }
    if remaining == 0 {
        return Ok(0);
    }
    let order = alms_order(rules, pops, storehouse.and_then(|i| buildings.get(i)))?;
    for index in order {
        if index != giver && !excluded_pops.contains(&index) {
            let before = pops[index].stock[good];
            let source = remaining;
            remaining = receive_pop(rules, &mut pops[index], good, remaining)?;
            if let Some(ages) = age.as_deref_mut() {
                ages.transfer(
                    &mut pops[index].consumption.stock_spoilage,
                    key,
                    source,
                    source - remaining,
                    before,
                    1,
                )
                .ok_or_else(|| missing_data("spoilage.route".into(), "invalid alms age"))?;
            }
        }
    }
    Ok(remaining)
}
