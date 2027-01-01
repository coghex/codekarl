//! A joint forecast's private copy is discarded after an upkeep error.
use super::*;

fn projection_digest(projection: &JointProjection) -> u64 {
    ck_sim::fnv1a(
        format!(
            "{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}",
            projection.output,
            projection.lost_mature,
            projection.lost_mature_by_level,
            projection.lost_ramped,
            projection.lost_ramped_by_level,
            projection.debit,
            projection.growth,
            projection.tool_need()
        )
        .as_bytes(),
    )
}

#[test]
fn ck625_joint_forecast_late_upkeep_failure_preserves_source_and_retries() {
    let (rules, mut place) = fixture(100, "oats");
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let wood = crate::fixtures::good(&rules, "hardwood");
    place.buildings[0].stock[wood] = 1;
    ck_economy::internal::testing::set_pantry_age(
        &mut place.buildings[0],
        u32::try_from(wood).unwrap(),
        250_000,
    );
    let clean = place.buildings[0].clone();
    let mut source = clean.clone();
    source.monthly_make.insert(u32::MAX, 1);
    let before = source.clone();
    let pools = level_job_pools(def, &crate::working_method_levels(&source).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|p| ExactRatio::from(p.places))
        .collect::<Vec<_>>();
    let reserved = vec![0; rules.goods.len()];
    let context = LookUpkeep {
        place: &place,
        quality: &crate::FarmlandQuality::uniform(1000),
        reserved: &reserved,
        spare: &[],
        salting: None,
    };
    let run = |building: &BuildingState| {
        joint_projection_with_upkeep(
            &rules,
            building,
            def,
            &pools,
            &staffed,
            1000,
            768,
            1,
            &place.prices_milli,
            Some(&context),
            None,
        )
    };
    let error = run(&source)
        .err()
        .expect("invalid monthly make must fail inside upkeep");
    assert_eq!(
        error,
        missing_data("upkeep.forecast".into(), "invalid repair hold")
    );
    assert_eq!(source, before);
    source.monthly_make.remove(&u32::MAX).unwrap();
    assert_eq!(source, clean);
    let actual = run(&source).unwrap();
    let control = run(&clean).unwrap();
    assert_eq!(projection_digest(&actual), projection_digest(&control));
    assert_eq!(source, clean);
    // CK-724 adds a good, tallow, to every list kept by good.
    // CK-802 adds two more, bone and sheepskins.
    // CK-820 adds a good, soap.
    // CK-812 adds three, flax, woollen cloth and leather.
    // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
    // CK-877 adds three, oatmeal, barley flour and husks.
    assert_eq!(projection_digest(&actual), 17_906_340_682_843_726_412);
}
