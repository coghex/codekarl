//! Estate reconciliation, matching, settlement, and other contract book operations.

use super::{Contract, ContractBook, ContractKind, Date, InitialPaymentHost, NewLimit, Offer};
pub(crate) use crate::ledger_ops::reconcile_good_locks;

/// Bring the animals held in a building into line with a month's births and deaths of its herd, and give how many are still held.
///
/// # Errors
/// Returns an error if the held animals do not fit the herd.
pub fn reconcile_herd_step(
    contracts: &mut ContractBook,
    place: &str,
    building: u32,
    species: u32,
    starting: u64,
    step: &crate::herd::ResultStep,
) -> Result<u64, &'static str> {
    let after_natural = starting
        .checked_sub(step.natural_deaths)
        .ok_or("natural death overflow")?;
    if after_natural
        .checked_add(step.births)
        .and_then(|heads| heads.checked_sub(step.cap_deaths))
        != Some(step.heads)
    {
        return Err("herd step inconsistent");
    }
    if contracts.estates.is_empty() && contracts.estate_order.is_empty() {
        return Ok(0);
    }
    let mut next = contracts.clone();
    next.reconcile_herd_locks(place, building, species, after_natural)?;
    let held = next.reconcile_herd_locks(place, building, species, step.heads)?;
    *contracts = next;
    Ok(held)
}

/// Resolve saved movement and merge checks into the contract sides to end.
/// `nearby` must cover every authored contract range; an absent other place is outside that range.
///
/// # Errors
/// Rejects a missing kind or neighbour row; this does not clear the saved checks.
pub(crate) fn pending_forced_ends(
    contracts: &ContractBook,
    kinds: &[ContractKind],
    nearby: &std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
) -> Result<Vec<(u64, u8)>, &'static str> {
    let mut ends = std::collections::BTreeMap::new();
    for check in &contracts.range_checks {
        let Some(record) = contracts.records.get(&check.number) else {
            continue;
        };
        if record
            .parties
            .iter()
            .any(|pop| contracts.estates.contains_key(pop))
        {
            continue;
        }
        let kind = kinds
            .iter()
            .find(|kind| kind.id == record.kind)
            .ok_or("contract kind missing")?;
        let Some(range) = kind.range_m else { continue };
        let in_range = if check.destination == check.counterparty {
            true
        } else {
            nearby
                .get(&check.destination)
                .ok_or("contract neighbour row missing")?
                .iter()
                .any(|place| place.id == check.counterparty && u64::from(place.distance_m) <= range)
        };
        if !in_range {
            ends.entry(check.number).or_insert(check.side);
        }
    }
    let mut remaining = contracts.clone();
    remaining.records.retain(|_, record| {
        !record
            .parties
            .iter()
            .any(|pop| contracts.estates.contains_key(pop))
    });
    for number in ends.keys() {
        remaining.records.remove(number);
    }
    for &pop in &contracts.merged_pops {
        for (number, side) in remaining
            .merge_limit_ends(pop, kinds)
            .ok_or("contract kind missing")?
        {
            ends.entry(number).or_insert(side);
            remaining.records.remove(&number);
        }
    }
    Ok(ends.into_iter().collect())
}

/// Commit all initial transfers and one record together, or leave the book and assets unchanged.
/// `minimum_credit` is omitted for forced contracts; ordinary offers check the seeking party.
///
/// # Errors
/// Refuses invalid parties, missing credit or failed asset operations without committing a partial match.
pub(crate) fn commit_initial<H: InitialPaymentHost>(
    contracts: &mut ContractBook,
    host: &mut H,
    contract: Contract,
    seeker: u64,
    minimum_credit: Option<u16>,
) -> Result<Option<u64>, &'static str> {
    if !contract.parties.contains(&seeker)
        || contract.parties[0] == contract.parties[1]
        || contract.kind.is_empty()
    {
        return Err("invalid contract parties");
    }
    if let Some(minimum) = minimum_credit {
        if minimum > 1000 {
            return Err("invalid contract minimum credit");
        }
        if contracts
            .credit
            .get(&seeker)
            .ok_or("seeker credit missing")?
            .value()
            < minimum
        {
            return Ok(None);
        }
    }
    let mut next_assets = host.clone();
    for direction in &contract.directions {
        let side = usize::from(direction.payer);
        if side > 1 {
            return Err("invalid contract side");
        }
        let payer = contract.parties[side];
        let receiver = contract.parties[1 - side];
        for item in direction.initial.iter() {
            if !next_assets.can_receive(receiver, item.resource, item.value)? {
                return Ok(None);
            }
            if next_assets.transfer(payer, receiver, item.resource, item.value)? != item.value {
                return Ok(None);
            }
        }
    }
    let mut next_book = contracts.clone();
    let number = next_book
        .insert(contract)
        .ok_or("contract creation failed")?;
    *contracts = next_book;
    *host = next_assets;
    Ok(Some(number))
}

/// Consider offers nearest first, committing the first fully payable and receivable match.
/// Limits count active records of this kind; `None` means no active-record limit.
///
/// # Errors
/// Refuses inconsistent terms or asset operations without a partial initial payment.
#[expect(
    clippy::too_many_arguments,
    reason = "Matching uses the kind's range, limits and acceptance threshold together."
)]
pub(crate) fn match_offers<H: InitialPaymentHost>(
    contracts: &mut ContractBook,
    host: &mut H,
    seeker: u64,
    kind: &str,
    max_distance_m: u64,
    seeker_limit: Option<usize>,
    offerer_limit: Option<usize>,
    minimum_credit: u16,
    today: Date,
    seeker_new_limit: Option<&NewLimit>,
    offerer_new_limit: Option<&NewLimit>,
    offers: &[Offer],
) -> Result<Option<u64>, &'static str> {
    let count = |book: &ContractBook, pop, side: u8| {
        book.records
            .values()
            .filter(|record| record.kind == kind && record.parties[usize::from(side)] == pop)
            .count()
    };
    let mut ordered: Vec<_> = offers.iter().collect();
    ordered.sort_by_key(|offer| (offer.distance_m, offer.order));
    for offer in ordered {
        if offer.distance_m > max_distance_m
            || offer.offerer == seeker
            || !offer.offerer_accepts
            || !offer.seeker_accepts
        {
            continue;
        }
        if offer.contract.kind != kind
            || !offer.contract.parties.contains(&seeker)
            || !offer.contract.parties.contains(&offer.offerer)
        {
            return Err("offer parties or kind differ");
        }
        let seeker_side = u8::try_from(
            offer
                .contract
                .parties
                .iter()
                .position(|&pop| pop == seeker)
                .ok_or("seeker missing")?,
        )
        .map_err(|_| "invalid side")?;
        let offerer_side = 1 - seeker_side;
        if seeker_limit.is_some_and(|limit| count(contracts, seeker, seeker_side) >= limit)
            || offerer_limit
                .is_some_and(|limit| count(contracts, offer.offerer, offerer_side) >= limit)
        {
            continue;
        }
        if let Some(limit) = seeker_new_limit
            && contracts
                .matched_count(seeker, &limit.group, limit.window, today)
                .ok_or("invalid seeker match counter")?
                >= limit.count
        {
            continue;
        }
        if let Some(limit) = offerer_new_limit
            && contracts
                .matched_count(offer.offerer, &limit.group, limit.window, today)
                .ok_or("invalid offerer match counter")?
                >= limit.count
        {
            continue;
        }
        let mut book = contracts.clone();
        let mut assets = host.clone();
        if let Some(number) = commit_initial(
            &mut book,
            &mut assets,
            offer.contract.clone(),
            seeker,
            Some(minimum_credit),
        )? {
            if let Some(limit) = seeker_new_limit {
                book.note_match(seeker, limit, today)
                    .ok_or("invalid seeker match counter")?;
            }
            if let Some(limit) = offerer_new_limit {
                book.note_match(offer.offerer, limit, today)
                    .ok_or("invalid offerer match counter")?;
            }
            *contracts = book;
            *host = assets;
            return Ok(Some(number));
        }
    }
    Ok(None)
}
