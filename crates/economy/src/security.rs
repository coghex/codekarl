//! Pop security: protection, local strength, retinue and violence (CK-471).

use crate::contract_data::security::BestProtection;
pub use crate::contract_data::security::DEFAULT_PM;
pub use crate::contract_data::security::HOME_STRENGTH_PEOPLE;
pub use crate::contract_data::security::HOME_STRENGTH_PM;
pub use crate::contract_data::security::MAX_PM;
pub use crate::contract_data::security::MAX_VIOLENCE_POINTS;
pub use crate::contract_data::security::Modifier;
pub use crate::contract_data::security::ModifierSource;
pub use crate::contract_data::security::PlaceRecord;
pub use crate::contract_data::security::Snapshot;
pub use crate::contract_data::security::ViolenceRecord;
use crate::contract_data::security::build_snapshot;
use crate::contract_data::security::place_headcount;
pub use crate::contract_data::security::resolve_retinue;
pub use crate::contract_data::security::resolve_wanted;
pub use crate::contract_data::security::sample_new_pop;
pub use crate::contract_data::security::violence_modifier_pm;
use crate::{DataError, EconomyState, NearbyPlace, Rules, contracts::ContractBook, missing_data};
use std::collections::{BTreeMap, BTreeSet};

/// Strength bonus in per-mille from a protector's same-snapshot status:
/// `⌊10 × status / 100⌋` whole points × 10 = `⌊status_pm / 100⌋ × 10`.
#[must_use]
pub const fn protector_strength_pm(status_pm: u16) -> i32 {
    ((status_pm / 100) as i32) * 10
}

/// People and sampled status of every pop, for the choice of a protector.
fn protectors(state: &EconomyState) -> Option<BTreeMap<u64, (u64, Option<u16>)>> {
    state
        .places
        .iter()
        .flat_map(|place| &place.pops)
        .map(|pop| {
            let status_pm = pop
                .consumption
                .status
                .as_ref()
                .map(|sample| sample.status_pm);
            Some((
                pop.id,
                (pop.workers.checked_add(pop.dependents)?, status_pm),
            ))
        })
        .collect()
}

/// Whether `pop` would want a lord if contract `number` were not there (CK-708).
///
/// The two modifiers that name the contract leave the pop's saved sample, the best other protection in
/// `book` takes their place, and the sum is capped once. A sample that does not name the contract is
/// read as it stands, and a pop without a sample wants none. Nothing saved changes.
pub(crate) fn wants_lord_without(
    rules: &Rules,
    state: &EconomyState,
    book: &ContractBook,
    pop: &crate::PopState,
    number: u64,
) -> Option<bool> {
    let Some(saved) = pop.consumption.security.as_ref() else {
        return Some(false);
    };
    let (own, mut modifiers): (Vec<Modifier>, Vec<Modifier>) =
        saved.modifiers.iter().cloned().partition(|modifier| {
            matches!(
                modifier.source,
                ModifierSource::Protection { contract, .. }
                    | ModifierSource::ProtectorStrength { contract, .. } if contract == number
            )
        });
    if own.is_empty() {
        return Some(saved.security_pm < saved.wanted_pm);
    }
    let best = best_protections(rules, book, &BTreeSet::from([number]), &protectors(state)?);
    if let Some(other) = best.get(&pop.id) {
        modifiers.extend(other.modifiers());
    }
    let without = Snapshot::from_modifiers(saved.wanted_pm, modifiers);
    Some(without.security_pm < without.wanted_pm)
}

fn best_protections(
    rules: &Rules,
    book: &ContractBook,
    pending_ends: &BTreeSet<u64>,
    pop_info: &BTreeMap<u64, (u64, Option<u16>)>,
) -> BTreeMap<u64, BestProtection> {
    let protecting_kinds: BTreeMap<&str, (usize, u16)> = rules
        .contract_kinds
        .iter()
        .filter_map(|kind| {
            kind.protected_side_index()
                .map(|pair| (kind.id.as_str(), pair))
        })
        .collect();

    let mut best = BTreeMap::<u64, BestProtection>::new();
    for (&number, record) in &book.records {
        if pending_ends.contains(&number)
            || book.estates.contains_key(&record.parties[0])
            || book.estates.contains_key(&record.parties[1])
        {
            continue;
        }
        let Some(&(protected_idx, amount_pm)) = protecting_kinds.get(record.kind.as_str()) else {
            continue;
        };
        let client_id = record.parties[protected_idx];
        let protector_id = record.parties[1 - protected_idx];
        let Some(&(protector_people, protector_status_pm)) = pop_info.get(&protector_id) else {
            continue;
        };
        if protector_people == 0 {
            continue;
        }
        let protection_pm = i32::from(amount_pm);
        let strength =
            protector_status_pm.map(|status_pm| (status_pm, protector_strength_pm(status_pm)));
        let total_pm = protection_pm + strength.map_or(0, |(_, bonus)| bonus);
        // Records iterate in ascending creation number order, so strict `>` keeps the older contract on ties.
        if best
            .get(&client_id)
            .is_none_or(|existing| total_pm > existing.total_pm)
        {
            best.insert(
                client_id,
                BestProtection {
                    contract: number,
                    kind: record.kind.clone(),
                    protector: protector_id,
                    protection_pm,
                    strength,
                    total_pm,
                },
            );
        }
    }
    best
}

/// Sample security for every pop across the world in the monthly or opening snapshot,
/// reading protector status from the same snapshot and excluding contracts pending a forced end.
///
/// # Errors
/// Rejects missing contract range data, population overflow, or invalid security rules.
pub fn sample_world(
    rules: &Rules,
    state: &mut EconomyState,
    date: (u16, u8),
    nearby: &BTreeMap<String, Vec<NearbyPlace>>,
) -> Result<(), DataError> {
    let fail = |entry: String, problem: &str| missing_data(entry, problem);
    let pending_ends: BTreeSet<u64> =
        crate::contracts::pending_forced_ends(&state.contracts, &rules.contract_kinds, nearby)
            .map_err(|problem| fail("contracts.security".into(), problem))?
            .into_iter()
            .map(|(number, _)| number)
            .collect();

    let mut place_people = Vec::with_capacity(state.places.len());
    for place in &state.places {
        place_people.push(place_headcount(place).ok_or_else(|| {
            fail(
                format!("places.{}.security", place.id),
                "population overflow",
            )
        })?);
    }
    let pop_info =
        protectors(state).ok_or_else(|| fail("places.security".into(), "population overflow"))?;
    let best = best_protections(rules, &state.contracts, &pending_ends, &pop_info);

    for (place, people) in state.places.iter_mut().zip(place_people) {
        place.security.violence.prepare_month(date.0, date.1);
        place.security.snapshot_people = Some(people);
        let homicides = place.security.violence.completed_total().ok_or_else(|| {
            fail(
                format!("places.{}.security.violence", place.id),
                "homicide count overflow",
            )
        })?;
        let place_id = place.id.clone();
        for pop in &mut place.pops {
            let snapshot = build_snapshot(rules, pop, people, homicides, best.get(&pop.id))
                .ok_or_else(|| {
                    fail(
                        format!("places.{place_id}.security"),
                        "invalid security rules for pop",
                    )
                })?;
            pop.consumption.security_pm = snapshot.security_pm;
            pop.consumption.security = Some(snapshot);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
