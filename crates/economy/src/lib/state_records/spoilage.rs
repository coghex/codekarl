//! Spoilage ages of a holding, and what was eaten of it before it could spoil.

use ck_sim::{Canonical, CanonicalError, Reader, encode_length};
use std::collections::BTreeMap;

/// The parts of a unit in which an age is counted.
pub const SCALE: u128 = 1_000_000;

/// Sparse per-good spoilage age for one holding, in millionths of its unit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ages(pub(crate) BTreeMap<u32, u128>);

impl Ages {
    /// Whether no good has an age.
    #[must_use]
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The goods that have an age.
    pub(crate) fn goods(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.keys().copied()
    }

    /// The age of a good, or 0 when it has none.
    #[must_use]
    #[inline]
    pub fn get(&self, good: u32) -> u128 {
        self.0.get(&good).copied().unwrap_or(0)
    }

    /// Sets the age of a good.
    pub fn set(&mut self, good: u32, value: u128) {
        if value == 0 {
            self.0.remove(&good);
        } else {
            self.0.insert(good, value);
        }
    }

    /// Move age proportionally, converting its units when a whole good is opened.
    /// The caller moves the stock only after this operation succeeds.
    pub fn transfer(
        &mut self,
        destination: &mut Self,
        good: u32,
        stock: u64,
        moved: u64,
        destination_stock: u64,
        units_per_good: u64,
    ) -> Option<()> {
        let (source_left, destination_after) = transfer_remainders(
            (stock, self.get(good)),
            (destination_stock, destination.get(good)),
            moved,
            units_per_good,
        )?;
        self.set(good, source_left);
        destination.set(good, destination_after);
        Some(())
    }

    /// Validate a sparse age against the holding's live stock and good dimension.
    #[must_use]
    pub fn valid_for(&self, stock: &[u64]) -> bool {
        self.0.iter().all(|(&good, &age)| {
            usize::try_from(good)
                .ok()
                .and_then(|index| stock.get(index))
                .is_some_and(|&amount| {
                    amount != 0 && age != 0 && age <= (u128::from(amount) + 1) * SCALE
                })
        })
    }
}

/// Move age with stock, converting the stock and its age to the destination units.
#[must_use]
pub fn transfer_remainders(
    (stock, source_age): (u64, u128),
    (destination_stock, destination_age): (u64, u128),
    moved: u64,
    units_per_good: u64,
) -> Option<(u128, u128)> {
    if units_per_good == 0
        || (destination_stock == 0 && destination_age != 0)
        || destination_age > (u128::from(destination_stock) + 1).checked_mul(SCALE)?
    {
        return None;
    }
    let moved_age = moved_remainder(stock, source_age, moved)?;
    let source_left = source_age.checked_sub(moved_age)?;
    let destination_after = destination_stock.checked_add(moved.checked_mul(units_per_good)?)?;
    let destination_after_age =
        destination_age.checked_add(moved_age.checked_mul(u128::from(units_per_good))?)?;
    if destination_after_age > (u128::from(destination_after) + 1).checked_mul(SCALE)? {
        return None;
    }
    Some((source_left, destination_after_age))
}

impl Canonical for Ages {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        use ck_sim::encode_length;
        encode_length(self.0.len(), out)?;
        for (&good, &age) in &self.0 {
            if age == 0 {
                return Err(CanonicalError::BadTag {
                    ty: "spoilage age",
                    tag: 0,
                });
            }
            good.encode(out)?;
            u64::try_from(age & u128::from(u64::MAX))
                .unwrap_or_default()
                .encode(out)?;
            u64::try_from(age >> 64).unwrap_or_default().encode(out)?;
        }
        Ok(())
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let mut values = BTreeMap::new();
        let count = input.length()?;
        let mut last = None;
        for _ in 0..count {
            let good = u32::decode(input)?;
            let low = u64::decode(input)?;
            let high = u64::decode(input)?;
            let age = u128::from(low) | (u128::from(high) << 64);
            if age == 0 || last.is_some_and(|prior| good <= prior) {
                return Err(CanonicalError::BadTag {
                    ty: "spoilage age",
                    tag: 0,
                });
            }
            values.insert(good, age);
            last = Some(good);
        }
        Ok(Self(values))
    }
}

/// Apply one day's loss, including age carried into a zero-rate holding.
#[must_use]
pub fn daily_loss(stock: u64, remainder: u128, rate: u32) -> Option<(u64, u128)> {
    daily_loss_with_stack(stock, (0, 0), remainder, rate)
}

/// Apply one day's loss to a holding of which `open` units stand stacked outside and spoil at `open_rate` (CK-686).
pub(crate) fn daily_loss_with_stack(
    stock: u64,
    (open, open_rate): (u64, u32),
    remainder: u128,
    rate: u32,
) -> Option<(u64, u128)> {
    if rate.max(open_rate) > 1_000_000 || (stock == 0 && remainder != 0) {
        return None;
    }
    let bound = (u128::from(stock) + 1).checked_mul(SCALE)?;
    if remainder > bound {
        return None;
    }
    let total = u128::from(stock.checked_sub(open)?)
        .checked_mul(u128::from(rate))?
        .checked_add(u128::from(open).checked_mul(u128::from(open_rate))?)?
        .checked_add(remainder)?;
    let loss = u64::try_from((total / SCALE).min(u128::from(stock))).ok()?;
    Some((loss, if loss == stock { 0 } else { total % SCALE }))
}

/// Split a holding's saved age in proportion to a whole-unit outflow.
#[must_use]
pub fn moved_remainder(stock: u64, remainder: u128, moved: u64) -> Option<u128> {
    if moved > stock || (stock == 0 && remainder != 0) {
        return None;
    }
    if stock == 0 {
        return Some(0);
    }
    let units = u128::from(stock);
    if remainder > (units + 1).checked_mul(SCALE)? {
        return None;
    }
    // Splitting before multiplication avoids overflowing on large holdings.
    (remainder / units)
        .checked_mul(u128::from(moved))?
        .checked_add((remainder % units).checked_mul(u128::from(moved))? / units)
}

/// Units of a good that were opened in the evening, and the spoilage age that went with them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Opened {
    pub units: u64,
    /// The spoilage age that went with them.
    pub age: u128,
}

/// What was opened of a building's own fresh food since the last pass of spoilage, by good. It is no stock: it has no worth and takes no
/// room.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EatenEarly(pub(crate) BTreeMap<u32, Opened>);

impl EatenEarly {
    /// Whether nothing was opened.
    #[must_use]
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// What was opened of a good. Nothing if there is no record of it.
    #[inline]
    #[must_use]
    pub fn get(&self, good: u32) -> Opened {
        self.0.get(&good).copied().unwrap_or_default()
    }

    /// Add units of a good and their age. None if a sum overflows, which leaves the record as it was.
    pub fn add(&mut self, good: u32, units: u64, age: u128) -> Option<()> {
        if units > 0 {
            let opened = self.get(good);
            let opened = Opened {
                units: opened.units.checked_add(units)?,
                age: opened.age.checked_add(age)?,
            };
            self.0.insert(good, opened);
        }
        Some(())
    }
}

impl Opened {
    pub(crate) fn possible(self) -> bool {
        self.units > 0 && self.age <= (u128::from(self.units) + 1) * SCALE
    }
}

impl Canonical for EatenEarly {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        encode_length(self.0.len(), out)?;
        for (&good, opened) in &self.0 {
            if !opened.possible() {
                return Err(bad_row());
            }
            good.encode(out)?;
            opened.units.encode(out)?;
            opened.age.encode(out)?;
        }
        Ok(())
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let mut rows = BTreeMap::new();
        for _ in 0..input.length()? {
            let good = u32::decode(input)?;
            let opened = Opened {
                units: u64::decode(input)?,
                age: u128::decode(input)?,
            };
            let ordered = rows.last_key_value().is_none_or(|(&last, _)| last < good);
            if !ordered || !opened.possible() {
                return Err(bad_row());
            }
            rows.insert(good, opened);
        }
        Ok(Self(rows))
    }
}

pub(crate) fn bad_row() -> CanonicalError {
    CanonicalError::BadTag {
        ty: "food eaten early",
        tag: 0,
    }
}
