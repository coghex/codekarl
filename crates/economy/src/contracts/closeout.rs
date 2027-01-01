//! Debt valuation, successor loans, and settlement with named or substitute assets.

use super::{
    AnimalLot, BundleItem, Contract, Date, Direction, FoodReference, GameTime, OrderedBundle,
    Period, PrincipalPart, Resource, Schedule, SettlementHost, TermCarry, TermItem,
};

/// Asset queries needed by close-out after the due-payment pass.
pub trait CloseoutHost: SettlementHost {
    /// All substitutable goods, including live-herd resources, in canonical good order.
    fn substitutable(&self) -> Vec<Resource>;
    /// Whole units the payer can still draw in this stage.
    ///
    /// # Errors
    /// Refuses malformed assets, ownership or locks.
    fn available(&self, payer: u64, resource: Resource) -> Result<u64, &'static str>;
    /// The same as the payer would give them: animals from each herd apart, in the order of the draw (CK-881). A good has one lot.
    ///
    /// # Errors
    /// Refuses malformed assets, ownership or locks.
    fn lots(&self, payer: u64, resource: Resource) -> Result<Vec<AnimalLot>, &'static str> {
        Ok(vec![AnimalLot::counted(self.available(payer, resource)?)])
    }
    /// Move exactly these units out of the `lots` in one payment.
    ///
    /// # Errors
    /// As [`SettlementHost::transfer`], and if the lots are no longer there as they were.
    fn transfer_lots(
        &mut self,
        payer: u64,
        receiver: u64,
        resource: Resource,
        lots: &[AnimalLot],
    ) -> Result<(), &'static str> {
        transfer_counted(self, payer, receiver, resource, lots)
    }
    /// Population and saved month food reference used for completion credit.
    ///
    /// # Errors
    /// Refuses a missing payer, missing food reference or overflowing population.
    fn completion_context(
        &self,
        _payer: u64,
    ) -> Result<Option<(u64, FoodReference)>, &'static str> {
        Ok(None)
    }
}

/// Move the units of some lots by their number alone.
pub(super) fn transfer_counted<H: SettlementHost>(
    host: &mut H,
    payer: u64,
    receiver: u64,
    resource: Resource,
    lots: &[AnimalLot],
) -> Result<(), &'static str> {
    let units = lots
        .iter()
        .try_fold(0_u64, |sum, lot| sum.checked_add(lot.heads))
        .ok_or("contract payment overflow")?;
    if host.transfer(payer, receiver, resource, units)? != units {
        return Err("contract substitute availability changed");
    }
    Ok(())
}

/// Pay one debt with what was taken for it. What there is of one resource goes at once, so that animals join each herd once.
pub(super) fn pay_taken<H: CloseoutHost>(
    host: &mut H,
    payer: u64,
    receiver: u64,
    taken: Vec<(Resource, AnimalLot)>,
) -> Result<(), &'static str> {
    let mut payments = Vec::<(Resource, Vec<AnimalLot>)>::new();
    for (resource, lot) in taken {
        match payments.iter_mut().find(|other| other.0 == resource) {
            Some((_, lots)) => lots.push(lot),
            None => payments.push((resource, vec![lot])),
        }
    }
    for (resource, lots) in payments {
        host.transfer_lots(payer, receiver, resource, &lots)?;
    }
    Ok(())
}

/// Unpaid named quantities after the in-kind pass of a close-out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedRemainder {
    /// Unpaid arrears, in whole units.
    pub arrears: OrderedBundle<u64>,
    /// Unpaid final payment or principal, in millionths of a unit.
    pub principal: OrderedBundle<PrincipalPart>,
    /// Value of the original claim at the payer's current prices, in billionths.
    pub due_value: u128,
}

/// Pay named arrears first, then whole units of the final payment or principal.
/// Fractional principal remains for the substitute pass. On failure the host is unchanged.
///
/// # Errors
/// Refuses missing prices, overflowing values or failed asset operations.
pub fn pay_named_closeout<H: SettlementHost>(
    host: &mut H,
    payer: u64,
    receiver: u64,
    arrears: &OrderedBundle<u64>,
    principal: &OrderedBundle<PrincipalPart>,
) -> Result<NamedRemainder, &'static str> {
    let mut next = host.clone();
    let mut result = NamedRemainder {
        arrears: arrears.clone(),
        principal: principal.clone(),
        due_value: 0,
    };
    for entry in arrears.iter() {
        let (resource, amount) = (entry.resource, entry.value);
        let price = next.unit_value(payer, resource)?;
        if price == 0 {
            return Err("contract unit value is zero");
        }
        result.due_value = result
            .due_value
            .checked_add(
                u128::from(amount)
                    .checked_mul(price)
                    .ok_or("contract value overflow")?,
            )
            .ok_or("contract value overflow")?;
    }
    for entry in principal.iter() {
        let (resource, part) = (entry.resource, &entry.value);
        let price = next.unit_value(payer, resource)?;
        if price == 0 || price % 1_000_000 != 0 {
            return Err("invalid contract price");
        }
        let value = part
            .millionths
            .checked_mul(price / 1_000_000)
            .ok_or("contract value overflow")?;
        result.due_value = result
            .due_value
            .checked_add(value)
            .ok_or("contract value overflow")?;
    }
    for entry in arrears.iter() {
        let (resource, amount) = (entry.resource, entry.value);
        let paid = next.transfer(payer, receiver, resource, amount)?;
        let missing = amount
            .checked_sub(paid)
            .ok_or("contract transfer exceeds arrears")?;
        *result
            .arrears
            .get_mut(resource)
            .ok_or("contract arrears missing")? = missing;
    }
    for entry in principal.iter() {
        let (resource, part) = (entry.resource, &entry.value);
        let whole = u64::try_from(part.millionths / 1_000_000)
            .map_err(|_| "contract principal too large")?;
        let paid = next.transfer(payer, receiver, resource, whole)?;
        if paid > whole {
            return Err("contract transfer exceeds principal");
        }
        result
            .principal
            .get_mut(resource)
            .ok_or("contract principal missing")?
            .millionths -= u128::from(paid) * 1_000_000;
    }
    *host = next;
    Ok(result)
}

/// Scale each missing named quantity by the exact unpaid-value fraction, flooring once.
/// Returns `None` for an invalid fraction or an unrepresentable result.
#[must_use]
pub fn book_principal(
    missing: &[u128],
    remainder: u128,
    value: u128,
) -> Option<Vec<PrincipalPart>> {
    use num_bigint::BigUint;
    if value == 0 || remainder > value {
        return None;
    }
    let denominator = BigUint::from(value);
    missing
        .iter()
        .map(|&units| {
            let numerator = BigUint::from(units) * BigUint::from(remainder);
            let rounded = &numerator % &denominator != BigUint::from(0_u8);
            Some(PrincipalPart {
                millionths: u128::try_from(numerator / &denominator).ok()?,
                rounded,
            })
        })
        .collect()
}

/// What happens to one direction after its in-kind and substitute passes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DebtResolution {
    /// Everything owed was paid, qualifying for completion credit.
    Paid,
    /// A forced successor and its close-out credit loss.
    Successor {
        /// Principal by named good.
        principal: Vec<PrincipalPart>,
        /// Close-out loss in per-mille.
        loss_pm: u16,
    },
    /// A renewed loan with the fixed 50-per-mille loss.
    Renewal {
        /// Renewed principal by named good.
        principal: Vec<PrincipalPart>,
    },
    /// A remainder too small to book or renew, with its proportional loss.
    WrittenOff {
        /// Write-off loss in per-mille.
        loss_pm: u16,
    },
}

/// Construct a forced successor or renewal without transferring its principal again.
/// The returned record receives a creation number when it is inserted in the book.
#[must_use]
pub fn successor_loan(
    lender: u64,
    borrower: u64,
    today: Date,
    principal: OrderedBundle<PrincipalPart>,
    rate_pm: u16,
    duration: u32,
) -> Option<Contract> {
    if lender == borrower || !principal.values().any(|part| part.millionths > 0) {
        return None;
    }
    let start = GameTime::from_date(Date { hour: 12, ..today })
        .ok()?
        .hours();
    let term = OrderedBundle::new(
        principal
            .iter()
            .map(|item| BundleItem {
                resource: item.resource,
                value: TermItem {
                    base_millionths: item.value.millionths,
                    arrears: 0,
                    carry: TermCarry::default(),
                },
            })
            .collect(),
    )?;
    Some(Contract {
        kind: "loan".to_owned(),
        parties: [lender, borrower],
        start,
        number: 0,
        schedule: Schedule::new(today, Period::Monthly, Some(duration))?,
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 1,
            initial: OrderedBundle::default(),
            final_payment: OrderedBundle::default(),
            term,
            principal,
            rate_pm,
            term_due_once: false,
        }],
    })
}

/// Resolve a close-out or loan maturity after substitutes have been paid.
/// Missing quantities are millionths, prices are thousandths, and both values are billionths.
/// At maturity `cheapest_named_unit` includes named goods already paid in kind.
#[must_use]
pub fn resolve_debt(
    missing: &[u128],
    prices_milli: &[u64],
    remainder: u128,
    due_value: u128,
    cheapest_named_unit: Option<u128>,
) -> Option<DebtResolution> {
    use num_bigint::BigUint;
    if missing.len() != prices_milli.len() {
        return None;
    }
    if remainder == 0 {
        return Some(DebtResolution::Paid);
    }
    if due_value == 0 || remainder > due_value || prices_milli.contains(&0) {
        return None;
    }
    let missing_value = missing
        .iter()
        .zip(prices_milli)
        .try_fold(0_u128, |total, (quantity, price)| {
            total.checked_add(quantity.checked_mul(u128::from(*price))?)
        })?;
    if missing_value == 0 || remainder > missing_value {
        return None;
    }
    let principal = book_principal(missing, remainder, missing_value)?;
    let nonzero = principal.iter().any(|part| part.millionths > 0);
    let loss = || -> Option<u16> {
        u16::try_from(BigUint::from(100_u8) * BigUint::from(remainder) / BigUint::from(due_value))
            .ok()
    };
    match cheapest_named_unit {
        None if nonzero => Some(DebtResolution::Successor {
            principal,
            loss_pm: loss()?,
        }),
        Some(0) => None,
        Some(cheapest) if remainder >= cheapest && nonzero => {
            Some(DebtResolution::Renewal { principal })
        }
        _ => Some(DebtResolution::WrittenOff { loss_pm: loss()? }),
    }
}

/// Book a term base from value and price, rounding to the nearest millionth, halves up.
#[must_use]
pub fn base_from_value(value: u128, price: u128) -> Option<u128> {
    use num_bigint::BigUint;
    if price == 0 {
        return None;
    }
    let numerator = BigUint::from(value) * BigUint::from(1_000_000_u32);
    let divisor = BigUint::from(price);
    let quotient = &numerator / &divisor;
    let extra = (&numerator % &divisor) * BigUint::from(2_u8) >= divisor;
    u128::try_from(quotient + BigUint::from(u8::from(extra))).ok()
}

/// Read a good's price at the contract stage: the current sparse-market price or base if absent.
#[must_use]
pub fn contract_price_milli(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    good: usize,
) -> Option<u64> {
    let definition = rules.goods.get(good)?;
    let key = u32::try_from(good).ok()?;
    match place.market.price(key) {
        Some(price) if price > 0 => Some(price),
        Some(_) => None,
        None => definition.base_price.checked_mul(1000),
    }
}

/// Value a millionth-unit quantity at a milli-price in billionths of a price unit.
#[must_use]
pub fn quantity_value(quantity_millionths: u128, price_milli: u64) -> Option<u128> {
    quantity_millionths.checked_mul(u128::from(price_milli))
}

/// The maximum substitute overpayment allowed by the rounded-principal flags.
#[must_use]
pub fn rounding_tolerance(principal: &[PrincipalPart], prices_milli: &[u64]) -> Option<u128> {
    if principal.len() != prices_milli.len() || prices_milli.contains(&0) {
        return None;
    }
    principal
        .iter()
        .zip(prices_milli)
        .try_fold(0_u128, |sum, (part, price)| {
            sum.checked_add(if part.rounded { u128::from(*price) } else { 0 })
        })
}

/// Compute a whole-unit share of opening stock, flooring once.
#[must_use]
pub fn whole_share(stock: u64, weight: u64, total_weight: u64) -> Option<u64> {
    if total_weight == 0 || weight > total_weight {
        return None;
    }
    u64::try_from(u128::from(stock) * u128::from(weight) / u128::from(total_weight)).ok()
}

/// One available substitute good and its value in billionths of a price unit per whole unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Substitute {
    /// Index in the order of the payer's goods, and of the lots of each, used to break equal-price ties.
    pub good: usize,
    /// Available whole units.
    pub units: u64,
    /// Value of a whole unit; must be positive.
    pub unit_value: u128,
}

/// Result of allocating substitute goods to arrears first, then principal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubstitutePayment {
    /// Taken units in descending value and good-order tie order.
    pub taken: Vec<(usize, u64)>,
    /// Arrears value still owed.
    pub arrears_left: u128,
    /// Principal or final-payment value still owed.
    pub principal_left: u128,
    /// Value transferred in excess of the booked claim, at most the tolerance.
    pub overpaid: u128,
}

/// Allocate whole-unit substitutes without overpaying arrears; tolerance applies only after arrears are covered.
#[must_use]
pub fn allocate_substitutes(
    arrears: u128,
    principal: u128,
    tolerance: u128,
    available: &[Substitute],
) -> Option<SubstitutePayment> {
    if available.iter().any(|good| good.unit_value == 0) {
        return None;
    }
    let mut goods = available.to_vec();
    goods.sort_by(|a, b| b.unit_value.cmp(&a.unit_value).then(a.good.cmp(&b.good)));
    let mut seen = std::collections::BTreeSet::new();
    if goods.iter().any(|good| !seen.insert(good.good)) {
        return None;
    }
    let mut result = SubstitutePayment {
        taken: Vec::new(),
        arrears_left: arrears,
        principal_left: principal,
        overpaid: 0,
    };
    for item in goods {
        let owed = result.arrears_left.checked_add(result.principal_left)?;
        if owed == 0 {
            break;
        }
        let strict = u128::from(item.units).min(owed / item.unit_value);
        let strict_value = strict.checked_mul(item.unit_value)?;
        let arrears_paid = result.arrears_left.min(strict_value);
        result.arrears_left -= arrears_paid;
        result.principal_left -= strict_value - arrears_paid;
        let mut count = u64::try_from(strict).ok()?;
        if count < item.units
            && result.arrears_left == 0
            && result.principal_left > 0
            && item.unit_value <= result.principal_left.saturating_add(tolerance)
        {
            result.overpaid = item.unit_value.saturating_sub(result.principal_left);
            result.principal_left = result.principal_left.saturating_sub(item.unit_value);
            count += 1;
        }
        if count != 0 {
            result.taken.push((item.good, count));
        }
    }
    Some(result)
}

/// The value of one unit that fetches `pm` thousandths of a resource whose unit is worth `value`, both in billionths of a price unit.
pub(super) fn lot_value(value: u128, pm: u16) -> Option<u128> {
    const PRICE: u128 = 1_000_000;
    if pm == 1000 {
        return Some(value);
    }
    crate::herd_condition::worth_at(value / PRICE, pm).checked_mul(PRICE)
}

/// Pay available substitutes against the result of the in-kind pass.
/// Values and the tolerance are computed at the payer's current prices. The host is unchanged on error.
///
/// # Errors
/// Refuses missing prices, overflow, inconsistent asset availability or a failed transfer.
pub fn pay_substitutes<H: CloseoutHost>(
    host: &mut H,
    payer: u64,
    receiver: u64,
    missing: &NamedRemainder,
) -> Result<SubstitutePayment, &'static str> {
    let mut next = host.clone();
    let mut arrears_value = 0_u128;
    for entry in missing.arrears.iter() {
        let (resource, units) = (entry.resource, entry.value);
        arrears_value = arrears_value
            .checked_add(
                u128::from(units)
                    .checked_mul(next.unit_value(payer, resource)?)
                    .ok_or("contract value overflow")?,
            )
            .ok_or("contract value overflow")?;
    }
    let mut principal_value = 0_u128;
    let mut tolerance = 0_u128;
    for entry in missing.principal.iter() {
        let (resource, part) = (entry.resource, &entry.value);
        let value = next.unit_value(payer, resource)?;
        if value == 0 || value % 1_000_000 != 0 {
            return Err("invalid contract price");
        }
        let price = value / 1_000_000;
        principal_value = principal_value
            .checked_add(
                part.millionths
                    .checked_mul(price)
                    .ok_or("contract value overflow")?,
            )
            .ok_or("contract value overflow")?;
        if part.rounded {
            tolerance = tolerance
                .checked_add(price)
                .ok_or("contract tolerance overflow")?;
        }
    }
    let resources = next.substitutable();
    let mut candidates = Vec::new();
    let mut wares = Vec::new();
    for &resource in &resources {
        for lot in next.lots(payer, resource)? {
            if lot.heads > 0 {
                let value = next.unit_value(payer, resource)?;
                candidates.push(Substitute {
                    good: wares.len(),
                    units: lot.heads,
                    unit_value: lot_value(value, lot.pm()).ok_or("contract value overflow")?,
                });
            }
            wares.push((resource, lot));
        }
    }
    let payment = allocate_substitutes(arrears_value, principal_value, tolerance, &candidates)
        .ok_or("invalid substitute allocation")?;
    let mut taken = Vec::new();
    for &(index, heads) in &payment.taken {
        let (resource, lot) = *wares.get(index).ok_or("contract substitute missing")?;
        taken.push((resource, AnimalLot { heads, ..lot }));
    }
    pay_taken(&mut next, payer, receiver, taken)?;
    *host = next;
    Ok(payment)
}

/// Result of one close-out direction, with the resource order of a booked principal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosedDirection {
    /// Value transferred while closing, including tolerated overpayment.
    pub paid_value: u128,
    /// Resources corresponding to the principal in a successor or renewal.
    pub resources: Vec<Resource>,
    /// The outcome after in-kind and substitute payments.
    pub outcome: DebtResolution,
}

/// What a close-out does with the fief its payer owes as the final payment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FiefClaim {
    /// The whole final payment is owed: a forced end, an estate, or a term served that gives the fief back.
    Owed,
    /// The fief is neither owed nor counted as paid: the term is served and it stays with the client.
    Kept,
    /// This many heads stay where they are for a new contract, and count as given back.
    Carried(u64),
}

/// Take from a named principal what `fief` does not ask for, and return the value of the heads carried.
fn relieve_fief<H: SettlementHost>(
    host: &H,
    payer: u64,
    principal: OrderedBundle<PrincipalPart>,
    fief: FiefClaim,
) -> Result<(OrderedBundle<PrincipalPart>, u128), &'static str> {
    let carried = match fief {
        FiefClaim::Owed => return Ok((principal, 0)),
        FiefClaim::Kept => None,
        FiefClaim::Carried(heads) => Some(heads),
    };
    let mut value = 0_u128;
    let mut left = Vec::new();
    for item in principal.iter() {
        let mut part = item.value;
        if matches!(item.resource, Resource::Herd(_)) {
            let Some(heads) = carried else {
                continue;
            };
            part.millionths = part
                .millionths
                .checked_sub(u128::from(heads) * 1_000_000)
                .ok_or("carried fief exceeds the fief owed")?;
            value = u128::from(heads)
                .checked_mul(host.unit_value(payer, item.resource)?)
                .and_then(|heads| heads.checked_add(value))
                .ok_or("contract value overflow")?;
            if part.millionths == 0 {
                continue;
            }
        }
        left.push(BundleItem {
            resource: item.resource,
            value: part,
        });
    }
    Ok((
        OrderedBundle::new(left).ok_or("duplicate final resource")?,
        value,
    ))
}

fn direction_claim(
    direction: &Direction,
) -> Result<(OrderedBundle<u64>, OrderedBundle<PrincipalPart>), &'static str> {
    if !direction.principal.is_empty() && !direction.final_payment.is_empty() {
        return Err("ambiguous final principal");
    }
    let arrears = OrderedBundle::new(
        direction
            .term
            .iter()
            .filter_map(|item| {
                (item.value.arrears > 0).then_some(BundleItem {
                    resource: item.resource,
                    value: item.value.arrears,
                })
            })
            .collect(),
    )
    .ok_or("duplicate arrears resource")?;
    let principal = if direction.principal.is_empty() {
        OrderedBundle::new(
            direction
                .final_payment
                .iter()
                .map(|item| BundleItem {
                    resource: item.resource,
                    value: PrincipalPart {
                        millionths: u128::from(item.value) * 1_000_000,
                        rounded: false,
                    },
                })
                .collect(),
        )
        .ok_or("duplicate final resource")?
    } else {
        direction.principal.clone()
    };
    Ok((arrears, principal))
}

/// Collect one deceased payer's direction from its locks and write off the remainder without making a loan.
/// Returns the unpaid value; the caller releases remaining locks after all estate contracts are handled.
///
/// # Errors
/// Refuses inconsistent claims or failed asset operations without changing the estate host.
pub fn settle_estate_direction<H: CloseoutHost>(
    host: &mut H,
    payer: u64,
    receiver: u64,
    direction: &Direction,
) -> Result<u128, &'static str> {
    let (arrears, principal) = direction_claim(direction)?;
    let mut next = host.clone();
    let named = pay_named_closeout(&mut next, payer, receiver, &arrears, &principal)?;
    let paid = pay_substitutes(&mut next, payer, receiver, &named)?;
    let unpaid = paid
        .arrears_left
        .checked_add(paid.principal_left)
        .ok_or("contract value overflow")?;
    *host = next;
    Ok(unpaid)
}

/// Settle one direction atomically. Loan maturity uses the cheapest originally named unit as its renewal threshold.
///
/// # Errors
/// Refuses inconsistent direction data, failed transfers, or arithmetic overflow, without changing the host.
pub fn close_direction<H: CloseoutHost>(
    host: &mut H,
    payer: u64,
    receiver: u64,
    direction: &Direction,
    loan_maturity: bool,
) -> Result<ClosedDirection, &'static str> {
    close_direction_with_fief(
        host,
        payer,
        receiver,
        direction,
        loan_maturity,
        FiefClaim::Owed,
    )
}

/// Settle one direction atomically, asking for its fief as `fief` says.
/// Heads carried are part of the claim and of what was paid for it.
pub(super) fn close_direction_with_fief<H: CloseoutHost>(
    host: &mut H,
    payer: u64,
    receiver: u64,
    direction: &Direction,
    loan_maturity: bool,
    fief: FiefClaim,
) -> Result<ClosedDirection, &'static str> {
    use std::collections::BTreeSet;
    let (arrears, principal) = direction_claim(direction)?;
    let (principal, carried_value) = relieve_fief(host, payer, principal, fief)?;
    let mut next = host.clone();
    let mut named = pay_named_closeout(&mut next, payer, receiver, &arrears, &principal)?;
    named.due_value = named
        .due_value
        .checked_add(carried_value)
        .ok_or("contract value overflow")?;
    let paid = pay_substitutes(&mut next, payer, receiver, &named)?;
    let remainder = paid
        .arrears_left
        .checked_add(paid.principal_left)
        .ok_or("contract value overflow")?;
    let mut seen = BTreeSet::new();
    let resources: Vec<_> = named
        .arrears
        .iter()
        .map(|item| item.resource)
        .chain(named.principal.iter().map(|item| item.resource))
        .filter(|resource| seen.insert(*resource))
        .collect();
    let mut missing = Vec::new();
    let mut prices = Vec::new();
    let mut cheapest = None::<u128>;
    for &resource in &resources {
        let value = next.unit_value(payer, resource)?;
        if value == 0 || value % 1_000_000 != 0 {
            return Err("invalid contract price");
        }
        let price = u64::try_from(value / 1_000_000).map_err(|_| "contract price overflow")?;
        let arrear = u128::from(*named.arrears.get(resource).unwrap_or(&0)) * 1_000_000;
        let quantity = arrear
            .checked_add(
                named
                    .principal
                    .get(resource)
                    .map_or(0, |part| part.millionths),
            )
            .ok_or("contract quantity overflow")?;
        missing.push(quantity);
        prices.push(price);
        cheapest = Some(cheapest.map_or(value, |old| old.min(value)));
    }
    let outcome = resolve_debt(
        &missing,
        &prices,
        remainder,
        named.due_value,
        if loan_maturity { cheapest } else { None },
    )
    .ok_or("invalid close-out outcome")?;
    let paid_value = named
        .due_value
        .checked_sub(remainder)
        .and_then(|value| value.checked_add(paid.overpaid))
        .ok_or("contract value overflow")?;
    *host = next;
    Ok(ClosedDirection {
        paid_value,
        resources,
        outcome,
    })
}
