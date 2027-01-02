//! Month rows that levels share (CK-626).

use crate::fixtures::{farm_with, good_at, level, two_producers as fixture};
use crate::forecast::joint_projection::{
    JointProjection, LookUpkeep, joint_projection_with_upkeep, look_month_output,
};
use ck_economy::internal::hiring::staffed_production::definition;
use ck_economy::internal::missing_data;
use ck_economy::internal::upkeep::{Period, schedule_levels_exact};
use ck_economy::{
    EconomyState, FarmlandQuality, LevelRecord, PlaceState, Rules, level_job_pools,
    working_method_levels,
};
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;

fn repeated_fixture() -> (Rules, PlaceState) {
    let (mut rules, place) = fixture(1200, "oats");
    rules
        .seasons
        .insert("grain".into(), vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000]);
    let mut economy = EconomyState {
        places: vec![place],
        ..Default::default()
    };
    farm_with(
        &rules,
        &mut economy,
        vec![
            level(0, 0, Some("pasture"), 2),
            level(1, 0, Some("pasture"), 2),
            level(2, 0, Some("pasture"), 13),
        ],
    );
    let mut place = economy.places.remove(0);
    place.buildings[0].stock.fill(0);
    place.buildings[0].recipe_state.pantry_milli.clear();
    (rules, place)
}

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

#[test]
fn ck626_month_rows_hit_only_on_exact_inputs_and_start_fresh() {
    use crate::forecast::joint_projection::{MonthOutputRows, sparse_output};
    let (rules, place) = repeated_fixture();
    let building = &place.buildings[0];
    let mut def = definition(&rules, building).unwrap().clone();
    let pools = level_job_pools(&def, &working_method_levels(building).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    def.methods[0].id = "bog_ore_digging".into();
    def.methods[1] = def.methods[0].clone();
    def.methods[1].annual_output.insert("oats".into(), 12345);
    let prices = &place.prices_milli[..place.prices_milli.len() - 1];
    let output = |record: &LevelRecord, count, month| {
        look_month_output(
            &rules,
            &place,
            &def,
            record,
            &pools,
            &staffed,
            1000,
            month,
            &FarmlandQuality::uniform(1000),
            count,
        )
    };
    let base = building.level_records[0].clone();
    let mut cache = MonthOutputRows::default();

    let mut other_level = base.clone();
    other_level.number += 1;
    other_level.paydays = 13; // The effective count, not the stored paydays, is the key.
    let mut other_method = base.clone();
    other_method.method = 1;
    let mut other_ground = base.clone();
    other_ground.ground = None;
    let mut paused = base.clone();
    paused.paused = true;
    let mut less_ore = base.clone();
    less_ore.ore_factor_pm = 731;
    let cases = [
        (&base, 3, 0),
        (&other_level, 3, 0),
        (&other_method, 3, 1),
        (&other_ground, 3, 2),
        (&paused, 3, 3),
        (&paused, 3, 3), // Empty successful rows are cached too.
        (&less_ore, 3, 4),
        (&base, 13, 5),
        (&base, 3, 0),
    ];
    let mut computations = 0;
    for (record, count, expected_index) in cases {
        let dense = output(record, count, 12).unwrap();
        let gross = dense
            .iter()
            .zip(prices)
            .fold(ExactRatio::ZERO, |sum, (amount, price)| {
                sum + amount.to_exact_ratio() * BigInt::from(*price)
            });
        let index = cache
            .get_or_compute(record, count, prices, || {
                computations += 1;
                output(record, count, 12)
            })
            .unwrap();
        assert_eq!(index, expected_index);
        let row = cache.row(index);
        assert_eq!(row.sparse(), sparse_output(dense));
        assert_eq!(row.gross(), gross);
    }
    assert_eq!(computations, 6);
    assert!(cache.row(3).sparse().is_empty());
    assert_ne!(cache.row(0).sparse(), cache.row(4).sparse());
    assert_ne!(cache.row(0).sparse(), cache.row(5).sparse());

    let mut next_month = MonthOutputRows::default();
    let index = next_month
        .get_or_compute(&base, 3, prices, || {
            computations += 1;
            output(&base, 3, 11)
        })
        .unwrap();
    assert_eq!(computations, 7);
    let expected = sparse_output(output(&base, 3, 11).unwrap());
    assert_eq!(next_month.row(index).sparse(), expected);
    assert_ne!(next_month.row(index).sparse(), cache.row(0).sparse());
}

#[test]
fn ck626_month_rows_preserve_first_error_after_hit() {
    use crate::forecast::joint_projection::MonthOutputRows;
    let (mut rules, place) = repeated_fixture();
    let building = &place.buildings[0];
    let mut def = definition(&rules, building).unwrap().clone();
    let pools = level_job_pools(&def, &working_method_levels(building).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    def.methods[1] = def.methods[0].clone();
    def.methods[1]
        .annual_output
        .insert("unknown_ck626_good".into(), 1);
    def.methods[2] = def.methods[0].clone();
    def.methods[2].resource = "iron_ore".into();
    rules.seasons.remove("bog_ore");
    let base = building.level_records[0].clone();
    let mut first = base.clone();
    first.method = 1;
    let mut second = base.clone();
    second.method = 2;
    let evaluate = |record: &LevelRecord| {
        look_month_output(
            &rules,
            &place,
            &def,
            record,
            &pools,
            &staffed,
            1000,
            12,
            &FarmlandQuality::uniform(1000),
            3,
        )
    };
    let ordered = [&base, &base, &first, &second];
    let reference = ordered
        .iter()
        .map(|record| evaluate(record))
        .collect::<Result<Vec<_>, _>>()
        .err()
        .unwrap();
    assert_eq!(
        reference,
        missing_data("look.upkeep".into(), "unknown output")
    );
    assert_eq!(
        evaluate(&second).unwrap_err(),
        missing_data("look.upkeep".into(), "missing output season")
    );
    let mut cache = MonthOutputRows::default();
    let mut evaluated = Vec::new();
    let actual = ordered
        .iter()
        .map(|record| {
            cache.get_or_compute(record, 3, &place.prices_milli, || {
                evaluated.push(record.method);
                evaluate(record)
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .unwrap_err();
    assert_eq!(actual, reference);
    assert_eq!(evaluated, [0, 1]);
    // An error never creates a row. A retry of the same key evaluates again.
    assert_eq!(
        cache
            .get_or_compute(&first, 3, &place.prices_milli, || {
                evaluated.push(first.method);
                evaluate(&first)
            })
            .unwrap_err(),
        reference
    );
    assert_eq!(evaluated, [0, 1, 1]);
}
