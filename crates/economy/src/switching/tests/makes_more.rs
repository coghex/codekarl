//! A move must make something (CK-776 slice 5).

use super::*;

/// One recipe that turns whole units of a good into as many units of another, with no season.
fn turns(input: &str, output: &str) -> crate::Recipe {
    crate::Recipe {
        input: crate::RecipeInput::Good(input.into()),
        input_units: 1,
        input_denominator: 1,
        extra_inputs: Vec::new(),
        physical_byproducts: Vec::new(),
        work_milli: 1000,
        outputs_milli: BTreeMap::from([(output.into(), 1000)]),
        season: None,
    }
}

/// A farm whose one level turns the honey of its store into wax worth less than the honey, so its year is reckoned better
/// without it. Its second work turns barley, of which it has some, into ale in a season that never comes. Its third loses half as much on the honey and
/// makes `oats` a year. A fourth,
/// if it is there, keeps cattle.
fn losing_level(oats: u64, herd: bool) -> (Rules, PlaceState, LandCounts, Vec<u64>) {
    let (mut rules, mut place, land, mut prices) = capacity_review_fixture();
    crate::fixtures::without_byproducts(&mut rules);
    let honey = crate::tests::good_at(&rules, "honey");
    let barley = crate::tests::good_at(&rules, "barley");
    rules.seasons.insert("never".into(), vec![0; 12]);
    let cattle = rules
        .buildings
        .iter()
        .flat_map(|def| &def.methods)
        .find(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap()
        .clone();
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    def.methods[0].recipes = vec![turns("honey", "tallow")];
    for method in &mut def.methods {
        method.annual_output.clear();
        method.made_by.clear();
        method.producer = Some("maker".into());
        method.resource = "none".into();
        method.size_units = 5;
    }
    let mut fields = def.methods[1].clone();
    fields.id = "fields".into();
    fields.annual_output = BTreeMap::from([("oats".into(), oats)]);
    fields.jobs[0].places = 5;
    fields.recipes = vec![crate::Recipe {
        work_milli: 2000,
        ..turns("honey", "tallow")
    }];
    def.methods[1].recipes = vec![crate::Recipe {
        season: Some("never".into()),
        ..turns("barley", "ale")
    }];
    def.methods.push(fields.clone());
    let mut herding = cattle;
    herding.jobs.clone_from(&fields.jobs);
    herding.producer.clone_from(&fields.producer);
    herding.size_units = 5;
    def.methods.extend(herd.then_some(herding));
    let def = def.clone();
    prices[honey] = 10;
    let building = &mut place.buildings[0];
    building.stock[honey] = 1000;
    building.stock[barley] = 10;
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[0] = 1;
    crate::tests::sync_levels(&rules, building);
    test_offers(&def, building);
    (rules, place, land, prices)
}

fn looked(farm: &(Rules, PlaceState, LandCounts, Vec<u64>)) -> Look {
    let (rules, place, land, prices) = farm;
    test_look_in_year(
        rules,
        place,
        land,
        0,
        5,
        Some(768),
        prices,
        &BTreeMap::from([("oats".into(), 100_000)]),
    )
    .unwrap()
}

#[test]
fn a_move_that_makes_nothing_is_listed_and_is_not_the_answer() {
    let look = looked(&losing_level(20, false));
    let nothing = look.moves.iter().position(|entry| entry.method == 1);
    let nothing = &look.moves[nothing.expect("the move is still listed")];
    assert!(nothing.surplus.positive() && !nothing.makes_more);
    let answer = &look.moves[look.answer.unwrap()];
    assert_eq!(answer.method, 2);
    assert!(nothing.surplus.cmp(&answer.surplus).is_gt());
}

#[test]
fn a_level_stays_when_every_passing_move_makes_nothing() {
    let look = looked(&losing_level(0, false));
    assert!(look.moves.iter().all(|entry| !entry.makes_more));
    assert!(look.moves.iter().any(|entry| entry.surplus.positive()));
    assert!(look.answer.is_none());
}

#[test]
fn taking_up_a_herd_is_not_asked_what_it_makes() {
    let look = looked(&losing_level(20, true));
    let herd = look.moves.iter().find(|entry| entry.method == 3).unwrap();
    assert!(herd.makes_more && herd.passes());
    assert_eq!(look.moves[look.answer.unwrap()].method, 3);
}

#[test]
fn a_move_that_makes_more_passes_or_fails_by_its_surplus() {
    for oats in [1, 20, 5000] {
        let look = looked(&losing_level(oats, false));
        let fields = look.moves.iter().find(|entry| entry.method == 2).unwrap();
        assert!(fields.makes_more);
        assert_eq!(fields.passes(), fields.surplus.positive());
    }
}
