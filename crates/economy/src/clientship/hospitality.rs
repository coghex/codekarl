//! Winter hospitality meals and benefits for lords and clients.

use super::{
    ContractBook, Date, EconomyState, PlaceEstateLocks, PlaceState, PopState, Rules, food_energy,
};

/// Whether `date` falls inside winter hospitality (1–10 December, CK-475 §4.2).
#[must_use]
pub const fn is_hospitality_day(date: Date) -> bool {
    date.month == 12 && date.day >= 1 && date.day <= 10
}

/// Active clients owing winter hospitality to `lord_id`, in contract creation order.
#[must_use]
pub fn hospitality_clients(rules: &Rules, book: &ContractBook, lord_id: u64) -> Vec<u64> {
    book.records
        .values()
        .filter(|record| {
            record.parties[0] == lord_id
                && !book.estates.contains_key(&record.parties[0])
                && !book.estates.contains_key(&record.parties[1])
                && rules
                    .contract_kinds
                    .iter()
                    .find(|kind| kind.id == record.kind)
                    .is_some_and(|kind| kind.has_effect("winter_hospitality"))
        })
        .map(|record| record.parties[1])
        .collect()
}

/// Divide `people` at home among `clients` by headcount: `⌊H / c⌋` plus 1 for the first `H mod c`.
#[must_use]
pub fn hospitality_groups(people: u64, clients: usize) -> Vec<u64> {
    if clients == 0 {
        return Vec::new();
    }
    let count = clients as u64;
    let base = people / count;
    let rem = people % count;
    (0..count)
        .map(|index| base + u64::from(index < rem))
        .collect()
}

fn cheapest_food_reference(
    rules: &Rules,
    prices: &[u64],
) -> Option<crate::contracts::FoodReference> {
    let mut best: Option<crate::contracts::FoodReference> = None;
    for (good, &price_milli) in rules.goods.iter().zip(prices) {
        if good.kcal == 0 || price_milli == 0 {
            continue;
        }
        let candidate = crate::contracts::FoodReference {
            price_milli,
            kcal: good.kcal,
        };
        if best.is_none_or(|old| {
            u128::from(candidate.price_milli) * u128::from(old.kcal)
                < u128::from(old.price_milli) * u128::from(candidate.kcal)
        }) {
            best = Some(candidate);
        }
    }
    best
}

/// Supply `requested_whole` kcal from a client's CK-470 §4.1–§4.2 food assets (personal stores,
/// owned non-storehouse buildings capped by daily floored share allowances and estate locks, and
/// the client's own storehouse account — never communal stock or another pop's share) using
/// CK-458's intake step (§§4.3–4.4).
#[expect(
    clippy::too_many_arguments,
    reason = "Client hospitality sourcing combines rules, place, asset stage, prices, culture, locks and need."
)]
fn draw_and_eat_client_share(
    rules: &Rules,
    place: &mut PlaceState,
    client_pop: usize,
    asset_stage: &mut crate::contracts::PlaceAssetStage,
    prices: &[u64],
    culture: Option<&[crate::culture_goods::CultureGood]>,
    locks: &PlaceEstateLocks,
    requested_whole: u128,
) -> Option<(Vec<u128>, Vec<u64>)> {
    let mut total_eaten = vec![0_u128; rules.goods.len()];
    let mut total_opened = vec![0_u64; rules.goods.len()];
    if requested_whole == 0 {
        return Some((total_eaten, total_opened));
    }
    let mut available_units = Vec::with_capacity(rules.goods.len());
    for good in 0..rules.goods.len() {
        available_units.push(crate::contracts::asset_stage::available_good_assets(
            asset_stage,
            place,
            client_pop,
            good,
            locks,
        )?);
    }
    let supply = if locks.is_empty() {
        None
    } else {
        Some(locks.supply_view(place, rules)?)
    };
    let diet = food_energy::meal_diet(
        rules,
        supply.as_ref().unwrap_or(place),
        client_pop,
        prices,
        culture,
    )?;
    let mut virtual_client = place.pops[client_pop].clone();
    virtual_client.stock.clone_from(&available_units);
    virtual_client.consumption.stock_spoilage = crate::spoilage::Ages::default();
    let need = u64::try_from(requested_whole).ok()?;
    let eaten = food_energy::eat_kcal_with_diet(rules, &mut virtual_client, need, Some(&diet))?;
    let mut pantry_age = place.pops[client_pop].consumption.pantry_spoilage.clone();
    for good in 0..rules.goods.len() {
        let key = u32::try_from(good).ok()?;
        let pantry_before = place.pops[client_pop]
            .consumption
            .pantry_kcal
            .get(good)
            .copied()
            .unwrap_or(0);
        let opened = available_units[good].checked_sub(virtual_client.stock[good])?;
        if opened > 0 {
            let (taken, mut age) = crate::contracts::asset_stage::debit_good_assets(
                asset_stage,
                place,
                client_pop,
                good,
                opened,
                locks,
            )?;
            if taken != opened {
                return None;
            }
            age.transfer(
                &mut pantry_age,
                key,
                opened,
                opened,
                pantry_before,
                rules.goods[good].kcal,
            )?;
            total_opened[good] = opened;
        }
        if eaten[good] > 0 {
            let held = pantry_before.checked_add(opened.checked_mul(rules.goods[good].kcal)?)?;
            let current = pantry_age.get(key);
            let removed =
                crate::spoilage::moved_remainder(held, current, u64::try_from(eaten[good]).ok()?)?;
            pantry_age.set(key, current.checked_sub(removed)?);
        }
    }
    place.pops[client_pop].consumption.pantry_spoilage = pantry_age;
    place.pops[client_pop].consumption.pantry_kcal = virtual_client.consumption.pantry_kcal;
    total_eaten.copy_from_slice(&eaten);
    Some((total_eaten, total_opened))
}

#[expect(
    clippy::too_many_arguments,
    reason = "Feeding from one pop's assets shares ownership, allowances, prices and locks."
)]
fn draw_and_eat_share(
    rules: &Rules,
    place: &mut PlaceState,
    supplier_pop: usize,
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    prices: &[u64],
    culture: Option<&[crate::culture_goods::CultureGood]>,
    locks: &PlaceEstateLocks,
    requested_whole: u128,
) -> Option<(Vec<u128>, Vec<u64>)> {
    let mut total_eaten = vec![0_u128; rules.goods.len()];
    let mut total_opened = vec![0_u64; rules.goods.len()];
    if requested_whole == 0 {
        return Some((total_eaten, total_opened));
    }
    let mut remaining = requested_whole;
    // Loop in case the supplier's personal store is smaller than the share and needs refilling from owned buildings.
    for _ in 0..8 {
        if remaining == 0 {
            break;
        }
        food_energy::draw_kcal_in_place(
            rules,
            place,
            supplier_pop,
            owners,
            allowances,
            remaining,
            prices,
            locks,
        )?;
        let supply = if locks.is_empty() {
            None
        } else {
            Some(locks.supply_view(place, rules)?)
        };
        let diet = food_energy::meal_diet(
            rules,
            supply.as_ref().unwrap_or(place),
            supplier_pop,
            prices,
            culture,
        )?;
        let before = place.pops[supplier_pop].stock.clone();
        let need = u64::try_from(remaining).ok()?;
        let eaten = if locks.is_empty() {
            food_energy::eat_kcal_with_diet(
                rules,
                &mut place.pops[supplier_pop],
                need,
                Some(&diet),
            )?
        } else {
            food_energy::eat_kcal_with_locks(
                rules,
                &mut place.pops[supplier_pop],
                supplier_pop,
                locks,
                need,
                Some(&diet),
            )?
        };
        let after = &place.pops[supplier_pop].stock;
        for (index, (&old, &new)) in before.iter().zip(after).enumerate() {
            let opened = old.checked_sub(new)?;
            total_opened[index] = total_opened[index].checked_add(opened)?;
        }
        let step_kcal = eaten
            .iter()
            .try_fold(0_u128, |sum, &kcal| sum.checked_add(kcal))?;
        for (total, amount) in total_eaten.iter_mut().zip(eaten) {
            *total = total.checked_add(amount)?;
        }
        remaining = remaining.saturating_sub(step_kcal);
        if step_kcal == 0 {
            break;
        }
    }
    Some((total_eaten, total_opened))
}

/// Feed one lord household through its active base clients during winter hospitality (CK-475 §4.2).
///
/// Updates each supplier's place-local `opened_by_place` totals so every place's consumption
/// ledger reconciles independently, applies one summed meal to the lord's cells, and charges
/// credit on any client shortfall.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "Winter hospitality coordinates cross-place client shares, lord fallback, one meal and credit."
)]
pub(crate) fn feed_hospitality_lord(
    rules: &Rules,
    state: &mut EconomyState,
    lord_place_index: usize,
    lord_pop_index: usize,
    client_ids: &[u64],
    owners_by_place: &[Vec<Vec<u64>>],
    allowances_by_place: &mut [Vec<Vec<u64>>],
    grain_by_place: &mut [food_energy::last_resort::GrainRights],
    hospitality_stages: &mut [crate::contracts::PlaceAssetStage],
    locks_by_place: &[PlaceEstateLocks],
    prices: &[Vec<u64>],
    latitude_e4: i32,
    month: u8,
    ledger: &mut crate::DailyConsumptionLedger,
    opened_by_place: &mut [Vec<u64>],
) -> Option<food_energy::NoonMeal> {
    let household =
        food_energy::household_burn(rules, &state.places[lord_place_index], lord_pop_index)?;
    let burn = household.total;
    let people = household.people();
    if burn == 0 || people == 0 {
        let consumption = &mut state.places[lord_place_index].pops[lord_pop_index].consumption;
        consumption.meal_meat_alcohol_millionths = 0;
        consumption.meal_salt_milli_g = 0;
        consumption.last_food_burn = 0;
        consumption.last_food_eaten = 0;
        consumption.sustainability = None;
        consumption.food_part_pm = 1000;
        return Some(food_energy::NoonMeal {
            eaten_by_good: vec![0; rules.goods.len()],
            burn,
            sustainability: None,
            requested: 0,
            realised: 0,
            salt_used_milli: 0,
            cells: vec![None; 10],
        });
    }

    let lord_locks = &locks_by_place[lord_place_index];
    let lord_supply = if lord_locks.is_empty() {
        None
    } else {
        Some(lord_locks.supply_view(&state.places[lord_place_index], rules)?)
    };
    let lord_supply = lord_supply
        .as_ref()
        .unwrap_or(&state.places[lord_place_index]);
    let held = food_energy::held_kcal_at_prices(
        rules,
        lord_supply,
        lord_pop_index,
        &owners_by_place[lord_place_index],
        &prices[lord_place_index],
    )?;
    let ahead = food_energy::FoodAhead::of(rules, lord_supply, lord_pop_index)?;
    let leanest = ahead.leanest(held)?;
    let sustainability = leanest.figure(burn)?;
    let requested = leanest.requested(&rules.food_energy, burn)?;
    let total_whole = u128::from(requested);

    let groups = hospitality_groups(people, client_ids.len());
    let group_shares = crate::ownership_shares::wide_shares(total_whole, &groups).ok()?;

    let mut total_eaten = vec![0_u128; rules.goods.len()];
    let mut total_supplied = 0_u128;
    let mut shortfalls = Vec::<(u64, u128, u128, usize)>::new();

    for (&client_id, &share_kcal) in client_ids.iter().zip(&group_shares) {
        if share_kcal == 0 {
            continue;
        }
        let Some((client_place_index, client_pop_index)) =
            state.places.iter().enumerate().find_map(|(pi, place)| {
                place
                    .pops
                    .iter()
                    .position(|pop| pop.id == client_id)
                    .map(|pop_i| (pi, pop_i))
            })
        else {
            continue;
        };
        let client_culture = state
            .culture_goods
            .get(&state.places[client_place_index].pops[client_pop_index].culture)
            .cloned();
        let pantry_before = state.places[client_place_index].pops[client_pop_index]
            .consumption
            .pantry_kcal
            .clone();
        let (eaten, opened) = draw_and_eat_client_share(
            rules,
            &mut state.places[client_place_index],
            client_pop_index,
            &mut hospitality_stages[client_place_index],
            &prices[client_place_index],
            client_culture.as_deref(),
            &locks_by_place[client_place_index],
            share_kcal,
        )?;
        ledger.record_pantry_meal(
            rules,
            &state.places[client_place_index],
            client_pop_index,
            pantry_before,
            opened.clone(),
            &eaten,
        )?;
        for (index, &amount) in opened.iter().enumerate() {
            opened_by_place[client_place_index][index] =
                opened_by_place[client_place_index][index].checked_add(amount)?;
            ledger.opened[index] = ledger.opened[index].checked_add(amount)?;
            credit_lord_opened_benefits(
                rules,
                &mut state.places[lord_place_index].pops[lord_pop_index],
                ledger,
                index,
                amount,
            )?;
        }
        let supplied = eaten
            .iter()
            .try_fold(0_u128, |sum, &kcal| sum.checked_add(kcal))?;
        for (total, amount) in total_eaten.iter_mut().zip(eaten) {
            *total = total.checked_add(amount)?;
        }
        total_supplied = total_supplied.checked_add(supplied)?;
        let missing = share_kcal.saturating_sub(supplied);
        shortfalls.push((client_id, missing, share_kcal, client_place_index));
    }

    // Fallback: any uncovered calories are sought from the lord's own stores by the same CK-458 step.
    let uncovered = total_whole.saturating_sub(total_supplied);
    if uncovered > 0 {
        let lord_culture = state
            .culture_goods
            .get(&state.places[lord_place_index].pops[lord_pop_index].culture)
            .cloned();
        let pantry_before = state.places[lord_place_index].pops[lord_pop_index]
            .consumption
            .pantry_kcal
            .clone();
        let (lord_eaten, lord_opened) = draw_and_eat_share(
            rules,
            &mut state.places[lord_place_index],
            lord_pop_index,
            &owners_by_place[lord_place_index],
            &mut allowances_by_place[lord_place_index],
            &prices[lord_place_index],
            lord_culture.as_deref(),
            &locks_by_place[lord_place_index],
            uncovered,
        )?;
        ledger.record_pantry_meal(
            rules,
            &state.places[lord_place_index],
            lord_pop_index,
            pantry_before,
            lord_opened.clone(),
            &lord_eaten,
        )?;
        for (index, &amount) in lord_opened.iter().enumerate() {
            opened_by_place[lord_place_index][index] =
                opened_by_place[lord_place_index][index].checked_add(amount)?;
            ledger.opened[index] = ledger.opened[index].checked_add(amount)?;
            credit_lord_opened_benefits(
                rules,
                &mut state.places[lord_place_index].pops[lord_pop_index],
                ledger,
                index,
                amount,
            )?;
        }
        let lord_supplied = lord_eaten
            .iter()
            .try_fold(0_u128, |sum, &kcal| sum.checked_add(kcal))?;
        for (total, amount) in total_eaten.iter_mut().zip(lord_eaten) {
            *total = total.checked_add(amount)?;
        }
        total_supplied = total_supplied.checked_add(lord_supplied)?;
    }

    if crate::food_plan::milling_active(rules) {
        // What the clients and his own stores lack of half a day, his own grain may give (CK-895).
        let place = &mut state.places[lord_place_index];
        let pantry_before = place.pops[lord_pop_index].consumption.pantry_kcal.clone();
        let errand = food_energy::Errand {
            rules,
            pop: lord_pop_index,
            owners: &owners_by_place[lord_place_index],
            prices: &prices[lord_place_index],
            locks: lord_locks,
        };
        let had = (burn, u64::try_from(total_supplied).ok()?);
        let allowances = &mut allowances_by_place[lord_place_index];
        let rights = &mut grain_by_place[lord_place_index];
        let raw = rights.eat(&errand, place, allowances, had, ledger)?;
        let mut eaten = vec![0_u128; rules.goods.len()];
        let mut opened = vec![0_u64; rules.goods.len()];
        raw.join(&mut eaten, &mut opened)?;
        raw.join(&mut total_eaten, &mut opened_by_place[lord_place_index])?;
        ledger.record_pantry_meal(rules, place, lord_pop_index, pantry_before, opened, &eaten)?;
        total_supplied = total_supplied.checked_add(raw.sum()?.into())?;
    }

    // Charge client credit on missing calories valued at client's place's cheapest food per calorie.
    for (client_id, missing, share_kcal, client_place_index) in shortfalls {
        let reference = cheapest_food_reference(rules, &prices[client_place_index])?;
        let short_value = missing.checked_mul(u128::from(reference.price_milli))?;
        let due_value = share_kcal.checked_mul(u128::from(reference.price_milli))?;
        state
            .contracts
            .record_shortfall(client_id, short_value, due_value)
            .ok()?;
    }

    let realised = u64::try_from(total_supplied).ok()?;
    ledger.kcal_eaten = ledger.kcal_eaten.checked_add(total_supplied)?;
    let nutrient_items = rules
        .goods
        .iter()
        .zip(&total_eaten)
        .map(|(good, &amount)| (good, amount))
        .collect::<Vec<_>>();
    let mut nutrients = food_energy::meal_nutrients(&nutrient_items)?;
    let opened_before_salt = ledger.opened.clone();
    let salt = food_energy::use_household_salt(
        rules,
        &mut state.places[lord_place_index].pops[lord_pop_index],
        people,
        ledger,
    )?;
    for (index, (&before, &after)) in opened_before_salt.iter().zip(&ledger.opened).enumerate() {
        let delta = after.checked_sub(before)?;
        opened_by_place[lord_place_index][index] =
            opened_by_place[lord_place_index][index].checked_add(delta)?;
    }
    if salt > 0 {
        let iodine = rules
            .goods
            .iter()
            .find(|good| good.id == "sea_salt")?
            .iodine_ug;
        nutrients.amounts[3] =
            nutrients.amounts[3].checked_add(u128::from(salt).checked_mul(u128::from(iodine))?)?;
    }
    food_energy::apply_weight(
        rules,
        &mut state.places[lord_place_index].pops[lord_pop_index],
        &household,
        realised,
    )?;
    food_energy::apply_meal_nutrients(
        &rules.food_energy,
        &mut state.places[lord_place_index].pops[lord_pop_index],
        &household,
        realised,
        &nutrients,
        latitude_e4,
        month,
    )?;
    let cell_energy = food_energy::cell_energies(&household, realised)?;
    let food_pm = food_energy::floor_div(i128::from(realised) * 1000, i128::from(burn))?.min(1000);
    let consumption = &mut state.places[lord_place_index].pops[lord_pop_index].consumption;
    food_energy::record_meal_exposure(rules, consumption, &total_eaten, realised, salt, people)?;
    consumption.food_part_pm = u16::try_from(food_pm).ok()?;
    consumption.last_food_burn = burn;
    consumption.last_food_eaten = realised;
    consumption.sustainability = Some(sustainability);
    Some(food_energy::NoonMeal {
        eaten_by_good: total_eaten,
        burn,
        sustainability: Some(sustainability),
        requested,
        realised,
        salt_used_milli: salt,
        cells: cell_energy,
    })
}

fn credit_lord_opened_benefits(
    rules: &Rules,
    lord: &mut PopState,
    ledger: &mut crate::DailyConsumptionLedger,
    good_index: usize,
    opened: u64,
) -> Option<()> {
    if opened == 0 {
        return Some(());
    }
    let good = &rules.goods[good_index];
    for (tier, value) in [(1, good.niceties_centi), (2, good.luxuries_centi)] {
        let added = opened.checked_mul(u64::from(value))?;
        let balance = if tier == 1 {
            &mut lord.consumption.food_niceties_centi
        } else {
            &mut lord.consumption.luxuries_centi
        };
        *balance = balance.checked_add(added)?;
        ledger.opened_benefits_centi[tier] =
            ledger.opened_benefits_centi[tier].checked_add(u128::from(added))?;
    }
    Some(())
}
