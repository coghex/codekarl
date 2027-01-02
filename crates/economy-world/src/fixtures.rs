//! The fixture places and rules of the economy's tests, with those that run whole days. Hidden from the documentation: it is for tests.

pub mod meals;
pub mod tallow_homes;

pub use ck_economy_consumption::fixtures::{
    dest_place, dest_place_for_good, home_place, home_place_for_good, settle_the_rest, target,
};
pub use ck_economy_hiring::fixtures::{death_hours, month, return_to_an_abandoned_camp};
pub use ck_economy_market::fixtures::{assert_ck462_shipped_opening_parity, own_shops, position};
pub use ck_economy_test_support::*;

use crate::{EconomyState, Rules};

#[expect(
    clippy::unwrap_used,
    reason = "test fixtures: a failure to build one is a failing test"
)]
#[path = "full_day.rs"]
mod full_day;
pub use full_day::{MealMoment, household_meal_life, run_day_on};

/// Historical handoff for a hand-built test state with no opening imports.
#[must_use]
pub fn no_imports(rules: &Rules, state: &mut EconomyState) -> crate::opening_replay::StageAHandoff {
    // Hand-built trading fixtures provide current prices, but formerly did
    // not need a month-opening vector until settling prices. Imports need
    // all three derived vectors before that step, as a Stage A result has.
    for place in &mut state.places {
        if place.month_opening_prices_milli.is_empty() {
            place
                .month_opening_prices_milli
                .clone_from(&place.prices_milli);
        }
    }
    crate::opening_replay::StageAHandoff {
        rule_version: crate::opening_replay::OPENING_STOCKS_RULE_VERSION,
        places: state
            .places
            .iter()
            .map(|place| crate::opening_replay::StageAPlace {
                place_id: place.id.clone(),
                gross_produced: vec![0; rules.goods.len()],
                export_surplus: vec![0; rules.goods.len()],
            })
            .collect(),
        staffing: Vec::new(),
        herds: Vec::new(),
    }
}

/// A place's annual estimate, in thousandths of a load, of the tools-class good its forestry levels make, at the staffing the place
/// stands with and fully ramped: the twelve months' nominal forestry output added (CK-498). It reads the state only, so the opening's
/// hiring is the staffing; the two trees compared give the same estimate for the same levels and staffing.
///
/// # Errors
/// Returns an error when a building's staffing or levels are inconsistent.
pub fn opening_forestry_estimate_milli(
    rules: &Rules,
    place: &crate::PlaceState,
) -> Result<u128, crate::DataError> {
    use ck_sim::exact_ratio::ExactRatio;
    // An estimate takes the rules as forecasts do, with the work to order set apart.
    let rules = ck_economy::internal::production::method_rules::judging(rules);
    let mut total = ExactRatio::ZERO;
    for building in &place.buildings {
        let Some(definition) = rules.buildings.iter().find(|item| item.id == building.kind) else {
            continue;
        };
        if definition.methods.is_empty() {
            continue;
        }
        let away = vec![0_u64; building.employment.len()];
        let manager =
            ck_economy::internal::production::manager_factor(definition, building, &away, 1)?;
        let pools = crate::building_job_pools(definition, building)?;
        let staffed = ck_economy::internal::production::pool_staffing(
            &pools,
            &building.employment,
            &away,
            1,
        )?;
        let exact = staffed
            .iter()
            .map(|amount| ExactRatio::from(*amount))
            .collect::<Vec<_>>();
        let mut annual_only = definition.clone();
        for method in &mut annual_only.methods {
            method.byproducts.clear();
            method.weight_byproducts.clear();
        }
        for month in 1..=12_u8 {
            for record in &building.level_records {
                let method = annual_only
                    .methods
                    .get(record.method as usize)
                    .ok_or_else(|| {
                        ck_economy::internal::production::missing_data(
                            "fixture.forestry".into(),
                            "unknown method",
                        )
                    })?;
                let output =
                    ck_economy_production::internal::forecast::joint_projection::look_month_output(
                        rules,
                        place,
                        &annual_only,
                        record,
                        &pools,
                        &exact,
                        manager,
                        month,
                        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
                        13,
                    )?;
                for good in ck_economy::internal::testing::tools_goods(rules, method) {
                    total += ck_economy::fractions::as_rational(&output[good]);
                }
            }
        }
    }
    Ok(u128::try_from((total * ExactRatio::from(1000_u64)).to_integer()).unwrap_or(0))
}
