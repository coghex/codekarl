//! CK-620: exact monthly rows and mixed-maturity look references.

use super::*;
use crate::forecast::joint_projection::{raw_gross, sparse_output};

fn dense_gross(row: &[Fraction], prices: &[u64]) -> ExactRatio {
    row.iter()
        .zip(prices)
        .fold(ExactRatio::ZERO, |sum, (amount, &price)| {
            sum + amount.to_exact_ratio() * BigInt::from(price)
        })
}

#[test]
fn ck620_exact_raw_rows_preserve_price_indices() {
    let zero = Fraction::integer(0);
    let big = Fraction::new(Big::new(u128::MAX).mul(&Big::new(u128::MAX)), Big::new(3));
    let row = vec![
        zero.clone(),
        big,
        zero.clone(),
        Fraction::ratio(2, 3),
        Fraction::ratio(7, 5),
        zero.clone(),
    ];
    let prices = [99, 11, 88, 7, 0, 3];
    let full = dense_gross(&row, &prices);
    let short = dense_gross(&row, &prices[..3]);
    assert_eq!(
        &full - &short,
        ExactRatio::from_integer(14.into()) / ExactRatio::from_integer(3.into())
    );
    let zeros = vec![zero; row.len()];
    let sparse = sparse_output(row);
    assert_eq!(
        sparse.iter().map(|(good, _)| *good).collect::<Vec<_>>(),
        [1, 3, 4]
    );
    assert_eq!(raw_gross(&sparse, &prices), full);
    assert_eq!(raw_gross(&sparse, &prices[..3]), short);
    assert_eq!(
        raw_gross(&sparse_output(zeros.clone()), &prices),
        ExactRatio::ZERO
    );
    assert_eq!(dense_gross(&zeros, &prices), ExactRatio::ZERO);
    assert_eq!(
        ck_sim::fnv1a(format!("{full:?}\n{short:?}").as_bytes()),
        0xbba4_15aa_e177_bad8
    );

    let (rules, place) = fixture(1200, "oats");
    let def = definition(&rules, &place.buildings[0]).unwrap();
    let pools = level_job_pools(
        def,
        &crate::working_method_levels(&place.buildings[0]).unwrap(),
    )
    .unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let mut paused = place.buildings[0].level_records[0].clone();
    paused.paused = true;
    let paused = look_month_output(
        &rules,
        &place,
        def,
        &paused,
        &pools,
        &staffed,
        1000,
        12,
        &crate::FarmlandQuality::uniform(1000),
        13,
    )
    .unwrap();
    assert!(paused.iter().all(|amount| amount.numerator.is_zero()));
    assert_eq!(dense_gross(&paused, &place.prices_milli), ExactRatio::ZERO);
    assert_eq!(
        raw_gross(&sparse_output(paused), &place.prices_milli),
        ExactRatio::ZERO
    );
}

fn mixed_fixture() -> (Rules, PlaceState) {
    let (mut rules, place) = fixture(1200, "oats");
    rules
        .seasons
        .insert("grain".into(), vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000]);
    let mut economy = crate::EconomyState {
        places: vec![place],
        ..Default::default()
    };
    crate::tests::farm_with(
        &rules,
        &mut economy,
        vec![
            crate::tests::level(0, 0, Some("pasture"), 13),
            crate::tests::level(1, 0, Some("pasture"), 2),
        ],
    );
    let mut place = economy.places.remove(0);
    place.buildings[0].stock.fill(0);
    place.buildings[0].recipe_state.pantry_milli.clear();
    (rules, place)
}

fn projected(rules: &Rules, place: &PlaceState) -> Result<JointProjection, DataError> {
    let building = &place.buildings[0];
    let def = definition(rules, building)?;
    let pools = level_job_pools(def, &crate::working_method_levels(building)?)?;
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let reserved = vec![0; rules.goods.len()];
    let context = LookUpkeep {
        place,
        quality: &crate::FarmlandQuality::uniform(1000),
        reserved: &reserved,
        spare: &[],
        salting: None,
    };
    joint_projection_with_upkeep(
        rules,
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
fn ck620_mixed_maturity_matches_accepted_projection() {
    let (rules, mut place) = mixed_fixture();
    let oats = crate::tests::good_at(&rules, "oats");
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
        place.buildings[0].stock[crate::tests::good_at(&rules, id)] = 10_000;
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
    let pools = level_job_pools(def, &crate::working_method_levels(&building).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let needs = crate::upkeep::schedule_levels_exact(
        def,
        &mut building,
        &pools,
        &staffed,
        crate::upkeep::Period {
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
                &crate::FarmlandQuality::uniform(1000),
                record.paydays.saturating_add(1).min(13),
            )
            .unwrap();
            dense_gross(&row, &place.prices_milli)
        })
        .collect::<Vec<_>>();
    let allocation = crate::upkeep::forecast_month_upkeep(
        &rules,
        &place.prices_milli,
        &mut building,
        &needs,
        &gross,
        &crate::upkeep::ToolUse::default(),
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

#[test]
fn ck620_missing_season_at_zero_count_precedes_later_error() {
    let (mut rules, mut place) = mixed_fixture();
    place.buildings[0].level_records[0].paydays = 0;
    let def = definition(&rules, &place.buildings[0]).unwrap();
    let pools = level_job_pools(
        def,
        &crate::working_method_levels(&place.buildings[0]).unwrap(),
    )
    .unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let row = look_month_output(
        &rules,
        &place,
        def,
        &place.buildings[0].level_records[0],
        &pools,
        &staffed,
        1000,
        12,
        &crate::FarmlandQuality::uniform(1000),
        1,
    )
    .unwrap();
    assert!(row.iter().all(|amount| amount.numerator.is_zero()));
    let grain = rules.seasons.remove("grain").unwrap();
    // An unknown fixed by-product is evaluated after the ordinary output.
    // Restoring the first failing input exposes that unrelated later error.
    rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods[0]
        .byproducts
        .insert("unknown_ck620_good".into(), 1);
    let error = projected(&rules, &place).err().expect("missing season");
    assert_eq!(
        error,
        missing_data("look.upkeep".into(), "missing output season")
    );
    rules.seasons.insert("grain".into(), grain);
    let later = projected(&rules, &place).err().expect("unknown output");
    assert_eq!(later, missing_data("look.upkeep".into(), "unknown output"));
}

#[test]
fn ck620_mixed_capacity_look_matches_accepted_order_and_after() {
    let (mut rules, mut place, land, prices) = capacity_review_fixture();
    crate::fixtures::without_byproducts(&mut rules);
    let mut young = place.buildings[0].level_records[0].clone();
    young.number = 1;
    young.paydays = 2;
    let building = &mut place.buildings[0];
    building.level_records.push(young);
    building.levels = 2;
    building.units = 10;
    building.method_levels[0] = 2;
    let def = definition(&rules, building).unwrap();
    (building.method_suitability, building.herd_grazing_sums) =
        derive_level_sums(&rules, def, &building.level_records).unwrap();
    test_offers(def, building);
    crate::tests::stock_fixture_upkeep(&rules, building);
    place.pops[0].workers = 10;
    let employed = &mut place.buildings[0].employment[0];
    employed.workers = 10;
    employed.jobs.insert("maker".into(), 10);
    place.pops[0].employment[0] = employed.clone();

    let orders = BTreeMap::from([("oats".into(), 100_000)]);
    let [one, eight] = [1, 8].map(|threads| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                let mut context = PlaceLookContext::new(
                    &rules,
                    &place,
                    &land,
                    &orders,
                    12,
                    Some(768),
                    &prices,
                    None,
                )
                .unwrap();
                context.collect_after = true;
                look_in_year_with_context(
                    &rules,
                    &place,
                    &land,
                    0,
                    12,
                    Some(768),
                    &prices,
                    &orders,
                    0,
                    Some(&context),
                )
                .unwrap()
            })
    });
    assert!(!one.moves.is_empty());
    assert_eq!(one.after.len(), one.moves.len());
    assert_eq!(one, eight);
    // CK-724 adds a good, tallow, to every list kept by good.
    // CK-802 adds two more, bone and sheepskins.
    // CK-812 adds three, flax, woollen cloth and leather.
    // CK-741 adds a boat's wear to each level's record and to the ledger. Nothing else moves.
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    // CK-776 marks every move that makes something, as all of these do, and lists the feeders of a set, of which these have none.
    // CK-778 adds `local_tools` to each building's state. Nothing else moves.
    // CK-820 adds a good, soap.
    // CK-877 adds three, oatmeal, barley flour and husks.
    let listed = format!("{one:?}")
        .replace(", makes_more: true", "")
        .replace(", keeps_food: true", "")
        .replace(", feeders: []", "");
    // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
    assert_eq!(ck_sim::fnv1a(listed.as_bytes()), 0xefd1_2a28_bbfe_b8e5);
}
