//! Credit history and completion rewards valued against monthly food prices.

use super::{Canonical, CanonicalError, GameTime, Reader};

/// Cheapest food's month-opening price and calories, retained until the next price step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoodReference {
    /// Price in thousandths of a price unit per whole good.
    pub price_milli: u64,
    /// Kilocalories per whole good.
    pub kcal: u64,
}

impl Canonical for FoodReference {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.price_milli.encode(out)?;
        self.kcal.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let result = Self {
            price_milli: u64::decode(input)?,
            kcal: u64::decode(input)?,
        };
        if result.price_milli == 0 || result.kcal == 0 {
            return Err(CanonicalError::BadTag {
                ty: "month food reference",
                tag: 0,
            });
        }
        Ok(result)
    }
}

/// Find the least month-opening food price per calorie, breaking ties in good order.
#[must_use]
pub fn month_food_reference(rules: &crate::Rules, prices: &[u64]) -> Option<FoodReference> {
    if prices.len() != rules.goods.len() {
        return None;
    }
    let mut best: Option<FoodReference> = None;
    for (good, &price_milli) in rules.goods.iter().zip(prices) {
        if good.kcal == 0 {
            continue;
        }
        if price_milli == 0 {
            return None;
        }
        let candidate = FoodReference {
            price_milli,
            kcal: good.kcal,
        };
        if best.is_none_or(|old| {
            u128::from(candidate.price_milli) * u128::from(old.kcal)
                < u128::from(old.price_milli) * u128::from(candidate.kcal)
        }) {
            best = Some(candidate);
        }
    }
    best
}

/// Completion reward in whole per-mille, using exact integer arithmetic.
#[must_use]
pub fn completion_reward(given: u128, people: u64, reference: FoodReference) -> Option<u16> {
    if reference.price_milli == 0 || reference.kcal == 0 {
        return None;
    }
    if people == 0 {
        return Some(0);
    }
    let numerator = num_bigint::BigUint::from(given) * 20_u32 * reference.kcal;
    let denominator =
        num_bigint::BigUint::from(people) * 72_000_u32 * reference.price_milli * 1_000_000_u32;
    let quotient = numerator / denominator;
    if quotient >= num_bigint::BigUint::from(20_u8) {
        return Some(20);
    }
    u16::try_from(quotient.to_u32_digits().first().copied().unwrap_or(0)).ok()
}

/// A pop's obligations and credit-loss events in the current calendar year.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CleanYear {
    /// At least one whole instalment, arrear, final payment or principal fell due.
    pub owed: bool,
    /// A shortfall, close-out loss, renewal or write-off occurred.
    pub short: bool,
}

impl Canonical for CleanYear {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.owed.encode(out)?;
        self.short.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            owed: bool::decode(input)?,
            short: bool::decode(input)?,
        })
    }
}

/// A contract side whose new position must be checked at the next contract stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RangeCheck {
    pub(super) number: u64,
    pub(super) side: u8,
    pub(super) destination: String,
    pub(super) counterparty: String,
}

impl Canonical for RangeCheck {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.number.encode(out)?;
        self.side.encode(out)?;
        self.destination.encode(out)?;
        self.counterparty.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let value = Self {
            number: u64::decode(input)?,
            side: u8::decode(input)?,
            destination: String::decode(input)?,
            counterparty: String::decode(input)?,
        };
        if value.number == 0
            || value.side > 1
            || value.destination.is_empty()
            || value.counterparty.is_empty()
        {
            return Err(CanonicalError::BadTag {
                ty: "contract range check",
                tag: 0,
            });
        }
        Ok(value)
    }
}

/// A pop's credit in whole per-mille, from zero to 1,000.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Credit(pub(super) u16);

/// Draw opening credit uniformly from the authored range, keyed by seed, place and pop identity.
#[must_use]
pub fn opening_credit(seed: u64, place: &str, pop: u64, range: [u16; 2]) -> Option<Credit> {
    let [low, high] = range;
    if low > high || high > 1000 {
        return None;
    }
    let stream_name = format!("contract.credit.{}:{place}.{pop}", place.len());
    let mut stream = ck_sim::Stream::new(seed, stream_name, GameTime::from_hours(0));
    Credit::new(u16::try_from(stream.range(u64::from(low), u64::from(high)).ok()?).ok()?)
}

impl Credit {
    /// Construct credit, refusing values above 1,000.
    #[must_use]
    pub fn new(value: u16) -> Option<Self> {
        (value <= 1000).then_some(Self(value))
    }

    /// The current per-mille value.
    #[must_use]
    pub const fn value(self) -> u16 {
        self.0
    }

    /// Apply a floored proportional loss, returning `None` for invalid values or overflow.
    pub fn proportional_loss(&mut self, rate_pm: u16, short: u128, due: u128) -> Option<()> {
        if due == 0 || short > due {
            return None;
        }
        let loss = num_bigint::BigUint::from(rate_pm) * num_bigint::BigUint::from(short)
            / num_bigint::BigUint::from(due);
        self.0 = self.0.saturating_sub(u16::try_from(loss).ok()?);
        Some(())
    }

    /// Award credit without exceeding the maximum.
    pub fn award(&mut self, amount: u16) {
        self.0 = self.0.saturating_add(amount).min(1000);
    }

    /// People-weighted credit after a merge, rounded down.
    #[must_use]
    pub fn merged(self, own_people: u64, other: Self, other_people: u64) -> Option<Self> {
        let count = u128::from(own_people).checked_add(u128::from(other_people))?;
        if count == 0 {
            return None;
        }
        let value = (u128::from(self.0) * u128::from(own_people))
            .checked_add(u128::from(other.0) * u128::from(other_people))?
            / count;
        Self::new(u16::try_from(value).ok()?)
    }
}

impl Canonical for Credit {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.0.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Self::new(u16::decode(input)?).ok_or(CanonicalError::BadTag {
            ty: "contract credit",
            tag: u8::MAX,
        })
    }
}
