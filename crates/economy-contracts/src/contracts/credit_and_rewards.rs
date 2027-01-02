//! Credit history and completion rewards valued against monthly food prices.

use super::GameTime;
pub use crate::contract_data::book::CleanYear;
pub use crate::contract_data::book::Credit;
pub use crate::contract_data::book::FoodReference;
pub use crate::contract_data::month_food_reference;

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
