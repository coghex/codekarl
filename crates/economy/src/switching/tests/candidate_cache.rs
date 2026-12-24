//! Candidate forecasts and cached versus fresh context.

use super::*;

#[test]
fn ck519_forecast_makes_own_raw_input_available_to_its_recipe() {
    let (mut rules, mut place) = fixture(100, "oats");
    rules.seasons.insert("grain".into(), vec![1000; 12]);
    let farm = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    farm.methods[0].annual_output = BTreeMap::from([("oats".into(), 1000)]);
    farm.methods[0].producer = Some(farm.methods[0].jobs[0].id.clone());
    farm.methods[0].recipes = vec![crate::Recipe {
        input: crate::RecipeInput::Good("oats".into()),
        input_units: 1,
        input_denominator: 1,
        extra_inputs: vec![],
        physical_byproducts: vec![],
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("mead".into(), 1000)]),
        season: None,
    }];
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let oats = crate::fixtures::good(&rules, "oats");
    place.buildings[0].stock.fill(0);
    let mut source = place.buildings[0].clone();
    prime_forecast_raw(
        &rules,
        &place,
        definition,
        &mut source,
        1,
        &crate::FarmlandQuality::uniform(1000),
        None,
    )
    .unwrap();
    assert!(source.stock[oats] > 0);
    assert_eq!(place.buildings[0].stock[oats], 0);
    let projected = crate::recipe::monthly_recipe_projection(
        &rules,
        definition,
        &source,
        1,
        31,
        &place.prices_milli,
        None,
    )
    .unwrap();
    assert!(
        projected.nominal[0]
            .get("mead")
            .is_some_and(|amount| amount > &ExactRatio::ZERO)
    );
    let building = &place.buildings[0];
    let pools = building_job_pools(definition, &building.method_levels).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let reserved = vec![0; rules.goods.len()];
    let look = LookUpkeep {
        place: &place,
        quality: &crate::FarmlandQuality::uniform(1000),
        reserved: &reserved,
    };
    let annual = joint_projection_with_upkeep(
        &rules,
        building,
        definition,
        &pools,
        &staffed,
        1000,
        768,
        1,
        &place.prices_milli,
        Some(&look),
        None,
    )
    .unwrap();
    let mead = crate::fixtures::good(&rules, "mead");
    assert!(annual.output[mead].numerator != Big::new(0));
}

#[test]
fn candidate_cache_distinguishes_record_order_and_upkeep_baselines() {
    let (rules, place) = fixture(100, "oats");
    let building = &place.buildings[0];
    let mut other = building.clone();
    let mut second = other.level_records[0].clone();
    second.method = 1;
    second.number = 1;
    other.level_records.push(second);
    let count = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .unwrap()
        .methods
        .len();
    let original = candidate_key(&other, count, &[], 0, &[]);
    other.level_records.reverse();
    assert_ne!(original, candidate_key(&other, count, &[], 0, &[]));
    other.level_records.reverse();
    other.level_records[0].upkeep_year.insert(
        "tools".into(),
        crate::upkeep::YearToDate {
            worker_days_micro: 1,
            scheduled_milli: 1,
            ..Default::default()
        },
    );
    assert_ne!(original, candidate_key(&other, count, &[], 0, &[]));
    let whole = candidate_key(&other, count, &[], 0, &[]);
    other.level_records[0]
        .upkeep_year
        .get_mut("tools")
        .unwrap()
        .worker_days_fraction = ExactRatio::from_signed(1, 3);
    assert_ne!(whole, candidate_key(&other, count, &[], 0, &[]));
}

#[test]
fn switch_forecast_and_commit_share_the_seeded_sex_settlement() {
    use crate::{
        SexCounts, SexShares,
        disease::{DiseaseCell, DiseaseTrack},
    };
    let (mut rules, mut place, _, prices) = capacity_review_fixture();
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    for method in &mut def.methods {
        method.jobs[0].sex_target = Some(SexShares {
            men: 500,
            women: 500,
        });
    }
    let def = def.clone();
    let entry = &mut place.buildings[0].employment[0];
    entry
        .sex_jobs
        .insert("maker".into(), SexCounts { men: 3, women: 2 });
    place.pops[0].employment[0] = entry.clone();
    place.pops[0].disease_state.diseases.insert(
        "marker".into(),
        DiseaseTrack {
            introduction_ppm: 0,
            cells: std::array::from_fn(|_| DiseaseCell::default()),
        },
    );
    test_offers(&def, &mut place.buildings[0]);
    let when = ck_sim::GameTime::from_date(Date {
        year: 768,
        month: 5,
        day: 1,
        hour: 12,
    })
    .unwrap();
    let forecast = candidate_for_move(
        &rules,
        &place,
        &place.buildings[0],
        &def,
        0,
        &[0],
        1,
        &[None],
        &[],
        768,
        5,
        &prices,
        &crate::FarmlandQuality::uniform(1000),
        when,
        42,
    )
    .unwrap();
    let mut actual = place.clone();
    actual.buildings[0].level_records[0].upkeep_year.insert(
        "tools".into(),
        crate::upkeep::YearToDate {
            worker_days_micro: 100_000_000,
            scheduled_milli: 28,
            ..Default::default()
        },
    );
    let forecast_place = actual.clone();
    replace_levels(
        &rules,
        &mut actual.pops,
        &mut actual.buildings,
        &def,
        0,
        &[0],
        1,
        &[None],
        &[],
        768,
        5,
        &prices,
        &crate::FarmlandQuality::uniform(1000),
        Some(SettlementContext {
            trade: &mut actual.trade,
            place: &actual.id,
            when,
            seed: 42,
        }),
        &actual.waters,
        Some(forecast_place),
    )
    .unwrap();
    assert!(actual.buildings[0].level_records[0].upkeep_year.is_empty());
    assert_eq!(forecast.employment, actual.buildings[0].employment);
    assert!(
        forecast
            .employment
            .iter()
            .all(crate::Employment::sex_totals_valid)
    );
}

#[test]
fn nunnery_does_not_look_in_play_even_when_it_has_free_capacity() {
    let (mut rules, mut place, land, _prices) = capacity_review_fixture();
    let def = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    def.id = "nunnery".into();
    place.buildings[0].kind = "nunnery".into();
    place.buildings[0].units += 5;
    assert!(free_capacity(def, &place.buildings[0]).unwrap() > 0);
    let before = place.clone();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    // Empty prices would make an attempted look fail; skipping is therefore observed, not merely a no-op move.
    run_place_switches(
        &rules,
        &mut place,
        &land,
        Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 12,
        },
        &[],
        &mut ledger,
        42,
    )
    .unwrap();
    assert_eq!(place, before);
}

#[test]
fn shared_place_look_matches_fresh_context_before_and_after_a_move() {
    let (rules, mut place, land, prices) = capacity_review_fixture();
    let def = definition(&rules, &place.buildings[0]).unwrap();
    test_offers(def, &mut place.buildings[0]);
    let jobs = BTreeMap::from([("oats".into(), 100_000)]);
    let context =
        PlaceLookContext::new(&rules, &place, &land, &jobs, 5, Some(768), &prices).unwrap();
    let fresh = look_in_year(&rules, &place, &land, 0, 5, Some(768), &prices, &jobs).unwrap();
    let shared = look_in_year_with_context(
        &rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &jobs,
        0,
        Some(&context),
    )
    .unwrap();
    assert_eq!(fresh, shared);
    let entry = fresh.moves.iter().find(|entry| entry.method == 1).unwrap();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    test_make_move(&rules, &mut place, 0, entry, 768, 5, 1000, &mut ledger).unwrap();
    let rebuilt =
        PlaceLookContext::new(&rules, &place, &land, &jobs, 5, Some(768), &prices).unwrap();
    let fresh = look_in_year(&rules, &place, &land, 0, 5, Some(768), &prices, &jobs).unwrap();
    let shared = look_in_year_with_context(
        &rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &jobs,
        0,
        Some(&rebuilt),
    )
    .unwrap();
    assert_eq!(fresh, shared);
}

#[test]
fn candidate_cache_matches_uncached_looks_with_mixed_record_states() {
    let (rules, mut place, land, prices) = capacity_review_fixture();
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let farm = &mut place.buildings[0];
    let record = farm.level_records[0].clone();
    farm.level_records = (0..4)
        .map(|number| {
            let mut record = record.clone();
            record.number = number;
            record.paused = number == 3;
            if number == 2 {
                record.paydays = 7;
                record.last_switch = Some((767, 1));
                record.unpaid_work.insert("oats".into(), Big::new(12_345));
            }
            record
        })
        .collect();
    farm.levels = 4;
    farm.units = 21;
    farm.method_levels = vec![4, 0];
    (farm.method_suitability, farm.herd_grazing_sums) =
        derive_level_sums(&rules, def, &farm.level_records).unwrap();
    test_offers(def, farm);
    let jobs = BTreeMap::from([("oats".into(), 100_000)]);
    let free = free_capacity(def, &place.buildings[0]).unwrap();
    let cached = look_capacity(
        &rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &jobs,
        free,
        ck_sim::GameTime::from_date(Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 12,
        })
        .unwrap(),
        0,
        true,
        None,
    )
    .unwrap();
    let uncached = look_capacity(
        &rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &jobs,
        free,
        ck_sim::GameTime::from_date(Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 12,
        })
        .unwrap(),
        0,
        false,
        None,
    )
    .unwrap();
    assert_eq!(cached, uncached);
    assert!(cached.moves.len() > 1);
}

#[test]
fn candidate_cache_preserves_shared_recipe_job_ranking() {
    let (mut rules, mut place, land, prices) = capacity_review_fixture();
    let index = rules
        .buildings
        .iter()
        .position(|item| item.id == "farm")
        .unwrap();
    let method = &mut rules.buildings[index].methods[1];
    method.producer = Some("maker".into());
    method.recipes = vec![crate::Recipe {
        input_units: 1,
        input_denominator: 1,
        extra_inputs: Vec::new(),
        physical_byproducts: Vec::new(),
        input: crate::RecipeInput::Good("oats".into()),
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("beef".into(), 1000)]),
        season: None,
    }];
    let def = &rules.buildings[index];
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    let farm = &mut place.buildings[0];
    let record = farm.level_records[0].clone();
    farm.level_records = (0..4)
        .map(|number| {
            let mut record = record.clone();
            record.number = number;
            if number == 3 {
                record.method = 1;
                record.ground = None;
            }
            record
        })
        .collect();
    farm.levels = 4;
    farm.units = 17;
    farm.method_levels = vec![3, 1];
    farm.recipe_state.culture = Some("connachta".into());
    farm.stock[oats] = 2;
    (farm.method_suitability, farm.herd_grazing_sums) =
        derive_level_sums(&rules, def, &farm.level_records).unwrap();
    test_offers(def, farm);
    let jobs = BTreeMap::from([("oats".into(), 100_000)]);
    let free = free_capacity(def, &place.buildings[0]).unwrap();
    let cached = look_capacity(
        &rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &jobs,
        free,
        ck_sim::GameTime::from_date(Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 12,
        })
        .unwrap(),
        0,
        true,
        None,
    )
    .unwrap();
    let uncached = look_capacity(
        &rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &jobs,
        free,
        ck_sim::GameTime::from_date(Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 12,
        })
        .unwrap(),
        0,
        false,
        None,
    )
    .unwrap();
    assert_eq!(cached, uncached);
    assert!(cached.moves.len() > 1);
}
