//! Who does the work of a house at the start.

use crate::fixtures::opening_hands::{each_their_own, hands, method, rules};
use crate::fixtures::shipped_rules;
use crate::opening_hands::{LevelHands, work_output, working_crew};
use ck_economy::{Method, Rules};

/// What is left of 60 units of a good that a level's people make.
fn of_sixty(rules: &Rules, method: &Method, hands: &LevelHands, good: &str) -> u128 {
    let index = rules.goods.iter().position(|item| item.id == good).unwrap();
    let mut output = vec![(index, 60)];
    work_output(rules, method, hands, &mut output);
    output[0].1
}

#[test]
fn a_houses_level_turns_no_peasant_into_a_labourer() {
    let rules = rules(240);
    let farming = method(&rules, "monastery", "monastic_farming");
    let people = Some(hands(&rules, &[("peasant", 5), ("clergy", 1)]));
    let mut free = people.clone();
    assert_eq!(working_crew(&mut free, farming, None), None);
    assert_eq!(free, people);
}

#[test]
fn a_prior_and_three_field_hands_make_three_fifths() {
    let rules = shipped_rules();
    let farming = method(&rules, "monastery", "monastic_farming");
    let mut free = Some(hands(&rules, &[("labourer", 2), ("clergy", 2)]));
    let level = working_crew(&mut free, farming, None).unwrap();
    assert_eq!((level.jobs[0].filled, level.jobs[1].filled), (1, 3));
    assert_eq!(of_sixty(&rules, farming, &level, "oats"), 36);
    let brewing = method(&rules, "monastery", "brewing");
    assert_eq!(working_crew(&mut free, brewing, None), None);
}

#[test]
fn a_prior_alone_works_no_field_and_stays_free() {
    let rules = shipped_rules();
    let farming = method(&rules, "monastery", "monastic_farming");
    let monk = Some(hands(&rules, &[("clergy", 1)]));
    let mut free = monk.clone();
    assert_eq!(working_crew(&mut free, farming, None), None);
    assert_eq!(free, monk);
}

#[test]
fn nuns_without_field_hands_grow_flax_alone_and_field_hands_without_nuns_none() {
    let made = |rules: &Rules, people: &[(&str, u64)]| {
        let farming = method(rules, "nunnery", "nunnery_farming");
        let level = working_crew(&mut Some(hands(rules, people)), farming, None).unwrap();
        ["flax", "oats", "barley"].map(|good| of_sixty(rules, farming, &level, good))
    };
    let (shipped, apart) = (shipped_rules(), each_their_own());
    let field_hands = [("clergy", 1), ("labourer", 5)];
    for rules in [&shipped, &apart] {
        assert_eq!(made(rules, &[("clergy", 3)]), [60, 0, 0]);
    }
    assert_eq!(made(&apart, &field_hands), [0, 60, 60]);
    // Two of the labourers do the nuns' work before the field has any (CK-821).
    assert_eq!(made(&shipped, &field_hands), [60, 36, 36]);
}

#[test]
fn a_mixed_job_takes_the_monk_and_leaves_the_peasant() {
    let rules = shipped_rules();
    let herding = method(&rules, "monastery", "cattle_herding");
    let mut free = Some(hands(&rules, &[("peasant", 1), ("clergy", 1)]));
    let level = working_crew(&mut free, herding, None).unwrap();
    assert_eq!(level.working(herding), (1, 2));
    assert_eq!(free, Some(hands(&rules, &[("peasant", 1), ("clergy", 0)])));
    free.as_mut().unwrap().give_back(level);
    assert_eq!(free, Some(hands(&rules, &[("peasant", 1), ("clergy", 1)])));
}
