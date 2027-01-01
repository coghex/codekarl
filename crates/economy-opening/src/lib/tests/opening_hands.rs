//! CK-815: each level of the start has the people that the place can give it.

use super::*;
use crate::opening_hands::*;
use crate::{
    fixtures::shipped_rules,
    make_pop,
    opening_level_selection::{direct_output, opening_level},
};
use ck_sim::exact_ratio::ExactRatio;

/// So many adults of each kind.
pub(crate) fn hands(rules: &Rules, people: &[(&str, u64)]) -> FreeHands {
    let pops = people.iter().map(|(kind, adults)| {
        let mut pop = make_pop(rules, kind, "ulaid", "christianity", 1).unwrap();
        pop.workers = *adults;
        pop
    });
    FreeHands::of(&pops.collect::<Vec<_>>())
}

/// The shipped rules where labourers and monks or nuns do not stand in for each other: each job of their house has its first kind alone.
pub(crate) fn each_their_own() -> Rules {
    let mut rules = shipped_rules();
    let houses = rules.buildings.iter_mut();
    for house in houses.filter(|kind| ["monastery", "nunnery"].contains(&&*kind.id)) {
        for job in house.methods.iter_mut().flat_map(|method| &mut method.jobs) {
            job.pop_types.truncate(1);
        }
    }
    rules
}

pub(crate) fn method<'a>(rules: &'a Rules, kind: &str, id: &str) -> &'a Method {
    let kind = rules.buildings.iter().find(|item| item.id == kind);
    let mut methods = kind.unwrap().methods.iter();
    methods.find(|method| method.id == id).unwrap()
}

/// What is left of 60 units of a good that a level's people make.
fn of_sixty(rules: &Rules, method: &Method, hands: &LevelHands, good: &str) -> u128 {
    let index = rules.goods.iter().position(|item| item.id == good).unwrap();
    let mut output = vec![(index, 60)];
    work_output(rules, method, hands, &mut output);
    output[0].1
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
fn straw_comes_with_the_grain_that_the_field_hands_harvest() {
    let rules = shipped_rules();
    let nunnery = rules.buildings.iter().find(|kind| kind.id == "nunnery");
    let farming = method(&rules, "nunnery", "nunnery_farming");
    let quality = FarmlandQuality::uniform(1000);
    let of = |output: &LevelOutput, good: &str| {
        let mut made = output
            .iter()
            .filter(|(index, _)| rules.goods[*index].id == good);
        made.next().map_or(0, |(_, units)| *units)
    };
    let project = |labourers: u64| {
        let people = [("clergy", 3), ("labourer", labourers)];
        let level = working_crew(&mut Some(hands(&rules, &people)), farming, None).unwrap();
        let ground = Some("pasture");
        let mut output =
            direct_output(&rules, nunnery.unwrap(), farming, ground, &quality).unwrap();
        work_output(&rules, farming, &level, &mut output);
        ["oats", "barley", "straw"].map(|good| of(&output, good))
    };
    assert_eq!(project(0), [0, 0, 0]);
    let [full, part] = [5, 3].map(project);
    assert_eq!([part[0], part[1]], [full[0] * 3 / 5, full[1] * 3 / 5]);
    for [oats, barley, straw] in [full, part] {
        assert!(oats > 0 && barley > 0);
        assert_eq!(straw, (oats * 14_500 + barley * 21_800) * 3 / 50_000);
    }
}

#[test]
fn given_heads_without_room_or_herders_give_nothing() {
    let rules = shipped_rules();
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let farm = farm.unwrap();
    let place = |id: &str| farm.methods.iter().position(|method| method.id == id);
    let heads = vec![40; rules.herd_species.len()];
    let project = |ground: &str, herders: u64| {
        let mut levels = Levels::default();
        for (number, (id, people, ground)) in [
            ("cattle_herding", herders, Some(ground.to_owned())),
            ("milking", 2, None),
        ]
        .into_iter()
        .enumerate()
        {
            let index = place(id).unwrap();
            let record = opening_level(number, index, ground, BTreeMap::new()).unwrap();
            let mut free = Some(hands(&rules, &[("peasant", people)]));
            levels.push(record, crew(&mut free, &farm.methods[index], None));
        }
        let levels = (&levels.records[..], Some(&levels.hands[..]));
        let made = project_herds(&rules, farm, levels, Some(&heads), "ulaid", (768, 10));
        let made = made.unwrap().into_iter();
        made.filter(|units| *units != ExactRatio::ZERO).count()
    };
    assert!(project("pasture", 2) > 0);
    assert_eq!(project("pasture", 0), 0);
    assert_eq!(project("nowhere", 2), 0);
    assert_eq!(project("nowhere", 0), 0);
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

#[test]
fn a_level_across_the_water_takes_the_people_its_boat_keeps_busy() {
    let rules = shipped_rules();
    let cutting = method(&rules, "lumber_camp", "woodcutting");
    let mut record = opening_level(0, 0, None, BTreeMap::new()).unwrap();
    (record.boat, record.ore_factor_pm, record.weight_pm) = (Some(0), 400, 1000);
    let level = crew(&mut None, cutting, Some(&record));
    assert_eq!(level.working(cutting), (4, 4));
}
