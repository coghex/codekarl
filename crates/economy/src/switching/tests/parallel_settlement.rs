//! CK-627 witnesses for first-use settlement slots and candidate-order errors.

use super::*;
use crate::ore_claims::{OreClaim, OutsideCell};
use crate::switching::capacity_look::{
    CandidateResults, SettlementInput, SettlementJobs, finish_settlements,
    gather_in_candidate_order,
};

fn job_fixture() -> (Rules, PlaceState) {
    let (rules, mut place) = fixture(300, "oats");
    place.buildings.truncate(1);
    place.pops[0].workers = 50;
    place.pops[0].dependents = 10;
    let def = definition(&rules, &place.buildings[0]).unwrap();
    test_offers(def, &mut place.buildings[0]);
    (rules, place)
}

fn settle(
    rules: &Rules,
    place: &PlaceState,
    input: &SettlementInput,
) -> Result<BuildingState, DataError> {
    let building = &place.buildings[0];
    let def = definition(rules, building)?;
    let when = ck_sim::GameTime::from_date(Date {
        year: 768,
        month: 5,
        day: 1,
        hour: 12,
    })
    .unwrap();
    candidate_for_move(
        rules,
        place,
        building,
        def,
        0,
        &input.sources,
        input.target_index,
        &input.grounds,
        &input.ore_claims,
        768,
        5,
        &place.prices_milli,
        &crate::FarmlandQuality::uniform(1000),
        when,
        42,
    )
}

fn plan(
    jobs: &mut SettlementJobs,
    rules: &Rules,
    place: &PlaceState,
    input: &SettlementInput,
    reuse: bool,
) -> usize {
    let def = definition(rules, &place.buildings[0]).unwrap();
    jobs.plan(
        candidate_key(
            &place.buildings[0],
            def.methods.len(),
            &input.sources,
            input.target_index,
            &input.grounds,
        ),
        !reuse || !input.ore_claims.is_empty(),
        || input.clone(),
    )
}

fn sea_input(rules: &Rules, place: &PlaceState, count: usize) -> SettlementInput {
    let def = definition(rules, &place.buildings[0]).unwrap();
    SettlementInput {
        sources: vec![0],
        target_index: def
            .methods
            .iter()
            .position(|method| method.id == "sea_fishing")
            .unwrap(),
        grounds: vec![None; count],
        ore_claims: vec![],
    }
}

#[test]
fn ck627_settlement_slots_match_sequential_buildings_on_one_and_eight_threads() {
    let (rules, place) = job_fixture();
    let before = place.clone();
    let a = sea_input(&rules, &place, 1);
    let b = sea_input(&rules, &place, 2);
    let ore_target = definition(&rules, &place.buildings[0])
        .unwrap()
        .methods
        .iter()
        .position(|method| method.id == "bog_ore_digging")
        .unwrap();
    let ore = SettlementInput {
        sources: vec![0],
        target_index: ore_target,
        grounds: vec![None],
        ore_claims: vec![OreClaim {
            local_pm: 4000,
            cells: vec![],
        }],
    };
    let mut outside = ore.clone();
    outside.ore_claims = vec![OreClaim {
        local_pm: 3000,
        cells: vec![OutsideCell {
            index: 1,
            ore_pm: 1000,
            carry_metres: 1200,
        }],
    }];
    let requests = [
        (&a, true),
        (&b, true),
        (&a, true),
        (&ore, true),
        (&outside, true),
        (&a, true),
        (&a, false),
        (&b, false),
        (&a, false),
    ];
    let first_inputs = [&a, &b, &ore, &outside, &a, &a, &b, &a];
    let expected_slots = [0, 1, 0, 2, 3, 4, 5, 6, 7];
    let expected = first_inputs.map(|input| settle(&rules, &place, input).unwrap());
    assert_ne!(expected[0], expected[1]);
    assert_ne!(expected[2], expected[3]);
    for threads in [1, 8] {
        let mut jobs = SettlementJobs::default();
        let slots = requests.map(|(input, reuse)| plan(&mut jobs, &rules, &place, input, reuse));
        assert_eq!(slots, expected_slots);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let results = pool.install(|| jobs.settle(|input| settle(&rules, &place, input)));
        assert_eq!(results.len(), expected.len());
        for (actual, expected) in results.iter().zip(&expected) {
            assert_eq!(actual.as_ref().unwrap(), expected);
        }
        let mut shared = Vec::new();
        let retained = finish_settlements(
            slots
                .into_iter()
                .enumerate()
                .map(|(index, slot)| (slot, index))
                .collect(),
            results,
            None,
            |slot, index, building| {
                assert_eq!(slot, expected_slots[index]);
                assert_eq!(building.as_ref(), &expected[slot]);
                shared.push(building);
                Ok(())
            },
        );
        assert!(retained.is_none());
        assert!(Rc::ptr_eq(&shared[0], &shared[2]));
        assert!(!Rc::ptr_eq(&shared[0], &shared[5]));
        assert!(!Rc::ptr_eq(&shared[5], &shared[6]));
        assert!(place == before);
    }
}

#[test]
fn ck627_repeated_key_uses_first_inputs_even_when_later_input_is_distinct() {
    let (rules, place) = job_fixture();
    let a = sea_input(&rules, &place, 1);
    let b = sea_input(&rules, &place, 2);
    let def = definition(&rules, &place.buildings[0]).unwrap();
    // A synthetic repeated key with a distinct alternative input witnesses the
    // first-use contract without needing a repeated shipped candidate.
    let key = candidate_key(
        &place.buildings[0],
        def.methods.len(),
        &a.sources,
        a.target_index,
        &a.grounds,
    );
    let mut jobs = SettlementJobs::default();
    assert_eq!(jobs.plan(key.clone(), false, || a.clone()), 0);
    assert_eq!(jobs.plan(key.clone(), false, || b.clone()), 0);
    assert_eq!(jobs.plan(key, true, || b.clone()), 1);
    let results = jobs.settle(|input| settle(&rules, &place, input));
    assert_eq!(
        results,
        [settle(&rules, &place, &a), settle(&rules, &place, &b)]
    );
}

#[test]
fn ck627_settlement_and_later_stage_errors_keep_candidate_order() {
    let (rules, place) = job_fixture();
    let before = place.clone();
    let valid = sea_input(&rules, &place, 1);
    let mut bad_source = valid.clone();
    bad_source.sources = vec![u32::MAX];
    let mut bad_method = valid.clone();
    bad_method.target_index = usize::MAX;
    let source_error = missing_data("switch.level".into(), "a source level has no record");
    let method_error = missing_data("switch.method".into(), "unknown method");
    let enum_error = missing_data("switch.capacity".into(), "zero target size");
    let prep_error = missing_data("test.preparation".into(), "earlier preparation");
    let projection_error = missing_data("test.projection".into(), "earlier projection");
    let mut jobs = SettlementJobs::default();
    let slots = [&valid, &bad_source, &bad_method]
        .map(|input| plan(&mut jobs, &rules, &place, input, true));
    assert_eq!(slots, [0, 1, 2]);
    let settled = rayon::ThreadPoolBuilder::new()
        .num_threads(8)
        .build()
        .unwrap()
        .install(|| jobs.settle(|input| settle(&rules, &place, input)));
    assert_eq!(
        settled,
        [
            settle(&rules, &place, &valid),
            Err(source_error.clone()),
            Err(method_error),
        ]
    );
    let planned = slots
        .into_iter()
        .enumerate()
        .map(|(index, slot)| (slot, index))
        .collect::<Vec<_>>();
    let mut finished = Vec::new();
    let error = finish_settlements(
        planned.clone(),
        settled.clone(),
        Some(enum_error.clone()),
        |_, candidate, _| {
            finished.push(candidate);
            Ok(())
        },
    );
    assert_eq!(finished, [0]);
    assert_eq!(error, Some(source_error.clone()));

    // The later enumeration error survives only if every planned candidate succeeds.
    assert_eq!(
        finish_settlements(
            vec![(0, 0)],
            settled.clone(),
            Some(enum_error.clone()),
            |_, _, _| Ok(())
        ),
        Some(enum_error.clone())
    );

    // Preparation after a successful settlement can fail before the later job errors.
    let error = finish_settlements(
        planned.clone(),
        settled.clone(),
        Some(enum_error.clone()),
        |_, candidate, _| {
            assert_eq!(candidate, 0);
            Err(prep_error.clone())
        },
    );
    assert_eq!(error, Some(prep_error));

    // Projecting the successful prefix must still happen before the retained error
    // is gathered, so an earlier projection or score can win.
    let mut stages = Vec::new();
    let retained = finish_settlements(planned, settled, Some(enum_error), |_, index, _| {
        stages.push(CandidateResults {
            prepared: Ok(index),
            projected: Err::<Option<usize>, _>(projection_error.clone()),
        });
        Ok(())
    });
    assert_eq!(retained, Some(source_error));
    stages.push(CandidateResults {
        prepared: Err(retained.unwrap()),
        projected: Ok(None),
    });
    let error = gather_in_candidate_order(stages, |index, _| Ok(index)).unwrap_err();
    assert_eq!(error, projection_error);
    assert!(place == before);
}
