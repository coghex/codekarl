//! Day-scoped inputs carried from the noon transaction to supper.

use crate::BTreeMap;
use crate::Canonical;
use crate::CanonicalError;
use crate::DataError;
use crate::EconomyState;
use crate::Reader;
use crate::Rules;
use crate::contracts;
use crate::daily_ledger;
use crate::missing_data;
use crate::state_records::evening::EveningWork;
use crate::total_stored_goods;

/// Saved status of the completed and pending evening meal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SupperState {
    /// The hour of the first noon that left a supper.
    pub opened_at: Option<u64>,
    /// The hour of the last supper that was eaten.
    pub last_completed: Option<u64>,
    /// The supper that is still to be eaten.
    pub pending: Option<PendingSupper>,
}

/// The suppers that a noon left to be eaten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingSupper {
    /// The hour of that noon.
    pub noon: u64,
    /// What each place had, by its id.
    pub places: BTreeMap<String, SupperPlace>,
}

/// What a place had at noon, for its supper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SupperPlace {
    /// The opening prices of the day.
    pub prices: Vec<u64>,
    /// What each home may still open by good, by the id of the home.
    pub allowances: BTreeMap<u64, Vec<u64>>,
    /// What the contracts of the day left the homes to take.
    pub stage: Option<contracts::StageAllowances>,
    /// The goods of the place when noon was over.
    pub noon_close: Vec<u64>,
    /// The opened kcal of the homes when noon was over, by good.
    pub noon_pantry: Vec<u128>,
    /// Opened kcal that came home with people since noon.
    pub pantry_returned: Vec<u128>,
    /// Opened kcal that left with people who moved to another place.
    pub pantry_left: Vec<u128>,
    /// Goods that came in since noon, by why.
    pub entered: BTreeMap<String, Vec<u64>>,
    /// Goods that left since noon, by why.
    pub left: BTreeMap<String, Vec<u64>>,
    /// The work that noon left for the keeping recipes (CK-792).
    pub keeping: Vec<EveningWork>,
}

/// Sets the clocks of supper, and a noon still waiting for its supper, without running a noon step. It is for tests of the daily
/// transaction: no place has anything in the pending supper.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn seed_supper_state(
    state: &mut EconomyState,
    opened_at: Option<u64>,
    last_completed: Option<u64>,
    pending_noon: Option<u64>,
) {
    state.supper.opened_at = opened_at;
    state.supper.last_completed = last_completed;
    if let Some(noon) = pending_noon {
        state.supper.pending = Some(PendingSupper {
            noon,
            places: BTreeMap::new(),
        });
    }
}

/// Whether a noon waits for its supper.
#[cfg(any(test, feature = "test-fixtures"))]
#[must_use]
pub fn has_pending_supper(state: &EconomyState) -> bool {
    state.supper.pending.is_some()
}

/// Drops the noon that waits for its supper.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn clear_pending_supper(state: &mut EconomyState) {
    state.supper.pending = None;
}

/// The hour of the last completed supper.
#[cfg(any(test, feature = "test-fixtures"))]
#[must_use]
pub fn supper_last_completed(state: &EconomyState) -> Option<u64> {
    state.supper.last_completed
}

/// Sets the hour of the last completed supper.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn set_supper_last_completed(state: &mut EconomyState, value: Option<u64>) {
    state.supper.last_completed = value;
}

/// Returns mutable access to pending evening keeping rows for `place_id`.
///
/// # Panics
/// Panics if no supper is pending or `place_id` is absent.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn supper_pending_keeping<'a>(
    state: &'a mut EconomyState,
    place_id: &str,
) -> &'a mut Vec<EveningWork> {
    let pending = state.supper.pending.as_mut().expect("pending supper");
    &mut pending
        .places
        .get_mut(place_id)
        .expect("pending place")
        .keeping
}

/// Returns the saved pending-supper prices in `state.places` order.
///
/// # Panics
/// Panics if no supper is pending or a place is missing from the snapshot.
#[cfg(any(test, feature = "test-fixtures"))]
#[must_use]
pub fn supper_pending_prices(state: &EconomyState) -> Vec<Vec<u64>> {
    let saved = &state
        .supper
        .pending
        .as_ref()
        .expect("pending supper")
        .places;
    state
        .places
        .iter()
        .map(|place| saved[&place.id].prices.clone())
        .collect()
}

impl SupperPlace {
    /// What the hours since noon moved, up to a place's stock now; nothing where that does not reconcile.
    #[must_use]
    pub fn interval(&self, closing: Vec<u64>) -> Option<daily_ledger::Segment> {
        let segment = daily_ledger::Segment {
            phase: daily_ledger::Phase::Intervening,
            opening: self.noon_close.clone(),
            entered: self.entered.clone(),
            left: self.left.clone(),
            closing,
        };
        segment.reconciles().then_some(segment)
    }
}

/// What the last completed supper recorded for one household, worked out from saved state alone (CK-641).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MealRecord {
    /// The last completed supper fed this household at home, so its figures exist.
    Recorded,
    /// No supper has happened in the campaign yet.
    Opening,
    /// The last supper recorded nothing, and nobody is at home to feed now.
    NobodyHome,
    /// The last supper recorded nothing, and people are at home now: they came back, or the household was formed
    /// since. The save does not tell these two apart.
    NotRecorded,
}

impl MealRecord {
    /// Classifies a household from the hour of the last completed supper, the burn that supper recorded for it, and what
    /// it burns at home now (`None` when that cannot be worked out).
    ///
    /// Every supper rewrites or clears the recorded burn of every household, so a burn above zero is always the last
    /// supper's.
    #[must_use]
    pub fn classify(
        last_supper: Option<u64>,
        last_food_burn: u64,
        home_burn: impl FnOnce() -> Option<u64>,
    ) -> Self {
        if last_food_burn > 0 {
            Self::Recorded
        } else if last_supper.is_none() {
            Self::Opening
        } else if home_burn() == Some(0) {
            Self::NobodyHome
        } else {
            Self::NotRecorded
        }
    }
}

impl EconomyState {
    /// Tells every place the hour of the last completed supper, for its homes' food plans (CK-894).
    pub fn tell_supper(&mut self) {
        for place in &mut self.places {
            place.food_day.supper = self.supper.last_completed;
        }
    }

    /// The hour of the last completed supper, or `None` before the campaign's first.
    #[must_use]
    pub fn last_supper(&self) -> Option<u64> {
        self.supper.last_completed
    }

    /// Whether the campaign's first noon has run. The opening hour is set when the campaign opens, so it is not evidence.
    #[must_use]
    pub fn first_noon_done(&self) -> bool {
        self.supper.last_completed.is_some() || self.supper.pending.is_some()
    }
}

impl Canonical for SupperState {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.opened_at.encode(out)?;
        self.last_completed.encode(out)?;
        self.pending.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            opened_at: Option::decode(input)?,
            last_completed: Option::decode(input)?,
            pending: Option::decode(input)?,
        })
    }
}

impl Canonical for PendingSupper {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.noon.encode(out)?;
        self.places.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            noon: u64::decode(input)?,
            places: BTreeMap::decode(input)?,
        })
    }
}

impl Canonical for SupperPlace {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.prices.encode(out)?;
        self.allowances.encode(out)?;
        self.stage.encode(out)?;
        self.noon_close.encode(out)?;
        self.noon_pantry.encode(out)?;
        self.pantry_returned.encode(out)?;
        self.pantry_left.encode(out)?;
        self.entered.encode(out)?;
        self.left.encode(out)?;
        self.keeping.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            prices: Vec::decode(input)?,
            allowances: BTreeMap::decode(input)?,
            stage: Option::decode(input)?,
            noon_close: Vec::decode(input)?,
            noon_pantry: Vec::decode(input)?,
            pantry_returned: Vec::decode(input)?,
            pantry_left: Vec::decode(input)?,
            entered: BTreeMap::decode(input)?,
            left: BTreeMap::decode(input)?,
            keeping: Vec::decode(input)?,
        })
    }
}

impl SupperState {
    /// Takes what noon's recipes left for the keeping recipes, by place in the economy's order.
    ///
    /// # Errors
    /// Returns an error if the supper does not await these places.
    pub fn hand_evening(
        &mut self,
        places: &[super::PlaceState],
        rows: Vec<Vec<EveningWork>>,
    ) -> Result<(), DataError> {
        let pending = self.pending.as_mut().ok_or_else(fail)?;
        if rows.len() != places.len() {
            return Err(fail());
        }
        for (place, rows) in places.iter().zip(rows) {
            pending.places.get_mut(&place.id).ok_or_else(fail)?.keeping = rows;
        }
        Ok(())
    }

    /// Records opened food that came home with travellers.
    ///
    /// # Errors
    /// Returns an error for an unknown place or if a total overflows.
    pub fn returning_pantry(&mut self, place: &str, kcal: &[u64]) -> Result<(), DataError> {
        self.pantry_flow(place, kcal, |row| &mut row.pantry_returned)
    }

    /// Records opened food that left the place with its people.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    pub fn leaving_pantry(&mut self, place: &str, kcal: &[u64]) -> Result<(), DataError> {
        self.pantry_flow(place, kcal, |row| &mut row.pantry_left)
    }

    fn pantry_flow(
        &mut self,
        place: &str,
        kcal: &[u64],
        flow: fn(&mut SupperPlace) -> &mut Vec<u128>,
    ) -> Result<(), DataError> {
        let Some(pending) = self.pending.as_mut() else {
            return Ok(());
        };
        if kcal.is_empty() {
            return Ok(());
        }
        let totals = flow(pending.places.get_mut(place).ok_or_else(fail)?);
        if kcal.len() != totals.len() {
            return Err(fail());
        }
        for (total, amount) in totals.iter_mut().zip(kcal) {
            *total = total.checked_add(u128::from(*amount)).ok_or_else(fail)?;
        }
        Ok(())
    }

    /// Records goods that entered or left a place between noon and supper, and why.
    ///
    /// # Errors
    /// Returns an error for an unknown place or reason, or if a total overflows.
    pub fn interval_flow(
        &mut self,
        place: &str,
        reason: &str,
        amounts: &[u64],
        entering: bool,
    ) -> Result<(), DataError> {
        let Some(pending) = self.pending.as_mut() else {
            return Ok(());
        };
        let row = pending.places.get_mut(place).ok_or_else(fail)?;
        if !known_flow(reason, entering) || amounts.len() != row.prices.len() {
            return Err(fail());
        }
        if !amounts.iter().any(|amount| *amount != 0) {
            return Ok(());
        }
        let table = if entering {
            &mut row.entered
        } else {
            &mut row.left
        };
        let total = table
            .entry(reason.to_owned())
            .or_insert_with(|| vec![0; amounts.len()]);
        for (total, amount) in total.iter_mut().zip(amounts) {
            *total = total.checked_add(*amount).ok_or_else(fail)?;
        }
        Ok(())
    }
}

/// The opened food of all homes of a place by good, in kcal.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn household_pantries(
    rules: &Rules,
    place: &super::PlaceState,
) -> Result<Vec<u128>, DataError> {
    let mut total = vec![0_u128; rules.goods.len()];
    for pop in &place.pops {
        let pantry = &pop.consumption.pantry_kcal;
        if pantry.is_empty() {
            continue;
        }
        if pantry.len() != total.len() {
            return Err(fail());
        }
        for (sum, amount) in total.iter_mut().zip(pantry) {
            *sum = sum.checked_add(u128::from(*amount)).ok_or_else(fail)?;
        }
    }
    Ok(total)
}

/// What became of the opened food between noon and supper.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn pantry_interval(
    rules: &Rules,
    place: &super::PlaceState,
    saved: &SupperPlace,
) -> Result<super::PantryInterval, DataError> {
    let closing_kcal = household_pantries(rules, place)?;
    if saved.noon_pantry.len() != closing_kcal.len()
        || saved.pantry_returned.len() != closing_kcal.len()
        || saved.pantry_left.len() != closing_kcal.len()
        || (0..closing_kcal.len()).any(|good| {
            let entered = saved.noon_pantry[good].checked_add(saved.pantry_returned[good]);
            entered.is_none() || entered != closing_kcal[good].checked_add(saved.pantry_left[good])
        })
    {
        return Err(fail());
    }
    Ok(super::PantryInterval {
        opening_kcal: saved.noon_pantry.clone(),
        returned_kcal: saved.pantry_returned.clone(),
        closing_kcal,
    })
}

fn known_flow(reason: &str, entering: bool) -> bool {
    matches!(
        (entering, reason),
        (
            true,
            "expedition supplies and cargo returned"
                | "given-up job goods returned"
                | "goods brought from another place"
                | "made from meals"
        ) | (
            false,
            "new job goods collected"
                | "return overflow lost"
                | "goods taken to another place"
                | "moved goods lost"
        )
    )
}

/// The error of a stock that does not follow from noon.
#[must_use]
pub fn fail() -> DataError {
    missing_data(
        "supper.interval".into(),
        "invalid noon-to-supper stock movement",
    )
}

/// Set the original starting clock, including an opening that starts between noon and supper.
/// Holdings are only counted here, for each place's first market report (CK-653) and the interval to supper; no stock is used.
/// # Errors
/// Rejects invalid place ownership or opening clock.
pub fn initialize_supper(
    rules: &Rules,
    state: &mut EconomyState,
    now: u64,
) -> Result<(), DataError> {
    if state.supper.opened_at.is_some() {
        return Err(fail());
    }
    let mut pending = None;
    if (13..=18).contains(&(now % 24)) {
        let mut places = BTreeMap::new();
        for place in &state.places {
            let (_, allowances) = super::daily_ownership(&mut place.clone(), rules.goods.len())?;
            let allowances = place
                .pops
                .iter()
                .zip(allowances)
                .filter(|(_, row)| row.iter().any(|&amount| amount > 0))
                .map(|(pop, row)| (pop.id, row))
                .collect();
            let row = SupperPlace {
                prices: place.prices_milli.clone(),
                allowances,
                stage: None,
                noon_close: total_stored_goods(rules, place)?,
                noon_pantry: household_pantries(rules, place)?,
                pantry_returned: vec![0; rules.goods.len()],
                pantry_left: vec![0; rules.goods.len()],
                entered: BTreeMap::new(),
                left: BTreeMap::new(),
                keeping: Vec::new(),
            };
            places.insert(place.id.clone(), row);
        }
        pending = Some(PendingSupper {
            noon: now - now % 24 + 12,
            places,
        });
    }
    if let Some(pending) = &pending {
        let closing = state
            .places
            .iter()
            .map(|place| Some(pending.places.get(&place.id)?.noon_close.as_slice()))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(fail)?;
        super::trade_data::refresh_market_reports(rules, &mut state.places, &closing)?;
    } else {
        super::trade_data::open_market_reports(rules, &mut state.places)?;
    }
    state.supper = SupperState {
        opened_at: Some(now),
        last_completed: None,
        pending,
    };
    Ok(())
}

/// Validate saved meal timing, place dimensions and remaining rights before load.
/// # Errors
/// Rejects a missing or inconsistent supper boundary or invalid saved opening inputs.
pub fn validate_supper_state_at(
    rules: &Rules,
    state: &EconomyState,
    now: u64,
) -> Result<(), DataError> {
    let supper = &state.supper;
    let Some(opened) = supper.opened_at else {
        return Err(fail());
    };
    if opened > now
        || supper.last_completed
            != crate::food_expedition::last_supper_before(now).filter(|hour| *hour >= opened)
    {
        return Err(fail());
    }
    let expects_pending = (13..=18).contains(&(now % 24)) && now >= opened;
    if expects_pending != supper.pending.is_some() {
        return Err(fail());
    }
    if let Some(pending) = &supper.pending {
        if pending.noon != now - now % 24 + 12 || pending.places.len() != state.places.len() {
            return Err(fail());
        }
        for place in &state.places {
            let row = pending.places.get(&place.id).ok_or_else(fail)?;
            if row.prices.len() != rules.goods.len()
                || row.noon_close.len() != rules.goods.len()
                || row.allowances.iter().any(|(id, row)| {
                    row.len() != rules.goods.len() || !place.pops.iter().any(|pop| pop.id == *id)
                })
                || row.entered.keys().any(|reason| !known_flow(reason, true))
                || row.left.keys().any(|reason| !known_flow(reason, false))
                || row
                    .entered
                    .values()
                    .chain(row.left.values())
                    .any(|amounts| amounts.len() != rules.goods.len())
                || row
                    .stage
                    .as_ref()
                    .is_some_and(|stage| !stage.valid_for(rules, place))
                || !crate::state_records::evening::valid_rows(rules, place, &row.keeping)
            {
                return Err(fail());
            }
            row.interval(total_stored_goods(rules, place)?)
                .ok_or_else(fail)?;
            pantry_interval(rules, place, row)?;
        }
    }
    Ok(())
}
