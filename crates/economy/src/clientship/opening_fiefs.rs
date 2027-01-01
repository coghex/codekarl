//! The opening's clientships: the cattle a peasant household keeps beside a lord are its fief (CK-708).

use super::{
    BTreeMap, ContractKind, DataError, Date, EconomyState, GameTime, PlaceAssetStage, PlaceState,
    Rules, build_clientship_contract, fief_heads, fief_species, kind_matches_culture,
    may_be_client, may_be_lord, missing_data, replay_opening_history,
};
use crate::contracts::{Contract, whole_share};

/// The longest an opening clientship has run: with a term of 84 months, its last month is still to come.
const MOST_MONTHS_RUN: u64 = 83;

/// Heads of the kind's animal that the pop owns, whole in each herd, up to the kind's size for its people.
pub(super) fn kept_fief(
    rules: &Rules,
    place: &PlaceState,
    ownership: &PlaceAssetStage,
    pop: usize,
    kind: &ContractKind,
) -> Option<u64> {
    let species = fief_species(rules, kind)?;
    let owner = place.pops.get(pop)?;
    let size = fief_heads(kind, owner.workers.checked_add(owner.dependents)?)?;
    let mut kept = 0_u64;
    for (index, building) in place.buildings.iter().enumerate() {
        if building.storehouse_accounts.is_some() || species >= building.herds.len() {
            continue;
        }
        let (share, total) = ownership.share_ratio(index, pop)?;
        if share > 0 {
            kept = kept.checked_add(whole_share(building.herds[species], share, total)?)?;
        }
    }
    Some(kept.min(size))
}

/// The first of a month from 1 to 83 months before the start's, drawn by the seed, the place and the pop.
/// Where the calendar begins later than that it is drawn from the months there are, and with none it is
/// the first of the start's month.
fn made_date(seed: u64, place: &str, pop: u64, start: Date) -> Option<Date> {
    let first = Date {
        year: 1,
        month: 1,
        day: 1,
        hour: 0,
    };
    GameTime::from_date(first).ok()?;
    let month = |date: Date| u64::from(date.year) * 12 + u64::from(date.month) - 1;
    let most = month(start).checked_sub(month(first))?.min(MOST_MONTHS_RUN);
    let back = if most == 0 {
        0
    } else {
        let name = format!("clientship.opening.{}:{place}.{pop}", place.len());
        ck_sim::Stream::new(seed, name, GameTime::from_hours(0))
            .range(1, most)
            .ok()?
    };
    let made = month(start) - back;
    Some(Date {
        year: u16::try_from(made / 12).ok()?,
        month: u8::try_from(made % 12 + 1).ok()?,
        day: 1,
        hour: 12,
    })
}

/// Record a clientship for every peasant household that keeps cattle at a place with a lord, except the
/// households in `named`. The lord is the first noble or clergy pop, the grade the lightest kind the
/// household's culture and credit allow. Nothing moves.
///
/// # Errors
/// Refuses invalid ownership, credit, dates or prices, naming the place and the pop.
pub(super) fn record_kept_fiefs(
    rules: &Rules,
    state: &mut EconomyState,
    start: Date,
    named: &BTreeMap<u64, String>,
) -> Result<(), DataError> {
    let mut kinds: Vec<&ContractKind> = rules
        .contract_kinds
        .iter()
        .filter(|kind| kind.seeking_rule == "clientship")
        .collect();
    kinds.sort_by_key(|kind| {
        (
            kind.protection.as_ref().map_or(0, |given| given.amount_pm),
            kind.id.as_str(),
        )
    });
    if kinds.is_empty() {
        return Ok(());
    }
    let mut found: Vec<(String, Contract)> = Vec::new();
    for place in &state.places {
        let Some(lord) = place.pops.iter().find(|pop| may_be_lord(pop)) else {
            continue;
        };
        let mut ownership = None;
        for (slot, pop) in place.pops.iter().enumerate() {
            if !may_be_client(pop) || named.contains_key(&pop.id) {
                continue;
            }
            let label = format!("places.{}.pops.{}.clientship", place.id, pop.id);
            let fail = |problem: &str| missing_data(label.clone(), problem);
            let credit = state
                .contracts
                .credit
                .get(&pop.id)
                .ok_or_else(|| fail("opening credit is missing"))?
                .value();
            let Some(kind) = kinds.iter().copied().find(|kind| {
                kind_matches_culture(rules, &pop.culture, kind)
                    && i64::from(credit) >= kind.minimum_credit_pm
            }) else {
                continue;
            };
            if ownership.is_none() {
                ownership = Some(
                    PlaceAssetStage::snapshot(place)
                        .ok_or_else(|| fail("invalid ownership of the herds"))?,
                );
            }
            let heads = ownership
                .as_ref()
                .and_then(|ownership| kept_fief(rules, place, ownership, slot, kind))
                .ok_or_else(|| fail("invalid clientship fief size"))?;
            if heads == 0 {
                continue;
            }
            let made = made_date(state.waters.seed, &place.id, pop.id, start)
                .ok_or_else(|| fail("invalid opening date"))?;
            let mut contract = build_clientship_contract(
                rules,
                place,
                kind,
                [lord.id, pop.id],
                // What they were like when they were given is not known.
                &[crate::animal_lots::AnimalLot::counted(heads)],
                made,
                false,
            )
            .ok_or_else(|| fail("cannot price clientship render bundle at opening"))?;
            replay_opening_history(rules, place, &mut contract, start).map_err(fail)?;
            found.push((label, contract));
        }
    }
    for (label, contract) in found {
        state
            .contracts
            .insert(contract)
            .ok_or_else(|| missing_data(label, "failed to insert opening contract"))?;
    }
    Ok(())
}
