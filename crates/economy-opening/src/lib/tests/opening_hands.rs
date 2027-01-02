//! CK-815: each level of the start has the people that the place can give it.

use super::*;
use crate::opening_hands::*;
use crate::{
    fixtures::shipped_rules,
    opening_level_selection::{direct_output, opening_level},
};
pub(crate) use ck_economy_production::fixtures::opening_hands::{each_their_own, hands, method};
use ck_sim::exact_ratio::ExactRatio;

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
fn a_level_across_the_water_takes_the_people_its_boat_keeps_busy() {
    let rules = shipped_rules();
    let cutting = method(&rules, "lumber_camp", "woodcutting");
    let mut record = opening_level(0, 0, None, BTreeMap::new()).unwrap();
    (record.boat, record.ore_factor_pm, record.weight_pm) = (Some(0), 400, 1000);
    let level = crew(&mut None, cutting, Some(&record));
    assert_eq!(level.working(cutting), (4, 4));
}
