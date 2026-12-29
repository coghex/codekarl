//! Candidate ordering and error precedence across thread pools.

use super::*;

/// CK-543: the march farm with a sea method of one unit, a forest method and an identical twin of it, so a look has seven
/// candidates: five sea counts, then the forest and its twin. A recipe of a burst of hardwood overflows the projection of
/// the candidates that use it; a size of nought stops the preparation at its target.
fn side_by_side_farm(
    forest: Option<u64>,
    twin: Option<u64>,
    twin_size: Option<u32>,
) -> (Rules, PlaceState, LandCounts) {
    let (mut rules, state, mut land) = march();
    land.sea = 1;
    let oats = good_at(&rules, "oats");
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    def.methods[1].size_units = 1;
    let mut copy = def.methods[2].clone();
    copy.id = "twin".into();
    def.methods[3] = copy;
    for (index, burst) in [(2, forest), (3, twin)] {
        if let Some(milli) = burst {
            def.methods[index].producer = Some("peasant_labour".into());
            def.methods[index].recipes = vec![crate::Recipe {
                input_units: 1,
                input_denominator: 1,
                extra_inputs: Vec::new(),
                physical_byproducts: Vec::new(),
                input: crate::RecipeInput::Good("oats".into()),
                work_milli: 1000,
                outputs_milli: BTreeMap::from([("hardwood".to_owned(), milli)]),
                season: None,
            }];
        }
    }
    if let Some(size) = twin_size {
        def.methods[3].size_units = size;
    }
    let mut place = state.places[0].clone();
    place.buildings[0].stock[oats] = 1000;
    (rules, place, land)
}

/// The look of the farm's one building worked on a pool of one thread and on a pool of eight.
fn look_on_both_pools(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
) -> [Result<Look, (String, String)>; 2] {
    let prices = vec![1; rules.goods.len()];
    [1, 8].map(|threads| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                look_in_year_with_test_offers(
                    rules,
                    place,
                    land,
                    0,
                    12,
                    Some(YEAR),
                    &prices,
                    &BTreeMap::new(),
                )
                .map_err(|error| (error.entry, error.problem))
            })
    })
}

const OUTPUT_OVERFLOW: (&str, &str) = ("upkeep.output", "output overflow");

const INVENTORY: (&str, &str) = ("upkeep.daily", "invalid building inventory");

const ZERO_SIZE: (&str, &str) = ("switch.capacity", "zero target size");

fn failed_with(looks: &[Result<Look, (String, String)>; 2], expected: (&str, &str)) {
    for look in looks {
        let error = look.as_ref().expect_err("the look fails");
        assert_eq!((error.0.as_str(), error.1.as_str()), expected);
    }
}

#[test]
fn the_earlier_of_two_tied_candidates_wins_on_one_thread_and_on_many() {
    let (mut rules, place, land) = side_by_side_farm(None, None, None);
    // The hungry people of the place would eat the sea's fish.
    for good in &mut rules.goods {
        good.spoil_ppm = 0;
    }
    crate::tests::homes_keep_none(&mut rules, &["white_fish"]);
    let [one, many] = look_on_both_pools(&rules, &place, &land);
    let (one, many) = (one.unwrap(), many.unwrap());
    assert_eq!(one, many, "the same moves with the same exact scores");
    assert_eq!(
        one.moves
            .iter()
            .map(|entry| entry.method)
            .collect::<Vec<_>>(),
        [1, 1, 1, 1, 1, 2, 3]
    );
    assert_eq!(
        one.moves[5].surplus.cmp(&one.moves[6].surplus),
        Ordering::Equal,
        "the forest and its twin tie exactly"
    );
    assert!(one.moves[5].surplus.positive());
    assert_eq!(one.answer, Some(5), "the earlier of the tie is chosen");
}

#[test]
fn the_error_returned_is_the_first_of_the_candidates_in_their_order() {
    // Two candidates fail in their projection with two different errors; the earlier one's is returned, whichever it is.
    let (rules, place, land) = side_by_side_farm(
        Some(1_000_000_000_000_000_000),
        Some(100_000_000_000_000_000),
        None,
    );
    let before = place.clone();
    failed_with(&look_on_both_pools(&rules, &place, &land), OUTPUT_OVERFLOW);
    assert!(place == before, "the place is as it was");
    let (rules, place, land) = side_by_side_farm(
        Some(100_000_000_000_000_000),
        Some(1_000_000_000_000_000_000),
        None,
    );
    failed_with(&look_on_both_pools(&rules, &place, &land), INVENTORY);
}

#[test]
fn an_earlier_projection_error_is_returned_before_a_later_preparation_error() {
    let (rules, place, land) = side_by_side_farm(Some(1_000_000_000_000_000_000), None, Some(0));
    failed_with(&look_on_both_pools(&rules, &place, &land), OUTPUT_OVERFLOW);
    // With the failures the other way round the preparation error is the earlier one.
    let (rules, place, land) = side_by_side_farm(None, Some(1_000_000_000_000_000_000), Some(0));
    failed_with(&look_on_both_pools(&rules, &place, &land), ZERO_SIZE);
}

fn failure(entry: &str) -> DataError {
    missing_data(entry.into(), "failed")
}

/// Candidates numbered from nought, each with its results made by hand: a mark names the stage at which it fails.
fn staged(marks: &[(Option<&str>, Option<&str>)]) -> Vec<CandidateResults<usize, usize>> {
    marks
        .iter()
        .enumerate()
        .map(|(index, (preparation, projection))| CandidateResults {
            prepared: preparation.map_or(Ok(index), |entry| Err(failure(entry))),
            projected: projection.map_or(Ok(Some(index)), |entry| Err(failure(entry))),
        })
        .collect()
}

fn gathered(
    marks: &[(Option<&str>, Option<&str>)],
    scoring_fails_at: Option<usize>,
) -> Result<Vec<usize>, String> {
    gather_in_candidate_order(staged(marks), |candidate, projection| {
        assert_eq!(projection, Some(candidate));
        if scoring_fails_at == Some(candidate) {
            Err(failure("scoring"))
        } else {
            Ok(candidate)
        }
    })
    .map_err(|error| error.entry)
}

#[test]
fn gathered_candidates_come_out_in_their_order() {
    let ok = (None, None);
    assert_eq!(gathered(&[ok; 5], None), Ok(vec![0, 1, 2, 3, 4]));
}

#[test]
fn an_earlier_projection_error_is_gathered_before_a_later_preparation_error() {
    let ok = (None, None);
    let marks = [
        ok,
        ok,
        (None, Some("projection")),
        ok,
        (Some("preparation"), None),
    ];
    assert_eq!(gathered(&marks, None), Err("projection".into()));
}

#[test]
fn an_earlier_scoring_error_is_gathered_before_a_later_preparation_error() {
    let ok = (None, None);
    let marks = [ok, ok, ok, (Some("preparation"), None)];
    assert_eq!(gathered(&marks, Some(1)), Err("scoring".into()));
}

#[test]
fn one_candidates_earlier_stage_error_is_gathered() {
    let ok = (None, None);
    let marks = [ok, (Some("preparation"), Some("projection")), ok];
    assert_eq!(gathered(&marks, Some(1)), Err("preparation".into()));
    let marks = [ok, (None, Some("projection")), ok];
    assert_eq!(gathered(&marks, Some(1)), Err("projection".into()));
}

#[test]
fn a_later_candidates_error_is_never_gathered_in_place_of_an_earlier_one() {
    let ok = (None, None);
    let marks = [
        ok,
        (None, Some("first")),
        (None, Some("second")),
        (Some("third"), None),
    ];
    assert_eq!(gathered(&marks, Some(2)), Err("first".into()));
    // Candidates after the first failure are not scored.
    let mut scored = Vec::new();
    let result = gather_in_candidate_order(staged(&marks), |candidate, _| {
        scored.push(candidate);
        Ok(candidate)
    });
    assert!(result.is_err());
    assert_eq!(scored, [0]);
}
