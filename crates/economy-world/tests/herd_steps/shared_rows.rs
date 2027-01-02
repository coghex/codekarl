//! Rows of monthly output that are made once, and the upkeep they pay (CK-620).

use ck_economy::internal::hiring::staffed_production::definition;
use ck_economy::{FarmlandQuality, level_job_pools, working_method_levels};
use ck_economy_herds_upkeep::internal::upkeep::{
    Period, ToolUse, forecast_month_upkeep, schedule_levels_exact,
};
use ck_economy_production::fixtures::good_at;
use ck_economy_production::fixtures::mixed_rows::{dense_gross, mixed_fixture, projected};
use ck_economy_production::internal::forecast::joint_projection::{
    JointProjection, look_month_output,
};
use ck_sim::exact_ratio::ExactRatio;

fn projection_digest(p: &JointProjection) -> u64 {
    ck_sim::fnv1a(
        format!(
            "{:?}",
            (
                &p.output,
                &p.lost_mature,
                &p.lost_ramped,
                &p.lost_mature_by_level,
                &p.lost_ramped_by_level,
                &p.debit,
                &p.growth,
                p.tool_need()
            )
        )
        .as_bytes(),
    )
}

#[test]
fn ck620_mixed_maturity_matches_accepted_projection() {
    let (rules, mut place) = mixed_fixture();
    let oats = good_at(&rules, "oats");
    let short = projected(&rules, &place).unwrap();
    assert!(!short.lost_mature_by_level[0][oats].numerator.is_zero());
    assert_eq!(short.lost_mature_by_level[0], short.lost_ramped_by_level[0]);
    assert!(!short.lost_mature_by_level[1][oats].numerator.is_zero());
    assert_ne!(short.lost_mature_by_level[1], short.lost_ramped_by_level[1]);
    // CK-724 adds a good, tallow, to every list kept by good.
    // CK-802 adds two more, bone and sheepskins.
    // CK-812 adds three, flax, woollen cloth and leather.
    // CK-773 spreads the garden's season; the developing level's vegetables move.
    // CK-820 adds a good, soap.
    // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
    // CK-877 adds three, oatmeal, barley flour and husks.
    assert_eq!(projection_digest(&short), 0xc076_f345_45a5_4681);

    for id in ["hardwood", "hemp", "iron_tools"] {
        place.buildings[0].stock[good_at(&rules, id)] = 10_000;
    }
    let full = projected(&rules, &place).unwrap();
    assert!(
        full.lost_mature
            .iter()
            .all(|amount| amount.numerator.is_zero())
    );
    assert!(
        full.lost_ramped
            .iter()
            .all(|amount| amount.numerator.is_zero())
    );
    // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
    assert_eq!(projection_digest(&full), 0x003d_28d5_4e85_f57e);

    // A real monthly supply opening leaves all level records, including
    // the fields used to compute the output, in their original order.
    let mut building = place.buildings[0].clone();
    let def = definition(&rules, &building).unwrap();
    let pools = level_job_pools(def, &working_method_levels(&building).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let needs = schedule_levels_exact(
        def,
        &mut building,
        &pools,
        &staffed,
        Period {
            day_scale: 1,
            month_days: 31,
            year_days: 365,
            closes_year: true,
        },
    )
    .unwrap();
    let records = building.level_records.clone();
    let stock = building.stock.clone();
    let gross = building
        .level_records
        .iter()
        .map(|record| {
            let row = look_month_output(
                &rules,
                &place,
                def,
                record,
                &pools,
                &staffed,
                1000,
                12,
                &FarmlandQuality::uniform(1000),
                record.paydays.saturating_add(1).min(13),
            )
            .unwrap();
            dense_gross(&row, &place.prices_milli)
        })
        .collect::<Vec<_>>();
    let allocation = forecast_month_upkeep(
        &rules,
        &place.prices_milli,
        &mut building,
        &needs,
        &gross,
        &ToolUse::default(),
        1,
    )
    .unwrap();
    assert_eq!(building.level_records, records);
    assert_ne!(building.stock, stock);
    assert!(
        allocation
            .factors()
            .iter()
            .all(|factor| *factor == ExactRatio::ONE)
    );
}
