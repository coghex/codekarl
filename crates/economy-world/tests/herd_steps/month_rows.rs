//! Month rows that levels share, each with its own upkeep (CK-626).

use ck_economy::internal::hiring::staffed_production::definition;
use ck_economy::{FarmlandQuality, level_job_pools, working_method_levels};
use ck_economy_herds_upkeep::internal::upkeep::{Period, schedule_levels_exact};
use ck_economy_production::fixtures::good_at;
use ck_economy_production::fixtures::repeated_rows::repeated_fixture;
use ck_economy_production::internal::forecast::joint_projection::{
    JointProjection, LookUpkeep, joint_projection_with_upkeep, look_month_output,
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
fn ck626_repeated_levels_keep_individual_upkeep_and_projection() {
    let (rules, mut place) = repeated_fixture();
    let building = &mut place.buildings[0];
    let def = definition(&rules, building).unwrap();
    let pools = level_job_pools(def, &working_method_levels(building).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();

    // The first otherwise identical growing level has already accrued three days of November's
    // upkeep, so the December scheduling rounds against its own year-to-date basis.
    let mut prior = building.clone();
    schedule_levels_exact(
        def,
        &mut prior,
        &pools,
        &staffed,
        Period {
            day_scale: 1,
            month_days: 3,
            year_days: 366,
            closes_year: false,
        },
    )
    .unwrap();
    building.level_records[0].upkeep_year = prior.level_records[0].upkeep_year.clone();
    let mut scheduled = building.clone();
    let needs = schedule_levels_exact(
        def,
        &mut scheduled,
        &pools,
        &staffed,
        Period {
            day_scale: 1,
            month_days: 31,
            year_days: 366,
            closes_year: true,
        },
    )
    .unwrap();
    let tool = |index| {
        &needs
            .iter()
            .find(|need| need.level == index && need.class == "tools")
            .unwrap()
            .amount
    };
    assert_ne!(tool(0), tool(1));
    let building = &place.buildings[0];
    let row = |index: usize, count| {
        look_month_output(
            &rules,
            &place,
            def,
            &building.level_records[index],
            &pools,
            &staffed,
            1000,
            12,
            &FarmlandQuality::uniform(1000),
            count,
        )
        .unwrap()
    };
    assert_eq!(row(0, 3), row(1, 3));
    assert_ne!(row(0, 3), row(2, 13));

    let reserved = vec![0; rules.goods.len()];
    let context = LookUpkeep {
        place: &place,
        quality: &FarmlandQuality::uniform(1000),
        reserved: &reserved,
        spare: &[],
        salting: None,
    };
    let projected = joint_projection_with_upkeep(
        &rules,
        building,
        def,
        &pools,
        &staffed,
        1000,
        768,
        12,
        &place.prices_milli,
        Some(&context),
        None,
    )
    .unwrap();
    let oats = good_at(&rules, "oats");
    assert!(!projected.lost_ramped_by_level[0][oats].numerator.is_zero());
    assert!(!projected.lost_ramped_by_level[1][oats].numerator.is_zero());
    assert_ne!(
        projected.lost_mature_by_level[0],
        projected.lost_ramped_by_level[0]
    );
    assert_eq!(
        projected.lost_mature_by_level[2],
        projected.lost_ramped_by_level[2]
    );
    // CK-724 adds a good, tallow, to every list kept by good.
    // CK-802 adds two more, bone and sheepskins.
    // CK-812 adds three, flax, woollen cloth and leather.
    // CK-773 spreads the garden's season; the developing level's vegetables move.
    // CK-820 adds a good, soap.
    // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
    // CK-877 adds three, oatmeal, barley flour and husks.
    assert_eq!(projection_digest(&projected), 2_897_096_452_773_919_250);
}
