//! The crew that a building's production counts on, by strength.

use ck_sim::exact_ratio::ExactRatio;

use crate::{
    BuildingState, DataError, PopState, Rules, fractions::Fraction, missing_data, pool_staffing,
};

/// A pool's output factor as an exact fraction; one for a factor that does not fit.
#[must_use]
pub fn scale_fraction(scale: &ExactRatio) -> Fraction {
    match scale.unsigned_parts() {
        Some((numerator, denominator)) => Fraction::ratio(numerator, denominator),
        _ => Fraction::integer(1),
    }
}

/// The staffing of each pool of `building` that its production reads (CK-459 §2.4): the held crew at its own cells' output
/// factor, and with `fill` every open place at one (an estimated hire), as an offer values a full pool.
///
/// # Errors
/// Returns an error if the crew does not fit the building, or a total overflows.
pub fn crew_production_staffing(
    rules: &Rules,
    pops: &[PopState],
    building: &BuildingState,
    pools: &[crate::JobPool],
    fill: bool,
) -> Result<Vec<ExactRatio>, DataError> {
    use ExactRatio;
    let scales = crate::body::production_factors_for(rules, pops, building, pools, None)
        .ok_or_else(|| missing_data("look.jobs".into(), "strength factor overflow"))?;
    let counts = pool_staffing(
        pools,
        &building.employment,
        &vec![0; building.employment.len()],
        1,
    )?;
    Ok(pools
        .iter()
        .zip(&counts)
        .zip(&scales)
        .map(|((pool, &count), scale)| {
            let held = ExactRatio::from(count) * scale;
            if fill {
                held + ExactRatio::from_integer(pool.places.saturating_sub(count).into())
            } else {
                held
            }
        })
        .collect())
}
