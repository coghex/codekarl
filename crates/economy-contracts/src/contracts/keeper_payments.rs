//! World keeper wages and outstanding keeper debt payments.

use super::{CloseoutHost, Date, GameTime, PlaceEstateLocks, WorldAssets, completion_reward};

/// Pay the current month's keeper claims after the debt pass. Claims are in
/// building, owner, then keeper order and are valued in milli-price units.
/// The caller derives them from the committed offer and staffed days.
///
/// # Errors
/// Rejects invalid parties, stocks, prices, credits or arithmetic atomically.
pub fn pay_keeper_wages(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    today: Date,
    claims: &[(u64, u64, u64)],
    opening_prices: &[Vec<u64>],
) -> Result<(), &'static str> {
    pay_keeper_wages_traced(rules, state, today, claims, opening_prices).map(|_| ())
}

/// Pay the month's claims of storehouse keepers, each `(debtor, creditor, amount)`, and give for each place the goods paid and received.
///
/// # Errors
/// Returns what is wrong with a claim, its parties, their stock or the prices.
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
pub fn pay_keeper_wages_traced(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    today: Date,
    claims: &[(u64, u64, u64)],
    opening_prices: &[Vec<u64>],
) -> Result<crate::GoodsMovements, &'static str> {
    let mut book = state.contracts.clone();
    let now = GameTime::from_date(today)
        .map_err(|_| "invalid keeper payday")?
        .hours();
    let mut world =
        WorldAssets::new(rules, state, &book, now).ok_or("invalid keeper wage world")?;
    if opening_prices.len() != world.state.places.len() {
        return Err("keeper wage prices missing");
    }
    let mut totals = std::collections::BTreeMap::<(u64, u64), (u128, u128)>::new();
    for &(debtor, creditor, due) in claims {
        if debtor == creditor {
            return Err("keeper cannot pay its own pop");
        }
        if due == 0 {
            continue;
        }
        let (place_index, pop_index) =
            world.location(debtor).ok_or("keeper wage debtor missing")?;
        if world.estates.contains(&debtor) || world.estates.contains(&creditor) {
            return Err("keeper wage party has an unsettled estate");
        }
        let place = &world.state.places[place_index];
        let locks = PlaceEstateLocks::snapshot(place, &book).ok_or("invalid keeper wage locks")?;
        let mut available = Vec::with_capacity(rules.goods.len());
        for (good, definition) in rules.goods.iter().enumerate() {
            let physical = *place.pops[pop_index]
                .stock
                .get(good)
                .ok_or("keeper wage stock missing")?;
            available.push(
                if rules
                    .herd_species
                    .iter()
                    .any(|species| species.animal == definition.id)
                {
                    0
                } else {
                    locks
                        .personal_available(pop_index, good, physical)
                        .ok_or("invalid keeper wage lock")?
                },
            );
        }
        let (units, unpaid) = crate::wages::personal_payment(
            opening_prices
                .get(place_index)
                .ok_or("keeper wage prices missing")?,
            &available,
            due,
        )
        .ok_or("invalid keeper wage prices")?;
        for (good, amount) in units.into_iter().enumerate() {
            if amount == 0 {
                continue;
            }
            let payer = &mut world.state.places[place_index].pops[pop_index];
            let key = u32::try_from(good).map_err(|_| "keeper wage good overflow")?;
            let mut age = crate::spoilage::Ages::default();
            payer
                .consumption
                .stock_spoilage
                .transfer(&mut age, key, payer.stock[good], amount, 0, 1)
                .ok_or("keeper wage age invalid")?;
            // Fuel paid away leaves the comfort set-aside first, or it would outlast its holding.
            crate::fuel::debit_comfort_first(rules, payer, good, amount);
            payer.stock[good] = payer.stock[good]
                .checked_sub(amount)
                .ok_or("keeper wage stock underflow")?;
            let total = &mut world.stock_flows[place_index].paid[good];
            *total = total
                .checked_add(amount)
                .ok_or("keeper wage total overflow")?;
            crate::record_food_payment(
                rules,
                &mut world.state.places[place_index].pops[pop_index],
                good,
                amount,
            )
            .map_err(|_| "keeper wage food history overflow")?;
            world.receive_good_payment(creditor, good, amount, &mut age)?;
        }
        let pair = totals.entry((debtor, creditor)).or_default();
        pair.0 = pair
            .0
            .checked_add(u128::from(due))
            .ok_or("keeper wage total overflow")?;
        pair.1 = pair
            .1
            .checked_add(u128::from(unpaid))
            .ok_or("keeper wage total overflow")?;
        if unpaid > 0 {
            book.add_keeper_debt(creditor, debtor, today, u128::from(unpaid))
                .ok_or("keeper wage debt failed")?;
        }
    }
    for ((debtor, _), (due, unpaid)) in totals {
        if unpaid > 0 {
            book.credit
                .get_mut(&debtor)
                .ok_or("keeper wage debtor credit missing")?
                .proportional_loss(50, unpaid, due)
                .ok_or("keeper wage credit loss invalid")?;
        }
    }
    world.state.contracts = book;
    let paid = world
        .stock_flows
        .iter()
        .map(|flow| (flow.paid.clone(), flow.routed.clone()))
        .collect();
    *state = world.state;
    Ok(paid)
}

/// Repay all live keeper debts in creation order, holding receipts until every
/// debtor has paid. Completion uses CK-520's saved food reference and the
/// debtor's current household size.
///
/// # Errors
/// Refuses invalid assets, credits, value arithmetic or completion context atomically.
pub fn pay_keeper_debts(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    today: Date,
    opening_prices: &[Vec<u64>],
) -> Result<(), &'static str> {
    pay_keeper_debts_traced(rules, state, today, opening_prices).map(|_| ())
}

/// Pay what is left of the keepers' old debts out of the debtors' free stock, and give for each place the goods paid and received.
///
/// # Errors
/// Returns what is wrong with a debt, its parties, their stock or the prices.
#[expect(
    clippy::too_many_lines,
    reason = "The debt pass tracks ordered payments and their stock flows together."
)]
pub fn pay_keeper_debts_traced(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    today: Date,
    opening_prices: &[Vec<u64>],
) -> Result<crate::GoodsMovements, &'static str> {
    let mut book = state.contracts.clone();
    let now = GameTime::from_date(today)
        .map_err(|_| "invalid keeper payday")?
        .hours();
    let mut world =
        WorldAssets::new(rules, state, &book, now).ok_or("invalid keeper debt world")?;
    if opening_prices.len() != world.state.places.len() {
        return Err("keeper debt prices missing");
    }
    let mut held = Vec::<(u64, usize, u64, crate::spoilage::Ages)>::new();
    let mut completed = Vec::<(u64, u64, u128)>::new();
    let debts = book.keeper_debts.keys().copied().collect::<Vec<_>>();
    for number in debts {
        let [creditor, debtor] = book
            .records
            .get(&number)
            .ok_or("keeper debt record missing")?
            .parties;
        if world.estates.contains(&creditor) || world.estates.contains(&debtor) {
            continue;
        }
        let (place_index, pop_index) =
            world.location(debtor).ok_or("keeper debt debtor missing")?;
        let locks = PlaceEstateLocks::snapshot(&world.state.places[place_index], &book)
            .ok_or("invalid keeper debt locks")?;
        book.years.entry(debtor).or_default().owed = true;
        for (good, definition) in rules.goods.iter().enumerate() {
            if rules
                .herd_species
                .iter()
                .any(|species| species.animal == definition.id)
            {
                continue;
            }
            let place = &mut world.state.places[place_index];
            let price = *opening_prices
                .get(place_index)
                .and_then(|prices| prices.get(good))
                .ok_or("keeper debt price missing")?;
            if price == 0 {
                continue;
            }
            let stock = *place.pops[pop_index]
                .stock
                .get(good)
                .ok_or("keeper debt stock missing")?;
            let available = locks
                .personal_available(pop_index, good, stock)
                .ok_or("invalid keeper debt lock")?;
            let debt = book
                .keeper_debts
                .get_mut(&number)
                .ok_or("keeper debt principal missing")?;
            let amount = u64::try_from(
                (debt.principal_milli / u128::from(price)).min(u128::from(available)),
            )
            .map_err(|_| "keeper debt units overflow")?;
            if amount == 0 {
                continue;
            }
            let paid = u128::from(amount)
                .checked_mul(u128::from(price))
                .ok_or("keeper debt payment overflow")?;
            debt.repay(paid).ok_or("keeper debt repayment invalid")?;
            let payer = &mut place.pops[pop_index];
            let key = u32::try_from(good).map_err(|_| "keeper debt good overflow")?;
            let mut age = crate::spoilage::Ages::default();
            payer
                .consumption
                .stock_spoilage
                .transfer(&mut age, key, stock, amount, 0, 1)
                .ok_or("keeper debt age invalid")?;
            payer.stock[good] = stock
                .checked_sub(amount)
                .ok_or("keeper debt stock underflow")?;
            let total = &mut world.stock_flows[place_index].paid[good];
            *total = total
                .checked_add(amount)
                .ok_or("keeper debt total overflow")?;
            crate::record_food_payment(rules, &mut place.pops[pop_index], good, amount)
                .map_err(|_| "keeper debt food history overflow")?;
            held.push((creditor, good, amount, age));
        }
        let debt = book
            .keeper_debts
            .get(&number)
            .ok_or("keeper debt principal missing")?;
        if debt.principal_milli == 0 {
            completed.push((number, debtor, debt.given_value));
        } else {
            book.years.entry(debtor).or_default().short = true;
        }
    }
    for (number, debtor, given) in completed {
        let (people, reference) = world
            .completion_context(debtor)?
            .ok_or("keeper debt completion context missing")?;
        let amount =
            completion_reward(given, people, reference).ok_or("keeper debt reward invalid")?;
        book.credit
            .get_mut(&debtor)
            .ok_or("keeper debt credit missing")?
            .award(amount);
        book.records
            .remove(&number)
            .ok_or("keeper debt record missing")?;
        book.keeper_debts
            .remove(&number)
            .ok_or("keeper debt principal missing")?;
    }
    for (creditor, good, amount, mut age) in held {
        world.receive_good_payment(creditor, good, amount, &mut age)?;
    }
    world.state.contracts = book;
    let paid = world
        .stock_flows
        .iter()
        .map(|flow| (flow.paid.clone(), flow.routed.clone()))
        .collect();
    *state = world.state;
    Ok(paid)
}
