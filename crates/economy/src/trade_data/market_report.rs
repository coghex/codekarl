//! What each place holds, as traders hear of it until the next noon closes (CK-653).
//!
//! The report only ranks markets for a trader that cannot look closely at all of them. The live market still decides what a trip can
//! buy, so a report may be stale after a meal, an arrival or an earlier trade.

use crate::{
    DataError, EconomyState, PlaceState, Rules, live_species, missing_data, total_herds,
    total_stored_goods,
};

/// Replaces every place's report from its stored goods, `stored` in the order of the places: the units of each good, and for a live
/// animal good the heads in the place's building herds instead. No report changes on an error.
///
/// # Errors
/// Rejects dimensions that do not match the rules and a herd total that overflows.
pub fn refresh_market_reports(
    rules: &Rules,
    places: &mut [PlaceState],
    stored: &[&[u64]],
) -> Result<(), DataError> {
    let species = live_species(rules);
    if stored.len() != places.len() || stored.iter().any(|row| row.len() != species.len()) {
        return Err(missing_data(
            "trade.market_report".into(),
            "stored goods do not match the places and goods",
        ));
    }
    let herds = places
        .iter()
        .map(|place| total_herds(place, rules.herd_species.len()))
        .collect::<Result<Vec<_>, _>>()?;
    for ((place, stored), herds) in places.iter_mut().zip(stored).zip(&herds) {
        let report = place.trade.market_report.get_or_insert_default();
        report.clear();
        report.extend(
            stored
                .iter()
                .zip(&species)
                .map(|(units, species)| species.map_or(*units, |species| herds[species])),
        );
    }
    Ok(())
}

/// Writes every place's first report from what it holds now.
///
/// # Errors
/// Rejects malformed stock or herd dimensions and totals that overflow.
pub fn open_market_reports(rules: &Rules, places: &mut [PlaceState]) -> Result<(), DataError> {
    let stored = places
        .iter()
        .map(|place| total_stored_goods(rules, place))
        .collect::<Result<Vec<_>, _>>()?;
    let rows: Vec<&[u64]> = stored.iter().map(Vec::as_slice).collect();
    refresh_market_reports(rules, places, &rows)
}

/// Checks the saved reports' dimensions. They are history, so their amounts are not compared with what the places hold now. A state
/// that has not opened its first ordinary day has none.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn validate_market_reports(rules: &Rules, state: &EconomyState) -> Result<(), DataError> {
    let required = state.supper.opened_at.is_some()
        || state
            .places
            .iter()
            .any(|place| place.trade.market_report.is_some());
    for place in &state.places {
        let valid = match &place.trade.market_report {
            Some(report) => report.len() == rules.goods.len(),
            None => !required,
        };
        if !valid {
            return Err(missing_data(
                format!("places.{}.trade.market_report", place.id),
                "is missing or does not have one amount for each good",
            ));
        }
    }
    Ok(())
}
