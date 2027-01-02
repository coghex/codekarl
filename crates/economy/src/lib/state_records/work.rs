//! Saved records of work: monthly rounding, orders, earnings, boats and jobs.

use crate::bigint::Big;
use crate::building_records::{BuildingState, RecipeFraction};
use crate::core_errors::DataError;
use crate::economy_state::PlaceState;
use crate::fractions::Fraction;
use crate::math::largest_remainder;
use crate::population::EmploymentChoice;
use crate::rules_data::missing_data;
use crate::state_records::herds::OpenFeed;
use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, CanonicalError, Reader};
use num_bigint::BigUint;
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

/// Whether this cumulative quantity is posted upward or downward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Input and container debits round up.
    Up,
    /// Recipe output rounds down.
    Down,
}

/// A non-negative cumulative quantity, saved as a whole part and a reduced fraction.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MonthlyRound {
    pub(crate) whole: u64,
    pub(crate) numerator: Vec<u8>,
    pub(crate) denominator: Vec<u8>,
}

impl Canonical for MonthlyRound {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.whole.encode(out)?;
        self.numerator.encode(out)?;
        self.denominator.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            whole: u64::decode(input)?,
            numerator: Vec::decode(input)?,
            denominator: Vec::decode(input)?,
        })
    }
}

pub(crate) fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

pub(crate) fn as_small(bytes: &[u8]) -> Option<u128> {
    if bytes.len() > 16 {
        return None;
    }
    let mut buf = [0; 16];
    buf[..bytes.len()].copy_from_slice(bytes);
    Some(u128::from_le_bytes(buf))
}

pub(crate) fn small_bytes(value: u128) -> Vec<u8> {
    if value == 0 {
        return Vec::new();
    }
    let bytes = value.to_le_bytes();
    let length = bytes.iter().rposition(|&byte| byte != 0).unwrap_or(0) + 1;
    bytes[..length].to_vec()
}

impl MonthlyRound {
    /// Whether the saved fraction is a canonical, reduced proper fraction.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        if self.numerator.is_empty() || self.denominator.is_empty() {
            return self.numerator.is_empty() && self.denominator.is_empty();
        }
        if self.numerator.last() == Some(&0) || self.denominator.last() == Some(&0) {
            return false;
        }
        let mut left = BigUint::from_bytes_le(&self.numerator);
        let mut right = BigUint::from_bytes_le(&self.denominator);
        if left == BigUint::from(0_u8) || left >= right {
            return false;
        }
        while right != BigUint::from(0_u8) {
            let remainder = &left % &right;
            left = right;
            right = remainder;
        }
        left == BigUint::from(1_u8)
    }

    /// Read the exact cumulative amount without applying its posting direction.
    #[must_use]
    pub fn as_fraction(&self) -> Option<Fraction> {
        if !self.is_valid() {
            return None;
        }
        let whole = Fraction::integer(u128::from(self.whole));
        if self.numerator.is_empty() {
            return Some(whole);
        }
        Some(whole.add(&Fraction::new(
            Big::from_le_bytes(&self.numerator),
            Big::from_le_bytes(&self.denominator),
        )))
    }

    /// The part of a milliunit left over, which an amount rounded down has not posted yet.
    #[must_use]
    pub fn unposted(&self) -> Option<Fraction> {
        self.as_fraction()?
            .sub(&Fraction::integer(u128::from(self.whole)))
    }

    /// The exact milliunits already debited beyond this month's exact use.
    #[must_use]
    pub fn prepaid(&self) -> Option<Fraction> {
        let exact = self.as_fraction()?;
        if self.numerator.is_empty() {
            return Some(Fraction::integer(0));
        }
        let fractional = exact.sub(&Fraction::integer(u128::from(self.whole)))?;
        Fraction::integer(1).sub(&fractional)
    }

    /// The amount with nothing left of it but what is debited beyond its use, or none where nothing is. The next uses take that first.
    #[must_use]
    pub fn only_prepaid(self) -> Option<Self> {
        (!self.numerator.is_empty()).then_some(Self { whole: 0, ..self })
    }

    /// Add an exact non-negative quantity and return today's incremental debit or output.
    /// Returns `None` without changing the state for invalid fractions or overflow.
    #[must_use]
    pub fn add(&mut self, amount: u128, divisor: u128, direction: Direction) -> Option<u64> {
        if divisor == 0
            || self.numerator.last() == Some(&0)
            || self.denominator.last() == Some(&0)
            || self.numerator.is_empty() != self.denominator.is_empty()
        {
            return None;
        }
        let old_posted = self.whole.checked_add(u64::from(
            direction == Direction::Up && !self.numerator.is_empty(),
        ))?;
        let integral = u64::try_from(amount / divisor).ok()?;
        let mut whole = self.whole.checked_add(integral)?;
        let part = amount % divisor;
        let (numerator, denominator, extra) = if self.numerator.is_empty() {
            let common = gcd(part, divisor);
            (
                small_bytes(part / common),
                small_bytes(divisor / common),
                0_u64,
            )
        } else if let (Some(old_num), Some(old_den)) =
            (as_small(&self.numerator), as_small(&self.denominator))
        {
            if old_den == 0 || old_num == 0 || old_num >= old_den || gcd(old_num, old_den) != 1 {
                return None;
            }
            let common = gcd(old_den, divisor);
            let left = divisor / common;
            let right = old_den / common;
            let fast = old_num
                .checked_mul(left)
                .and_then(|a| part.checked_mul(right).and_then(|b| a.checked_add(b)))
                .zip(old_den.checked_mul(left));
            if let Some((mut n, d)) = fast {
                let extra = u64::try_from(n / d).ok()?;
                n %= d;
                let reduced = gcd(n, d);
                (small_bytes(n / reduced), small_bytes(d / reduced), extra)
            } else {
                Self::add_wide(&self.numerator, &self.denominator, part, divisor)?
            }
        } else {
            Self::add_wide(&self.numerator, &self.denominator, part, divisor)?
        };
        whole = whole.checked_add(extra)?;
        let denominator = if numerator.is_empty() {
            Vec::new()
        } else {
            denominator
        };
        let posted = whole.checked_add(u64::from(
            direction == Direction::Up && !numerator.is_empty(),
        ))?;
        let delta = posted.checked_sub(old_posted)?;
        self.whole = whole;
        self.numerator = numerator;
        self.denominator = denominator;
        Some(delta)
    }

    /// Add an exact integer fraction, including values wider than 128 bits.
    #[must_use]
    pub fn add_fraction(&mut self, amount: &Fraction, direction: Direction) -> Option<u64> {
        if let (Some(numerator), Some(denominator)) =
            (amount.numerator.to_u128(), amount.denominator.to_u128())
        {
            return self.add(numerator, denominator, direction);
        }
        if !self.is_valid() {
            return None;
        }
        let numerator = BigUint::from_bytes_le(&amount.numerator.to_le_bytes());
        let denominator = BigUint::from_bytes_le(&amount.denominator.to_le_bytes());
        if denominator == BigUint::from(0_u8) {
            return None;
        }
        let old_posted = self.whole.checked_add(u64::from(
            direction == Direction::Up && !self.numerator.is_empty(),
        ))?;
        let prior_n = BigUint::from_bytes_le(&self.numerator);
        let prior_d = if self.denominator.is_empty() {
            BigUint::from(1_u8)
        } else {
            BigUint::from_bytes_le(&self.denominator)
        };
        let combined_n = prior_n * &denominator + numerator * &prior_d;
        let combined_d = prior_d * denominator;
        let added = u64::try_from(&combined_n / &combined_d).ok()?;
        let mut fraction_n = combined_n % &combined_d;
        let mut fraction_d = combined_d;
        if fraction_n != BigUint::from(0_u8) {
            let (mut a, mut b) = (fraction_n.clone(), fraction_d.clone());
            while b != BigUint::from(0_u8) {
                let r = &a % &b;
                a = b;
                b = r;
            }
            fraction_n /= &a;
            fraction_d /= a;
        }
        let whole = self.whole.checked_add(added)?;
        let has_fraction = fraction_n != BigUint::from(0_u8);
        let posted = whole.checked_add(u64::from(direction == Direction::Up && has_fraction))?;
        let delta = posted.checked_sub(old_posted)?;
        self.whole = whole;
        self.numerator = if has_fraction {
            fraction_n.to_bytes_le()
        } else {
            Vec::new()
        };
        self.denominator = if has_fraction {
            fraction_d.to_bytes_le()
        } else {
            Vec::new()
        };
        Some(delta)
    }

    fn add_wide(
        old_num: &[u8],
        old_den: &[u8],
        part: u128,
        divisor: u128,
    ) -> Option<(Vec<u8>, Vec<u8>, u64)> {
        let old_numerator = BigUint::from_bytes_le(old_num);
        let old_denominator = BigUint::from_bytes_le(old_den);
        if old_numerator == BigUint::from(0_u8)
            || old_denominator == BigUint::from(0_u8)
            || old_numerator >= old_denominator
        {
            return None;
        }
        let (mut prior, mut next) = (old_numerator.clone(), old_denominator.clone());
        while next != BigUint::from(0_u8) {
            let remainder = &prior % &next;
            prior = next;
            next = remainder;
        }
        if prior != BigUint::from(1_u8) {
            return None;
        }
        let mut numerator = &old_numerator * divisor + BigUint::from(part) * &old_denominator;
        let denominator = old_denominator * divisor;
        let extra = u64::try_from(&numerator / &denominator).ok()?;
        numerator %= &denominator;
        let (mut left, mut right) = (numerator.clone(), denominator.clone());
        while right != BigUint::from(0_u8) {
            let remainder = &left % &right;
            left = right;
            right = remainder;
        }
        let numerator = numerator / &left;
        let numerator = if numerator == BigUint::from(0_u8) {
            Vec::new()
        } else {
            numerator.to_bytes_le()
        };
        Some((numerator, (denominator / left).to_bytes_le(), extra))
    }
}

/// The store of a home as it will be once what is on its way has come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeStore {
    /// How many live in the home.
    pub people: u64,
    /// Its goods, by their place in the rules.
    pub stock: Vec<u64>,
    /// The feed that lies open in it (CK-887).
    pub open_feed: OpenFeed,
}

/// The stores of homes, by pop slot.
pub type Homes = BTreeMap<u32, HomeStore>;

/// Whole units of one good that somebody wants made in a building.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    /// The good's index. It is of the class that the building's method makes to order.
    pub good: u32,
    /// The slot of the pop whose home it is for, or none when it is for sale.
    pub recipient: Option<u32>,
    /// The units wanted, the one that is already begun for this recipient included.
    pub wanted: u64,
    /// The units finished since the order was set.
    pub made: u64,
}

/// What a building works on to order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToOrder {
    /// What may be worked on, the first in the list first. The planner of the day sets it before the morning's inputs are reserved. It is not
    /// saved, so that it has to be set anew each day.
    pub orders: Vec<Order>,
    /// The part of a unit begun, by good and by whom it is for.
    pub unfinished: BTreeMap<u32, BTreeMap<Option<u32>, RecipeFraction>>,
    /// The workers' share of each main input that lies opened in the building: the share they had in the units it comes from.
    pub theirs: BTreeMap<u32, MonthlyRound>,
    /// The stores of the homes that have ordered something, with what is on its way to them (`note_homes`). It is not saved.
    pub homes: Homes,
    /// Whole units by good made in the pass that is being settled, until they are put in the store. It is not saved.
    pub finished: BTreeMap<u32, u64>,
}

impl ToOrder {
    /// Takes and clears `finished` outputs for tests.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub(crate) fn test_take_finished(&mut self) -> BTreeMap<u32, u64> {
        std::mem::take(&mut self.finished)
    }
}

impl Canonical for ToOrder {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.unfinished.encode(out)?;
        self.theirs.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            unfinished: BTreeMap::decode(input)?,
            theirs: BTreeMap::decode(input)?,
            ..Self::default()
        })
    }
}

/// Quarters a workshop is judged on.
pub(crate) const YEAR_QUARTERS: usize = 4;

/// A workshop's earnings by quarter, in milli-price units. Empty for every other building.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkshopEarnings {
    /// The running quarter so far.
    pub(crate) running: i64,
    /// The counted quarters, newest first; the ones not yet filled are zero.
    pub(crate) quarters: [i64; YEAR_QUARTERS],
    /// How many of `quarters` are filled.
    pub(crate) filled: u8,
    /// Whether the running quarter began on its first day. One that did not is thrown away at its end.
    pub(crate) full: bool,
    /// The units of the main good in the store when the running quarter began (CK-657).
    pub(crate) store: u64,
}

impl WorkshopEarnings {
    /// Whether four counted quarters sum to less than nothing.
    pub fn loses(&self) -> bool {
        usize::from(self.filled) == YEAR_QUARTERS
            && self.quarters.iter().copied().map(i128::from).sum::<i128>() < 0
    }

    /// The running quarter, the counted quarters and how many of them are filled, and the store count.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub(crate) fn figures(&self) -> (i64, [i64; YEAR_QUARTERS], u8, u64) {
        (self.running, self.quarters, self.filled, self.store)
    }

    /// Constructs a `WorkshopEarnings` value for integration tests.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn test_new(quarters: [i64; 4], filled: u8, running: i64, full: bool, store: u64) -> Self {
        Self {
            running,
            quarters,
            filled,
            full,
            store,
        }
    }

    /// Returns the running quarter figure for tests.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn test_running(&self) -> i64 {
        self.running
    }

    /// Sets the running quarter figure for tests.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub fn test_set_running(&mut self, value: i64) {
        self.running = value;
    }

    /// Returns the counted quarters, filled count, and full-quarter flag for tests.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn test_quarters_state(&self) -> ([i64; 4], u8, bool) {
        (self.quarters, self.filled, self.full)
    }
}

impl Canonical for WorkshopEarnings {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.running.encode(out)?;
        for quarter in &self.quarters {
            quarter.encode(out)?;
        }
        self.filled.encode(out)?;
        self.full.encode(out)?;
        self.store.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let running = i64::decode(input)?;
        let mut quarters = [0; YEAR_QUARTERS];
        for quarter in &mut quarters {
            *quarter = i64::decode(input)?;
        }
        let filled = u8::decode(input)?;
        if quarters
            .iter()
            .skip(usize::from(filled))
            .any(|quarter| *quarter != 0)
            || usize::from(filled) > YEAR_QUARTERS
        {
            return Err(CanonicalError::BadTag {
                ty: "workshop earnings",
                tag: filled,
            });
        }
        Ok(Self {
            running,
            quarters,
            filled,
            full: bool::decode(input)?,
            store: u64::decode(input)?,
        })
    }
}

/// The longest round trip that a level's boat makes, in thousandths of an hour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoatWay {
    /// On the water, out empty and back full.
    pub under_way: u64,
    /// From one start to the next: under way, loading, landing and the rest at home.
    pub cycle: u64,
}

/// What a level's record keeps of its boat's wear.
#[derive(Clone, Debug)]
pub struct BoatWear {
    /// Staffed days since the boat's wear was last paid.
    pub days: ExactRatio,
    /// The boat's way. It is worked out from the level's cells, is not saved and does not participate in state equality.
    pub way: Option<BoatWay>,
}

impl PartialEq for BoatWear {
    fn eq(&self, other: &Self) -> bool {
        self.days == other.days
    }
}

impl Eq for BoatWear {}

impl Default for BoatWear {
    fn default() -> Self {
        Self {
            days: ExactRatio::ZERO,
            way: None,
        }
    }
}

/// The jobs of a place that an operation took somebody from. Those that are empty when it commits are filled together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LostJobs(pub BTreeMap<usize, BTreeSet<String>>);

impl LostJobs {
    /// One job of a building.
    pub fn add(&mut self, building: usize, job: String) {
        self.0.entry(building).or_default().insert(job);
    }

    /// The job, if any, of somebody who died, aged or fell ill for good.
    pub(crate) fn add_choice(&mut self, choice: EmploymentChoice) {
        if let EmploymentChoice::Job { building, job } = choice
            && let Ok(building) = usize::try_from(building)
        {
            self.add(building, job);
        }
    }

    /// Also those of another step of the same operation.
    pub fn join(&mut self, other: Self) {
        for (building, jobs) in other.0 {
            self.0.entry(building).or_default().extend(jobs);
        }
    }

    /// The jobs that had somebody before an operation and have nobody after it.
    pub fn between(before: &PlaceState, after: &PlaceState) -> Self {
        let mut lost = Self::default();
        for (index, (old, new)) in before.buildings.iter().zip(&after.buildings).enumerate() {
            if old.employment == new.employment {
                continue;
            }
            for job in occupied(old).difference(&occupied(new)) {
                lost.add(index, (*job).clone());
            }
        }
        lost
    }
}

/// The jobs of a building that somebody holds, at home or away.
#[must_use]
pub fn occupied(building: &BuildingState) -> BTreeSet<&String> {
    let entries = building.employment.iter().flat_map(|entry| &entry.jobs);
    entries
        .filter(|(_, count)| **count > 0)
        .map(|(job, _)| job)
        .collect()
}

/// How many of a job's `places` on a method's working levels their boats leave without use (CK-740).
pub(crate) fn idle_places(building: &BuildingState, method: usize, places: u16) -> u64 {
    building
        .level_records
        .iter()
        .filter(|record| !record.paused && record.held_by_boat())
        .filter(|record| usize::try_from(record.method).ok() == Some(method))
        .map(|record| u64::from(places) - record.places_of(places))
        .sum()
}

/// Counts production levels that are currently working, in method order, borrowing
/// `building.method_levels` directly when no level record is paused.
///
/// # Errors
/// Returns an error if paused records do not fit the standing counts.
pub(crate) fn working_method_levels_cow(
    building: &BuildingState,
) -> Result<Cow<'_, [u32]>, DataError> {
    if !building.level_records.iter().any(|record| record.paused) {
        return Ok(Cow::Borrowed(&building.method_levels));
    }
    let mut counts = building.method_levels.clone();
    for record in building.level_records.iter().filter(|record| record.paused) {
        let count = counts.get_mut(record.method as usize).ok_or_else(|| {
            missing_data("employment.levels".into(), "paused level names no method")
        })?;
        *count = count.checked_sub(1).ok_or_else(|| {
            missing_data(
                "employment.levels".into(),
                "paused levels exceed standing levels",
            )
        })?;
    }
    Ok(Cow::Owned(counts))
}

/// Counts production levels that are currently working, in method order.
///
/// # Errors
/// Returns an error if paused records do not fit the standing counts.
pub fn working_method_levels(building: &BuildingState) -> Result<Vec<u32>, DataError> {
    Ok(working_method_levels_cow(building)?.into_owned())
}

/// What is under one unit is counted in billionths.
pub(crate) const UNIT: u64 = 1_000_000_000;

/// The error for a workers' part that is invalid or overflows.
#[must_use]
pub fn fail() -> DataError {
    missing_data(
        "building.workers_part".into(),
        "invalid workers' part or arithmetic",
    )
}

/// The workers' part of one food.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FoodPart {
    /// Whole units in the building's store. Never more than it holds free of the estates.
    pub units: u64,
    /// The units that count today: all of them, or fewer where the workers are owed less than they are worth.
    pub counts: u64,
    /// The growth that is under one unit, in billionths.
    pub carry: u64,
}

/// The workers' part of a building's foods, and what its workers' homes have drawn since the last payday.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkersPart {
    /// By good. A food that the building made while it had workers' homes keeps its row when nothing is left in it.
    pub foods: BTreeMap<u32, FoodPart>,
    /// The worth drawn by pop slot, in thousandths of value.
    pub drawn: BTreeMap<u32, u64>,
    /// The days of the month in which worth was last drawn, by which the homes' days of work earn. Nothing since the last payday is 0.
    pub month_days: u8,
}

impl WorkersPart {
    /// The units of a food that count today.
    #[must_use]
    #[inline]
    pub fn counts(&self, good: u32) -> u64 {
        self.foods.get(&good).map_or(0, |food| food.counts)
    }

    /// Adds to the workers' part of `good`, in billionths of a unit. Nothing is returned if it overflows.
    #[inline]
    pub fn grow(&mut self, good: u32, billionths: u64) -> Option<()> {
        let food = self.foods.entry(good).or_default();
        let carry = food.carry.checked_add(billionths)?;
        food.units = food.units.checked_add(carry / UNIT)?;
        food.carry = carry % UNIT;
        Some(())
    }

    /// The store holds `free` units past the estates now. The part is never more, and what is taken from under it is gone from it.
    pub(crate) fn clip(&mut self, good: u32, free: u64) {
        if let Some(food) = self.foods.get_mut(&good) {
            food.units = food.units.min(free);
            food.counts = food.counts.min(food.units);
        }
    }

    /// Takes whole units out of the workers' part of `good`. Nothing is returned if it holds fewer.
    #[inline]
    pub fn take(&mut self, good: u32, units: u64) -> Option<()> {
        let food = self.foods.get_mut(&good)?;
        food.units = food.units.checked_sub(units)?;
        food.counts = food.counts.checked_sub(units)?;
        Some(())
    }

    /// What the building's own work takes from the part when it takes `units` of the `free` units it may take: the two sides give as they
    /// stand to each other.
    #[must_use]
    pub fn given(&self, good: u32, units: u64, free: u64) -> Option<u64> {
        let part = self.counts(good).min(free);
        if part == 0 || units == 0 {
            return Some(0);
        }
        largest_remainder(units, &[part, free - part])
            .ok()?
            .first()
            .copied()
    }

    /// The building's own work has taken `units` of the `free` units it might take.
    pub fn worked(&mut self, good: u32, units: u64, free: u64) -> Option<()> {
        let given = self.given(good, units, free)?;
        if given > 0 {
            self.take(good, given)?;
        }
        self.clip(good, free.checked_sub(units)?);
        Some(())
    }

    /// Of `before` units in the store `lost` have spoiled, and `free` are left past the estates. The part loses the same proportion, rounded
    /// down.
    pub(crate) fn spoil(&mut self, good: u32, before: u64, lost: u64, free: u64) -> Option<()> {
        if let Some(food) = self.foods.get_mut(&good) {
            for units in [&mut food.units, &mut food.counts] {
                let share = u128::from(*units) * u128::from(lost) / u128::from(before.max(1));
                *units = units.checked_sub(u64::try_from(share).ok()?)?;
            }
        }
        self.clip(good, free);
        Some(())
    }

    /// Payday has settled the month: the part and the worth drawn begin again at nothing.
    pub fn end_month(&mut self) {
        for food in self.foods.values_mut() {
            *food = FoodPart::default();
        }
        self.drawn.clear();
        self.month_days = 0;
    }

    /// `claims` of a home's wage claim have left it, with this share of the worth it had drawn. The worth goes with them to the home that got
    /// them, and ends where no home did. It is never more than the claims it goes with, so that the homes together can draw no more than the
    /// one could.
    pub(crate) fn move_worth(
        &mut self,
        source: u32,
        destination: Option<u32>,
        share: u64,
        claims: u64,
    ) -> Option<u64> {
        let held = self.drawn.get(&source).copied().unwrap_or(0);
        let moved = share.min(claims).min(held);
        if moved == 0 {
            return Some(0);
        }
        if moved == held {
            self.drawn.remove(&source);
        } else {
            self.drawn.insert(source, held - moved);
        }
        if let Some(destination) = destination {
            let target = self.drawn.entry(destination).or_default();
            *target = target.checked_add(moved)?;
        }
        Some(moved)
    }

    /// Whether the counts fit a building with this store and these homes.
    #[must_use]
    pub fn valid_for(&self, store: &[u64], pops: usize) -> bool {
        self.foods.iter().all(|(&good, food)| {
            food.carry < UNIT
                && food.counts <= food.units
                && store
                    .get(good as usize)
                    .is_some_and(|&held| food.units <= held)
        }) && self
            .drawn
            .iter()
            .all(|(&pop, &worth)| worth > 0 && (pop as usize) < pops)
            && ((28..=31).contains(&self.month_days)
                || (self.drawn.is_empty() && self.month_days == 0))
    }
}

/// This share of `milli` thousandths of a unit, to the nearest billionth of one, so that days that add up to a unit give one.
///
/// # Errors
/// Returns an error if an amount overflows.
pub fn billionths(share: &Fraction, milli: &Fraction) -> Result<u64, DataError> {
    let exact = share
        .mul(milli)
        .mul(&Fraction::integer((UNIT / 1000).into()));
    let twice = exact.numerator.mul(&Big::new(2)).add(&exact.denominator);
    twice
        .divmod(&exact.denominator.mul(&Big::new(2)))
        .0
        .to_u128()
        .and_then(|parts| u64::try_from(parts).ok())
        .ok_or_else(fail)
}

impl Canonical for FoodPart {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.units.encode(out)?;
        self.counts.encode(out)?;
        self.carry.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            units: u64::decode(input)?,
            counts: u64::decode(input)?,
            carry: u64::decode(input)?,
        })
    }
}

impl Canonical for WorkersPart {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.foods.encode(out)?;
        self.drawn.encode(out)?;
        self.month_days.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            foods: BTreeMap::decode(input)?,
            drawn: BTreeMap::decode(input)?,
            month_days: u8::decode(input)?,
        })
    }
}

/// A saved amount of whole units and a fraction, or nothing for a fraction that is not in its saved form.
#[must_use]
pub fn saved_quantity(whole: u64, fraction: Option<&RecipeFraction>) -> Option<Fraction> {
    let whole = Fraction::integer(u128::from(whole));
    let Some(fraction) = fraction else {
        return Some(whole);
    };
    if fraction.numerator.last() == Some(&0) || fraction.denominator.last() == Some(&0) {
        return None;
    }
    let numerator = Big::from_le_bytes(&fraction.numerator);
    let denominator = Big::from_le_bytes(&fraction.denominator);
    if numerator == Big::default() || numerator.cmp(&denominator) != Ordering::Less {
        return None;
    }
    let reduced = Fraction::new(numerator.clone(), denominator.clone());
    if reduced.numerator != numerator || reduced.denominator != denominator {
        return None;
    }
    Some(whole.add(&reduced))
}

/// Splits an amount into whole units and the fraction to save, if any is left. Nothing is returned for an invalid amount.
#[must_use]
pub fn split_saved(value: &Fraction) -> Option<(u64, Option<RecipeFraction>)> {
    if value.denominator == Big::default() {
        return None;
    }
    let (whole, remainder) = value.numerator.divmod(&value.denominator);
    let whole = u64::try_from(whole.to_u128()?).ok()?;
    if remainder == Big::default() {
        return Some((whole, None));
    }
    let mut numerator = remainder.to_le_bytes();
    let mut denominator = value.denominator.to_le_bytes();
    while numerator.last() == Some(&0) {
        numerator.pop();
    }
    while denominator.last() == Some(&0) {
        denominator.pop();
    }
    Some((
        whole,
        Some(RecipeFraction {
            numerator,
            denominator,
        }),
    ))
}
