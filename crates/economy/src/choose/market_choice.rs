//! Which markets a clergy or noble trader looks at closely (CK-653).
//!
//! With more than eight markets in reach the trader takes the six reported to hold the most of the goods it wants, and two more that
//! rotate through the rest from one look to the next. A trader can miss a profitable trip. The choice reads only the places' reports,
//! so no market picture is built and no way is asked for at a place that is left out.

use super::{DataError, EconomyState, Rules, Want, missing_data, trade};
use crate::herd_draw;

/// The markets with the most of the wanted goods.
const FULLEST: usize = 6;
/// The most markets a restricted look works in full: the fullest and two in rotation.
const CLOSE_LOOKS: usize = FULLEST + 2;

/// The markets chosen, in the order of the economy, and the place the trader's rotation has reached.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct MarketChoice {
    pub(super) destinations: Vec<usize>,
    pub(super) rotation: u32,
}

/// Chooses the markets of an ordinary look, or nothing when the trader keeps the whole list: it is neither clergy nor noble, or no
/// more than eight markets are in reach. `destinations` are distinct place indices in the order of the economy.
///
/// # Errors
/// A place without a report of every good, or a total that overflows.
pub(super) fn choose_markets(
    rules: &Rules,
    state: &EconomyState,
    home: usize,
    pop: usize,
    wants: &[Want],
    destinations: &[usize],
) -> Result<Option<MarketChoice>, DataError> {
    let place = &state.places[home];
    if destinations.len() <= CLOSE_LOOKS
        || !matches!(place.pops[pop].kind.as_str(), "clergy" | "noble")
    {
        return Ok(None);
    }
    let fullest = fullest_markets(rules, state, wants, destinations)?;
    // The rest in the order of the economy, and the first of them after the place the last look ended on.
    let slot = trade::convert(pop);
    let last = place.trade.looks.get(&slot).and_then(|look| look.rotation);
    let mut rest = Vec::with_capacity(destinations.len() - FULLEST);
    let mut next = None;
    for &destination in destinations {
        if fullest.contains(&destination) {
            continue;
        }
        if next.is_none() && last.is_some_and(|last| destination > last as usize) {
            next = Some(rest.len());
        }
        rest.push(destination);
    }
    let first = match last {
        Some(_) => next.unwrap_or(0),
        None => first_position(state.waters.seed, &place.id, slot, rest.len()),
    };
    let rotating = [rest[first], rest[(first + 1) % rest.len()]];
    Ok(Some(MarketChoice {
        destinations: destinations
            .iter()
            .copied()
            .filter(|destination| fullest.contains(destination) || rotating.contains(destination))
            .collect(),
        rotation: trade::convert(rotating[1]),
    }))
}

/// Where in the rest a trader's rotation starts, by the play seed, its home and its slot.
fn first_position(seed: u64, home: &str, slot: u32, rest: usize) -> usize {
    let draw = herd_draw(seed, &[home, &slot.to_string(), "trade-eight-start"]);
    usize::try_from(draw % rest as u64).expect("a position in a list fits usize")
}

/// The six markets reported to hold the most units of the wanted goods together, ties to the earlier place. One pass keeps the best six
/// in order, so nothing is sorted.
fn fullest_markets(
    rules: &Rules,
    state: &EconomyState,
    wants: &[Want],
    destinations: &[usize],
) -> Result<[usize; FULLEST], DataError> {
    let mut best = [(0_u128, usize::MAX); FULLEST];
    let mut kept = 0;
    for &destination in destinations {
        let units = reported_units(rules, state, wants, destination)?;
        let mut at = kept;
        while at > 0 && best[at - 1].0 < units {
            at -= 1;
        }
        if at == FULLEST {
            continue;
        }
        kept = (kept + 1).min(FULLEST);
        best.copy_within(at..kept - 1, at + 1);
        best[at] = (units, destination);
    }
    Ok(best.map(|(_, destination)| destination))
}

/// The units of the wanted goods a place is reported to hold, each good once, whatever the trader's own need of it.
fn reported_units(
    rules: &Rules,
    state: &EconomyState,
    wants: &[Want],
    destination: usize,
) -> Result<u128, DataError> {
    let place = &state.places[destination];
    let refuse =
        |problem| missing_data(format!("places.{}.trade.market_report", place.id), problem);
    let report = place
        .trade
        .market_report
        .as_ref()
        .filter(|report| report.len() == rules.goods.len())
        .ok_or_else(|| refuse("is missing or does not have one amount for each good"))?;
    wants
        .iter()
        .try_fold(0_u128, |sum, want| {
            sum.checked_add(u128::from(report[want.good]))
        })
        .ok_or_else(|| refuse("total overflow"))
}
