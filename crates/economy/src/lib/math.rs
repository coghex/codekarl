//! Arithmetic that no one part of the economy owns.

/// Split a weighted total into integer shares by largest remainder in input order.
///
/// # Errors
/// Returns an error if intermediate checked arithmetic or the resulting shares overflow.
pub fn largest_remainder(total: u64, weights: &[u64]) -> Result<Vec<u64>, &'static str> {
    let sum = weights.iter().try_fold(0_u128, |sum, weight| {
        sum.checked_add(u128::from(*weight))
            .ok_or("weight sum overflow")
    })?;
    if sum == 0 {
        return Ok(vec![0; weights.len()]);
    }
    let mut result = Vec::with_capacity(weights.len());
    let mut remainders = Vec::with_capacity(weights.len());
    let mut assigned = 0_u64;
    for (index, weight) in weights.iter().enumerate() {
        let product = u128::from(total)
            .checked_mul(u128::from(*weight))
            .ok_or("share product overflow")?;
        let quotient = u64::try_from(product / sum).map_err(|_| "share exceeds u64")?;
        assigned = assigned.checked_add(quotient).ok_or("share sum overflow")?;
        result.push(quotient);
        remainders.push((product % sum, index));
    }
    remainders.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for (_, index) in remainders
        .into_iter()
        .take(usize::try_from(total - assigned).map_err(|_| "remainder too large")?)
    {
        result[index] += 1;
    }
    Ok(result)
}

/// Value whole good units in the local price representation (milli-value units).
///
/// # Errors
/// Returns an error if the checked value multiplication overflows.
#[inline]
pub fn value_at_price(units: u128, price_milli: u64) -> Result<u128, &'static str> {
    units
        .checked_mul(u128::from(price_milli))
        .ok_or("local price value overflow")
}

/// A number drawn from the seed and the keys.
// Length-prefix each identifier to keep keys independent of list order and unambiguous.
/// A random number of the seed for these keys, always the same for the same keys.
#[must_use]
pub fn herd_draw(seed: u64, keys: &[&str]) -> u64 {
    let mut h = seed ^ 0xcbf2_9ce4_8422_2325;
    for key in keys {
        for byte in (key.len() as u64)
            .to_le_bytes()
            .iter()
            .chain(key.as_bytes())
        {
            h = (h ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    h = h.wrapping_add(0x9e37_79b9_7f4a_7c15);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}
