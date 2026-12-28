//! CK-715: a place's herds up to its dairy share, each with its milkers, and never at the cost of bread.

use std::collections::BTreeSet;

use super::super::{LandCounts, kept_levels, land_claims, opening_level};
use super::*;
use crate::{BTreeMap, FarmlandQuality, fixtures::shipped, make_pop};

const CATTLE: &str = "cattle_herding";
const NO_NEED: PlaceNeed = PlaceNeed { dairy: 0, food: 0 };

/// The shipped rules with fields, cattle, milkers and butchers alone at every building that has fields. A herd's room is
/// for 20 cattle: the forecast's 70% of it are whole heads.
fn plain() -> Rules {
    let mut rules = shipped();
    for building in &mut rules.buildings {
        if ["farm", "monastery", "demesne"].contains(&building.id.as_str()) {
            building.methods.retain(|method| {
                method.id.ends_with("_farming")
                    || [CATTLE, "milking", "butchering"].contains(&method.id.as_str())
            });
            building.herds.get_mut("cattle").unwrap().maximum = 20;
        }
    }
    rules
}

fn method(rules: &Rules, kind: &str, id: &str) -> usize {
    let building = rules.buildings.iter().find(|item| item.id == kind).unwrap();
    building.methods.iter().position(|m| m.id == id).unwrap()
}

fn opening<'a>(rules: &'a Rules, kind: &'a str, units: u32) -> Opening<'a> {
    Opening {
        kind,
        units,
        building: rules.buildings.iter().find(|item| item.id == kind).unwrap(),
        culture: Some("ulaid".to_owned()),
        calendar: (768, 10),
        reserved_horse: None,
        excluded_species: BTreeSet::new(),
    }
}

fn herd(rules: &Rules, kind: &str, id: &str, companions: &[&str]) -> HerdLevel {
    HerdLevel {
        method: method(rules, kind, id),
        ground: Some("pasture".to_owned()),
        companions: companions
            .iter()
            .map(|id| method(rules, kind, id))
            .collect(),
    }
}

fn kept(herds: Vec<HerdLevel>) -> KeptLevels {
    KeptLevels {
        herds,
        shearing: false,
    }
}

/// Runs `check` with a place of ample pasture whose households are ten peasants.
fn at_a_place<T>(rules: &Rules, check: impl FnOnce(&Ground, &StartDemand) -> T) -> T {
    at_a_place_of(rules, 10, check)
}

/// As `at_a_place`, with `people` peasants.
fn at_a_place_of<T>(
    rules: &Rules,
    people: u64,
    check: impl FnOnce(&Ground, &StartDemand) -> T,
) -> T {
    let mut land = LandCounts {
        land_cells: [("pasture".to_owned(), 1000)].into(),
        fertility_pm: [("pasture".to_owned(), 1_000_000)].into(),
        fertile_cells: 1000,
        fertile_cells_by_terrain: [("pasture".to_owned(), 1000)].into(),
        ..Default::default()
    };
    let mut budget = land_claims::LandBudget::new(&land);
    let pops = [make_pop(rules, "peasant", "ulaid", "christianity", people).unwrap()];
    let demand = StartDemand::with_fuel_climate(rules, &pops, 365, 0, 530_000).unwrap();
    let ground = Ground {
        land: &mut land,
        sea: 0,
        budget: Some(&mut budget),
        free: None,
    };
    check(&ground, &demand)
}

/// Herds of `per_mille` of their room; the forecast has them at 700.
fn herds_at(
    rules: &Rules,
    per_mille: u64,
) -> impl Fn(&Opening, &BuildingAssignment) -> Result<Vec<u64>, DataError> {
    move |opening, placed| {
        let heads = |(species, grazing): (&crate::HerdSpecies, &u64)| {
            let room = opening.building.herds.get(&species.animal);
            grazing * room.map_or(0, |room| room.maximum) * per_mille / 1_000_000
        };
        let grazing = &placed.herd_grazing_sums;
        Ok(rules.herd_species.iter().zip(grazing).map(heads).collect())
    }
}

fn chosen(
    rules: &Rules,
    openings: &[Opening],
    need: &PlaceNeed,
    before: Vec<KeptLevels>,
) -> Vec<KeptLevels> {
    chosen_of(rules, openings, need, &herds_at(rules, 700), before)
}

fn chosen_of(
    rules: &Rules,
    openings: &[Opening],
    need: &PlaceNeed,
    herds: &HerdsOf,
    before: Vec<KeptLevels>,
) -> Vec<KeptLevels> {
    at_a_place(rules, |ground, demand| {
        let quality = FarmlandQuality::uniform(1000);
        with_dairy_herds(
            rules, openings, ground, demand, &quality, need, herds, before,
        )
        .unwrap()
    })
}

/// Everything the place makes in a year with `levels`: what people who need far more than that eat of it.
fn made(rules: &Rules, openings: &[Opening], levels: &[KeptLevels]) -> u128 {
    division(rules, openings, 1 << 60, levels).food
}

/// The division of the place with `levels`, its need that of `households` and the demesne's labourers.
fn division(
    rules: &Rules,
    openings: &[Opening],
    households: u128,
    levels: &[KeptLevels],
) -> Division {
    division_of(rules, openings, households, &herds_at(rules, 700), levels)
}

fn division_of(
    rules: &Rules,
    openings: &[Opening],
    households: u128,
    herds: &HerdsOf,
    levels: &[KeptLevels],
) -> Division {
    division_counting(rules, openings, households, herds, levels, (10, false))
}

/// As `division_of`, the kept herds' food counted by the month if `by_month`, as the trials never count it.
fn division_counting(
    rules: &Rules,
    openings: &[Opening],
    households: u128,
    herds: &HerdsOf,
    levels: &[KeptLevels],
    (people, by_month): (u64, bool),
) -> Division {
    // As the herds are chosen: the meat of an animal that is milked or shorn does not count (CK-724).
    let choosing = buildings_for_choosing(rules, openings);
    let openings = &openings_with(openings, &choosing)[..];
    at_a_place_of(rules, people, |ground, demand| {
        let mut demand = demand.clone();
        if by_month {
            demand.count_herds_by_month();
        }
        Place {
            rules,
            openings,
            ground,
            demand: &demand,
            quality_pm: &FarmlandQuality::uniform(1000),
            need: &PlaceNeed {
                dairy: 0,
                food: households,
            },
            herds,
        }
        .division(levels)
        .unwrap()
    })
}

/// The yearly milk of a building with `herds` herds, each with milkers.
fn milk(rules: &Rules, kind: &str, herds: usize) -> u128 {
    let opening = opening(rules, kind, 100);
    let quality = FarmlandQuality::uniform(1000);
    let records = (0..herds)
        .flat_map(|_| [CATTLE, "milking"])
        .enumerate()
        .map(|(number, id)| {
            let ground = (id == CATTLE).then(|| "pasture".to_owned());
            opening_level(number, method(rules, kind, id), ground, BTreeMap::new()).unwrap()
        })
        .collect::<Vec<_>>();
    milk_of(&opening.site(rules, &quality), &records).unwrap()
}

fn count(rules: &Rules, kind: &str, id: &str, kept: &KeptLevels) -> usize {
    let wanted = method(rules, kind, id);
    kept.herds
        .iter()
        .flat_map(|level| std::iter::once(&level.method).chain(&level.companions))
        .filter(|method| **method == wanted)
        .count()
}

/// The cattle herds of each building.
fn herds(rules: &Rules, openings: &[Opening], kept: &[KeptLevels]) -> Vec<usize> {
    let cattle = |(opening, kept): (&Opening, _)| count(rules, opening.kind, CATTLE, kept);
    openings.iter().zip(kept).map(cattle).collect()
}

#[test]
fn every_kept_herd_has_its_milkers_while_units_last() {
    let rules = shipped();
    let milkers = |units: u32, herds: Vec<HerdLevel>| {
        let openings = [opening(&rules, "farm", units)];
        let after = chosen(&rules, &openings, &NO_NEED, vec![kept(herds)]);
        count(&rules, "farm", "milking", &after[0])
    };
    let cattle = |companions: &[&str]| herd(&rules, "farm", CATTLE, companions);
    let three = || vec![cattle(&["milking"]), cattle(&[]), cattle(&[])];
    assert_eq!(milkers(100, three()), 3);
    // Three herds and a milking level use four units: the fifth is the last.
    assert_eq!(milkers(5, three()), 2);
    // A milking level that came with the sheep is one of them.
    let sheep = herd(&rules, "farm", "sheep_herding", &["milking"]);
    assert_eq!(milkers(100, vec![sheep, cattle(&[]), cattle(&[])]), 2);
}

#[test]
fn the_milkers_of_a_kept_herd_are_not_kept_at_the_cost_of_bread() {
    let mut rules = plain();
    let today = |rules: &Rules| {
        vec![kept(vec![
            herd(rules, "farm", CATTLE, &["milking"]),
            herd(rules, "farm", CATTLE, &[]),
        ])]
    };
    // Two herds and a milking level leave 20 units for four fields; with a second milking level there are three.
    let after = |rules: &Rules, food: u128| {
        let openings = [opening(rules, "farm", 23)];
        let need = PlaceNeed {
            dairy: 10 * milk(rules, "farm", 1),
            food,
        };
        chosen(rules, &openings, &need, today(rules))
    };
    let food = |rules: &Rules| {
        let openings = [opening(rules, "farm", 23)];
        let mut with = today(rules);
        with[0].herds[1] = herd(rules, "farm", CATTLE, &["milking"]);
        [today(rules), with].map(|levels| made(rules, &openings, &levels))
    };
    let [before, with] = food(&rules);
    assert!(with < before);
    // It makes just its need: the milkers are not kept, and no herd comes either.
    let levels = after(&rules, before);
    assert_eq!(levels[0].herds, today(&rules)[0].herds);
    // It is short, and would be by more.
    let levels = after(&rules, 2 * before);
    assert_eq!(levels[0].herds, today(&rules)[0].herds);
    // It is short, and a herd's milk is worth more than the field in every month, the harvest's too: short by less.
    let cow_milk = rules.goods.iter_mut().find(|good| good.id == "cow_milk");
    cow_milk.unwrap().kcal *= 200;
    let [before, with] = food(&rules);
    assert!(with > before);
    let levels = after(&rules, 100 * with);
    assert!(count(&rules, "farm", "milking", &levels[0]) >= 2);
    assert_eq!(levels[0].herds[1].companions.len(), 1);
}

#[test]
fn a_people_that_does_not_milk_cattle_gets_no_milkers_and_no_more_herds() {
    let mut rules = plain();
    let need = PlaceNeed {
        dairy: 3 * milk(&rules, "farm", 1),
        food: 0,
    };
    let before = || vec![kept(vec![herd(&rules, "farm", CATTLE, &[])])];
    let openings = [opening(&rules, "farm", 50)];
    assert_eq!(
        herds(
            &rules,
            &openings,
            &chosen(&rules, &openings, &need, before())
        ),
        [3]
    );
    let today = before();
    rules.peoples.milked_species.clear();
    for culture in &mut rules.peoples.cultures {
        culture.milked_species = None;
    }
    let openings = [opening(&rules, "farm", 50)];
    let after = chosen(&rules, &openings, &need, today.clone());
    assert_eq!(after[0].herds, today[0].herds);
}

#[test]
fn herds_are_added_up_to_the_dairy_share() {
    let rules = plain();
    let openings = [opening(&rules, "farm", 50)];
    let one = milk(&rules, "farm", 1);
    let need = PlaceNeed {
        dairy: 2 * one + 1,
        food: 0,
    };
    let after = chosen(&rules, &openings, &need, vec![kept(Vec::new())]);
    assert_eq!(herds(&rules, &openings, &after), [3]);
    assert_eq!(count(&rules, "farm", "milking", &after[0]), 3);
    assert!(milk(&rules, "farm", 3) >= need.dairy && milk(&rules, "farm", 2) < need.dairy);
}

#[test]
fn a_herd_chosen_for_its_milk_brings_milkers_and_no_butcher() {
    let mut rules = plain();
    // However much its beef is worth, a herd is not kept for it (CK-724).
    let beef = rules.goods.iter_mut().find(|good| good.id == "beef");
    beef.unwrap().base_price *= 10;
    let need = PlaceNeed { dairy: 1, food: 0 };
    for (units, herds) in [(1, 0), (2, 1), (3, 1)] {
        let openings = [opening(&rules, "farm", units)];
        let after = &chosen(&rules, &openings, &need, vec![kept(Vec::new())])[0];
        let levels = |id| count(&rules, "farm", id, after);
        assert_eq!(
            (levels(CATTLE), levels("milking"), levels("butchering")),
            (herds, herds, 0),
            "{units} units"
        );
    }
}

#[test]
fn a_herd_that_costs_the_place_its_bread_is_not_kept() {
    let rules = plain();
    // Two fields, and a kept herd that gets its milkers.
    let openings = [opening(&rules, "farm", 12)];
    let today = kept(vec![herd(&rules, "farm", CATTLE, &["milking"])]);
    let need = PlaceNeed {
        dairy: 10 * milk(&rules, "farm", 1),
        food: made(&rules, &openings, std::slice::from_ref(&today)),
    };
    let without_milkers = kept(vec![herd(&rules, "farm", CATTLE, &[])]);
    let after = chosen(&rules, &openings, &need, vec![without_milkers.clone()]);
    assert_eq!(after[0].herds, today.herds);
    // With a field's food to spare it is.
    let spare = PlaceNeed {
        food: need.food / 2,
        ..need
    };
    let after = chosen(&rules, &openings, &spare, vec![without_milkers]);
    assert_eq!(herds(&rules, &openings, &after), [3]);
}

#[test]
fn a_short_place_keeps_a_herd_only_if_it_is_short_by_less() {
    let rules = plain();
    let need = PlaceNeed {
        dairy: 10 * milk(&rules, "farm", 1),
        food: 1_000_000_000,
    };
    // Seven units: a field, and two units no field can use. Five units: the herd takes the field's room.
    for (units, expected) in [(7, [1]), (5, [0])] {
        let openings = [opening(&rules, "farm", units)];
        let after = chosen(&rules, &openings, &need, vec![kept(Vec::new())]);
        assert_eq!(herds(&rules, &openings, &after), expected, "{units} units");
    }
}

/// The plain rules, with a herd's milk worth three times what one field makes, all of it grain, and that field's food.
fn rich_milk() -> (Rules, u128) {
    let mut rules = plain();
    let openings = [opening(&rules, "farm", 5)];
    let field = made(&rules, &openings, &[KeptLevels::default()]);
    drop(openings);
    assert!(field > 0);
    let kcal = 3 * field / milk(&rules, "farm", 1) + 1;
    let cow_milk = rules.goods.iter_mut().find(|good| good.id == "cow_milk");
    cow_milk.unwrap().kcal *= u64::try_from(kcal).unwrap();
    (rules, field)
}

/// A farm whose people need two fields' food and more milk than one herd gives: how short it is with one herd and with two,
/// and the herds it keeps. In 7 units the second herd takes the room of the only field, and in 12 that of one of two.
fn second_herd(rules: &Rules, field: u128, units: u32) -> ([u128; 2], usize) {
    let openings = [opening(rules, "farm", units)];
    // The need of whole people, as in play: its twelve months add up to it.
    let food = 2 * field / YEAR_KCAL * YEAR_KCAL;
    assert!(food > field);
    let need = PlaceNeed {
        dairy: 2 * milk(rules, "farm", 1),
        food,
    };
    let one_herd = || herd(rules, "farm", CATTLE, &["milking"]);
    let levels = [1, 2].map(|herds| vec![kept((0..herds).map(|_| one_herd()).collect())]);
    let short = levels
        .clone()
        .map(|levels| division(rules, &openings, food, &levels).short());
    let chosen = chosen(rules, &openings, &need, levels[0].clone());
    (short, chosen[0].herds.len())
}

#[test]
fn a_herd_whose_food_people_cannot_hold_does_not_take_the_field() {
    let (mut rules, field) = rich_milk();
    let seaweed = rules.goods.iter().find(|good| good.id == "seaweed");
    let spoils = seaweed.unwrap().spoil_ppm;
    let mut second = |days: u64| {
        let cow_milk = rules.goods.iter_mut().find(|good| good.id == "cow_milk");
        let cow_milk = cow_milk.unwrap();
        // It keeps, and a person may hold so many days of it.
        cow_milk.spoil_ppm = spoils;
        cow_milk.pop_limit_milli = days * 2400 * 1000 / cow_milk.kcal;
        assert!(cow_milk.pop_limit_milli > 0);
        second_herd(&rules, field, 7)
    };
    // By the year's kcal the second herd brings three times what the field did, by what may be held nothing.
    let ([before, with], herds) = second(4);
    assert!(0 < before && before < with);
    assert_eq!(herds, 1);
    // Of a food that may be held for a year, it is enough without the field.
    let ([_, with], herds) = second(400);
    assert_eq!((with, herds), (0, 2));
}

#[test]
fn fresh_food_counts_in_the_month_it_comes_and_no_further() {
    let (mut rules, field) = rich_milk();
    let year = |rules: &Rules, herds: usize| milk(rules, "farm", herds);
    // It is the only field: more kcal in the year, but not in the winter.
    let ([before, with], herds) = second_herd(&rules, field, 7);
    assert!(before == 0 && with > 0);
    assert_eq!(herds, 1);
    // The grain of a second field fills the winter.
    let ([before, with], herds) = second_herd(&rules, field, 12);
    assert!(before == 0 && with == 0);
    assert_eq!(herds, 2);
    // The same milk evenly through the year is enough without a field.
    let seasonal = rules.seasons["cow_milk"].clone();
    let even = [85, 77, 85, 82, 85, 82, 85, 85, 82, 85, 82, 85];
    rules.seasons.insert("cow_milk".to_owned(), even.into());
    let ([before, with], herds) = second_herd(&rules, field, 7);
    assert!(before == 0 && with == 0);
    assert_eq!(herds, 2);
    rules.seasons.insert("cow_milk".to_owned(), seasonal);
    // All the milk comes in June, and one herd's fills it: a second adds nothing where the place is short.
    let mut june = vec![0; 12];
    june[5] = 1000;
    rules.seasons.insert("cow_milk".to_owned(), june);
    let openings = [opening(&rules, "farm", 4)];
    let need = PlaceNeed {
        dairy: 2 * year(&rules, 1),
        food: 12 * year(&rules, 1),
    };
    let one = vec![kept(vec![herd(&rules, "farm", CATTLE, &["milking"])])];
    assert_eq!(chosen(&rules, &openings, &need, one)[0].herds.len(), 1);
}

/// The plain rules with pigs that graze on pasture.
fn with_pigs() -> Rules {
    let mut rules = plain();
    let shipped = shipped();
    let farm = |rules: &Rules| rules.buildings.iter().position(|item| item.id == "farm");
    let pigs = &shipped.buildings[farm(&shipped).unwrap()].methods;
    let mut pigs = pigs[method(&shipped, "farm", "pig_keeping")].clone();
    pigs.herding_terrain = vec!["pasture".to_owned()];
    let index = farm(&rules).unwrap();
    rules.buildings[index].methods.push(pigs);
    let pasture = rules.grazing.get_mut("pasture").unwrap();
    pasture.insert("pigs".to_owned(), 1000);
    rules
}

#[test]
fn the_forecast_takes_the_herds_it_is_given() {
    let rules = with_pigs();
    let opening = opening(&rules, "farm", 10);
    let records = ["mixed_farming", "pig_keeping", "pig_keeping", "butchering"]
        .iter()
        .enumerate()
        .map(|(number, id)| {
            let ground = (*id != "butchering").then(|| "pasture".to_owned());
            opening_level(number, method(&rules, "farm", id), ground, BTreeMap::new()).unwrap()
        })
        .collect::<Vec<_>>();
    let output = |pigs: Option<u64>| {
        let kind = |species: &crate::HerdSpecies| species.animal == "pigs";
        let herds = pigs.map(|pigs| {
            let heads = |species| if kind(species) { pigs } else { 0 };
            rules.herd_species.iter().map(heads).collect::<Vec<_>>()
        });
        let mut output = opening_output_of_herds(
            &rules,
            opening.building,
            &records,
            herds.as_deref(),
            opening.culture.as_deref(),
            opening.calendar,
            &FarmlandQuality::uniform(1000),
        )
        .unwrap();
        // A slaughtered pig gives pork and bone (CK-802).
        let pork = output.remove("pork").unwrap_or(0);
        let bone = output.remove("bone").unwrap_or(0);
        (pork, bone, output)
    };
    // Two levels at 70% of a room for 60 are 84 pigs.
    let (pork, bone, others) = output(None);
    assert!(pork > 0 && bone > 0);
    assert_eq!(output(Some(84)), (pork, bone, others.clone()));
    let (fewer, less, same) = output(Some(40));
    assert!((fewer * 84).abs_diff(pork * 40) <= 84, "{fewer} {pork}");
    assert!((less * 84).abs_diff(bone * 40) <= 84, "{less} {bone}");
    assert_eq!(same, others);
    assert_eq!(output(Some(0)), (0, 0, others));
}

#[test]
fn the_bread_is_counted_with_the_herds_that_are_drawn() {
    let mut rules = with_pigs();
    let openings = [opening(&rules, "farm", 9)];
    let one_herd = |rules: &Rules| herd(rules, "farm", CATTLE, &["milking"]);
    let levels = |rules: &Rules, herds: usize| {
        let mut levels = vec![herd(rules, "farm", "pig_keeping", &["butchering"])];
        levels.extend((0..herds).map(|_| one_herd(rules)));
        vec![kept(levels)]
    };
    // A level of pigs with its butcher and a cattle herd with its milker leave room for one field, two herds for none.
    // Pork is most of what the farm makes.
    let all = made(&rules, &openings, &levels(&rules, 1));
    let none = 1 << 60;
    let no_pigs = division_of(
        &rules,
        &openings,
        none,
        &|opening, placed| {
            let mut heads = herds_at(&rules, 700)(opening, placed)?;
            let pigs = rules
                .herd_species
                .iter()
                .position(|species| species.animal == "pigs");
            heads[pigs.unwrap()] = 0;
            Ok(heads)
        },
        &levels(&rules, 1),
    );
    let scale = u64::try_from(3 * (no_pigs.food / (all - no_pigs.food) + 1)).unwrap();
    drop(openings);
    let pork = rules.goods.iter_mut().find(|good| good.id == "pork");
    pork.unwrap().kcal *= scale;
    let openings = [opening(&rules, "farm", 9)];
    // The people need what the forecast's pigs make, month by month: a second cattle herd may take the field.
    let pork = made(&rules, &openings, &levels(&rules, 1)) - no_pigs.food;
    let with = made(&rules, &openings, &levels(&rules, 2));
    assert!(with < made(&rules, &openings, &levels(&rules, 1)));
    let need = PlaceNeed {
        dairy: 2 * milk(&rules, "farm", 1),
        food: pork / YEAR_KCAL * YEAR_KCAL,
    };
    let third = herds_at(&rules, 333);
    let after = |herds: &HerdsOf| {
        let chosen = chosen_of(&rules, &openings, &need, herds, levels(&rules, 1));
        count(&rules, "farm", CATTLE, &chosen[0])
    };
    assert_eq!(after(&herds_at(&rules, 700)), 2);
    // With a third of the room the place is short already, and shorter without the field.
    let short = |herds| {
        let levels = levels(&rules, herds);
        division_of(&rules, &openings, need.food, &third, &levels).short()
    };
    assert!(0 < short(1) && short(1) < short(2));
    assert_eq!(after(&third), 1);
}

#[test]
fn the_herds_of_the_bread_test_are_those_of_the_opening() {
    let rules = with_pigs();
    let openings = [opening(&rules, "farm", 13)];
    let levels = [kept(vec![
        herd(&rules, "farm", "pig_keeping", &["butchering"]),
        herd(&rules, "farm", CATTLE, &["milking"]),
        herd(&rules, "farm", CATTLE, &["milking"]),
    ])];
    let draw = |counts: &[u32], grazing: &[u64]| {
        let farm = openings[0].building;
        crate::opening_herds(&rules, counts, farm, grazing, 768, "tara", 0, false)
    };
    // One level of pigs and two of cattle, all on the best pasture.
    let farm = openings[0].building;
    let of = |animal: &str| {
        let herding = |method: &&HerdLevel| farm.methods[method.method].herding.as_deref();
        let levels = levels[0]
            .herds
            .iter()
            .filter(|level| herding(level) == Some(animal));
        u64::try_from(levels.count()).unwrap() * u64::from(rules.grazing["pasture"][animal])
    };
    let mut counts = vec![0; farm.methods.len()];
    counts[method(&rules, "farm", CATTLE)] = 2;
    counts[method(&rules, "farm", "pig_keeping")] = 1;
    let species = rules.herd_species.iter();
    let grazing = species
        .map(|species| of(&species.animal))
        .collect::<Vec<_>>();
    let expected = draw(&counts, &grazing).unwrap();
    assert!(expected.iter().any(|heads| *heads > 0));
    let seen = std::cell::RefCell::new(Vec::new());
    let opening_draw = |_: &Opening, placed: &BuildingAssignment| {
        let heads = draw(&placed.method_levels, &placed.herd_grazing_sums)?;
        seen.borrow_mut().push(heads.clone());
        Ok(heads)
    };
    let drawn = division_of(&rules, &openings, 1 << 60, &opening_draw, &levels);
    assert_eq!(*seen.borrow(), std::slice::from_ref(&expected));
    let given = |_: &Opening, _: &BuildingAssignment| Ok(expected.clone());
    let same = division_of(&rules, &openings, 1 << 60, &given, &levels);
    assert_eq!(drawn.food, same.food);
}

#[test]
fn each_division_is_held_against_its_own_need() {
    // Two units of a demesne's herd and milkers bring four labourers' places.
    let rules = plain();
    let openings = [opening(&rules, "demesne", 7)];
    let with = kept(vec![herd(&rules, "demesne", CATTLE, &["milking"])]);
    let heads = |workers| crate::labourer_household_heads(&rules, workers).unwrap();
    let need = |levels: KeptLevels| division(&rules, &openings, 5 * YEAR_KCAL, &[levels]).need;
    assert_eq!(need(kept(Vec::new())), u128::from(5 + heads(4)) * YEAR_KCAL);
    assert_eq!(need(with), u128::from(5 + heads(8)) * YEAR_KCAL);
}

#[test]
fn the_nobles_and_the_demesnes_labourers_eat_of_the_bread() {
    let rules = plain();
    let none = || kept(Vec::new());
    let one = || kept(vec![herd(&rules, "farm", CATTLE, &["milking"])]);
    let farm = [opening(&rules, "farm", 10)];
    let seat = [opening(&rules, "demesne", 5), opening(&rules, "farm", 10)];
    let dairy = milk(&rules, "farm", 1);
    // The households eat what the farm alone makes with the herd.
    let households = made(&rules, &farm, &[one()]);
    let need = PlaceNeed {
        dairy,
        food: households,
    };
    assert_eq!(
        herds(&rules, &farm, &chosen(&rules, &farm, &need, vec![none()])),
        [1]
    );
    // The seat makes its need to the last kcal without the herd: over the need of its households alone with it, and
    // under the need of everybody.
    let before = division(&rules, &seat, households, &[none(), none()]);
    let nobles = made(&rules, &seat, &[none(), none()]) - before.need;
    let need = PlaceNeed {
        dairy,
        food: households + nobles,
    };
    assert!(nobles > 0);
    assert!(made(&rules, &seat, &[none(), one()]) > households);
    let after = chosen(&rules, &seat, &need, vec![none(), none()]);
    assert_eq!(herds(&rules, &seat, &after), [0, 0]);
    // Were the nobles not counted, it would be kept.
    let need = PlaceNeed {
        dairy,
        food: households,
    };
    let after = chosen(&rules, &seat, &need, vec![none(), none()]);
    assert_eq!(herds(&rules, &seat, &after), [0, 1]);
}

#[test]
fn a_building_takes_its_part_and_the_rest_goes_where_the_most_units_are_free() {
    let rules = plain();
    let openings = [opening(&rules, "monastery", 5), opening(&rules, "farm", 45)];
    let one = milk(&rules, "farm", 1);
    assert_eq!(milk(&rules, "monastery", 1), one);
    // Half a herd, one herd, and a herd and a half that leaves its second to the building of 45.
    for (tenths, expected) in [(50, [0, 5]), (100, [1, 9]), (15, [0, 2])] {
        let need = PlaceNeed {
            dairy: one * tenths / 10,
            food: 0,
        };
        let before = vec![kept(Vec::new()), kept(Vec::new())];
        let after = chosen(&rules, &openings, &need, before);
        assert_eq!(
            herds(&rules, &openings, &after),
            expected,
            "{tenths} tenths"
        );
    }
}

#[test]
fn the_sheep_and_pigs_are_as_the_first_placing_keeps_them() {
    let rules = shipped();
    let openings = [opening(&rules, "farm", 100)];
    let today = at_a_place(&rules, |ground, demand| {
        let quality = FarmlandQuality::uniform(1000);
        let no_heads = |_: &Opening, _: &_| Ok(vec![0; rules.herd_species.len()]);
        kept_levels(&rules, &openings, ground, demand, &quality, no_heads).unwrap()
    });
    let need = PlaceNeed {
        dairy: milk(&rules, "farm", 1) * 6,
        food: 0,
    };
    let after = chosen(&rules, &openings, &need, today.clone());
    let others = |kept: &KeptLevels| {
        let cattle = method(&rules, "farm", CATTLE);
        let other = |level: &&HerdLevel| level.method != cattle;
        kept.herds.iter().filter(other).cloned().collect::<Vec<_>>()
    };
    assert!(!others(&today[0]).is_empty());
    assert_eq!(others(&after[0]), others(&today[0]));
    assert!(herds(&rules, &openings, &after) > herds(&rules, &openings, &today));
    assert_eq!(after[0].shearing, today[0].shearing);
    // Without a dairy share the herds stay too.
    let unchanged = chosen(&rules, &openings, &NO_NEED, today.clone());
    assert_eq!(
        herds(&rules, &openings, &unchanged),
        herds(&rules, &openings, &today)
    );
}

#[test]
fn the_dairy_share_is_that_of_the_households_and_the_bread_is_for_the_nobles_too() {
    let rules = shipped();
    let pop = |kind, people| make_pop(&rules, kind, "ulaid", "christianity", people).unwrap();
    let need = PlaceNeed::of(&rules, &[pop("peasant", 10), pop("clergy", 5)], 40);
    // A fifth of 15 people's 876,000 kcal a year, and the whole of 55 people's.
    assert_eq!(need.dairy, 2_628_000);
    assert_eq!(need.food, 48_180_000);
}

/// The levels the first placing keeps at a farm of `units`.
fn first_placing(rules: &Rules, units: u32) -> KeptLevels {
    let openings = [opening(rules, "farm", units)];
    at_a_place(rules, |ground, demand| {
        let quality = FarmlandQuality::uniform(1000);
        let no_heads = |_: &Opening, _: &_| Ok(vec![0; rules.herd_species.len()]);
        kept_levels(rules, &openings, ground, demand, &quality, no_heads)
            .unwrap()
            .remove(0)
    })
}

/// A farm of `units` after the second placing, its kept levels `kept`.
fn second_placing(rules: &Rules, units: u32, kept: KeptLevels) -> BuildingAssignment {
    second_placing_counting(rules, units, kept, (10, false))
}

/// As `second_placing`, the kept herds' food counted by the month if `by_month`, as in the real placing.
fn second_placing_counting(
    rules: &Rules,
    units: u32,
    kept: KeptLevels,
    (people, by_month): (u64, bool),
) -> BuildingAssignment {
    let openings = [opening(rules, "farm", units)];
    at_a_place_of(rules, people, |ground, demand| {
        let quality = FarmlandQuality::uniform(1000);
        let mut land = ground.land.clone();
        let mut budget = budget_copy(ground);
        let mut ground = Ground {
            land: &mut land,
            sea: 0,
            budget: budget.as_mut(),
            free: None,
        };
        let mut demand = demand.clone();
        if by_month {
            demand.count_herds_by_month();
        }
        divide_place(
            rules,
            &openings,
            vec![kept],
            &mut ground,
            &mut demand,
            &quality,
        )
        .unwrap()
        .remove(0)
        .finish(&openings[0].site(rules, &quality))
        .unwrap()
    })
}

#[test]
fn ck724_the_first_placing_keeps_the_same_herds_with_tallow_as_without_it() {
    for (rules, butchers) in [(plain(), false), (with_pigs(), true)] {
        let mut without = rules.clone();
        for method in without.buildings.iter_mut().flat_map(|b| &mut b.methods) {
            for recipe in &mut method.recipes {
                recipe.outputs_milli.remove("tallow");
            }
        }
        for units in [20, 40, 60] {
            let with_tallow = first_placing(&rules, units);
            assert!(
                count(&rules, "farm", CATTLE, &with_tallow) > 0,
                "{units} units"
            );
            assert_eq!(with_tallow.herds, first_placing(&without, units).herds);
            let cattle = method(&rules, "farm", CATTLE);
            let butcher = method(&rules, "farm", "butchering");
            assert!(
                with_tallow
                    .herds
                    .iter()
                    .all(|level| level.method != cattle || !level.companions.contains(&butcher))
            );
            assert_eq!(
                count(&rules, "farm", "butchering", &with_tallow) > 0,
                butchers,
                "{units} units"
            );
        }
    }
}

#[test]
fn ck724_a_pig_herd_brings_its_butcher_and_that_one_takes_the_cattle_too() {
    let rules = with_pigs();
    let herds = vec![
        herd(&rules, "farm", CATTLE, &["milking"]),
        herd(&rules, "farm", "pig_keeping", &["butchering"]),
    ];
    let placed = second_placing(&rules, 4, kept(herds));
    let butcher = method(&rules, "farm", "butchering");
    assert_eq!(placed.method_levels[butcher], 1);
    for good in ["pork", "beef", "hides", "tallow"] {
        assert!(
            placed.output.get(good).is_some_and(|made| *made > 0),
            "{good}"
        );
    }
}

#[test]
fn ck724_a_butcher_for_cattle_is_judged_in_the_second_placing() {
    let rules = plain();
    let butcher = method(&rules, "farm", "butchering");
    let herd = || kept(vec![herd(&rules, "farm", CATTLE, &["milking"])]);
    // No unit is left, one is left, and five are left, which a field takes.
    for (units, butchers, fields) in [(2, 0, 0), (3, 1, 0), (7, 0, 1)] {
        let placed = second_placing(&rules, units, herd());
        assert_eq!(placed.method_levels[butcher], butchers, "{units} units");
        let farming = |index: &usize| rules.buildings[0].methods[*index].id.ends_with("_farming");
        let grown = (0..placed.method_levels.len()).filter(farming);
        let grown = grown.map(|index| placed.method_levels[index]).sum::<u32>();
        assert_eq!(grown, fields, "{units} units");
    }
    // Without a herd there is nothing to butcher.
    let placed = second_placing(&rules, 1, kept(Vec::new()));
    assert_eq!(placed.method_levels[butcher], 0);
}

/// The levels of a kind of work in a placed farm.
fn levels_of(rules: &Rules, placed: &BuildingAssignment, id: &str) -> u32 {
    placed.method_levels[method(rules, "farm", id)]
}

#[test]
fn ck779_a_field_takes_the_units_an_order_took() {
    // Cattle whose milk is three fields' food, and ninety people: counted whole, it is enough beside one field, and the
    // butcher is taken for the beef that is ordered. By the month it is not, and a second field takes the units.
    let (rules, _) = rich_milk();
    let placed = |by_month| {
        let herd = kept(vec![herd(&rules, "farm", CATTLE, &["milking"])]);
        let placed = second_placing_counting(&rules, 12, herd, (90, by_month));
        assert_eq!(levels_of(&rules, &placed, CATTLE), 1);
        assert_eq!(levels_of(&rules, &placed, "milking"), 1);
        let beef = placed.output.get("beef").copied().unwrap_or(0) > 0;
        let field = levels_of(&rules, &placed, "mixed_farming");
        (field, levels_of(&rules, &placed, "butchering"), beef)
    };
    assert_eq!(placed(false), (1, 1, true));
    assert_eq!(placed(true), (2, 0, false));
}

#[test]
fn ck779_the_trials_keep_the_herds_counted_whole() {
    // Cattle whose milk is one field's food. The trials do not see what a butcher makes of cattle that are milked (CK-724),
    // so beekeeping brings in the beef that is ordered. The bread test asks for the food of 160 people, 90 of them peasants.
    let (mut rules, _) = rich_milk();
    let mut bees = shipped().buildings[0].methods[method(&shipped(), "farm", "beekeeping")].clone();
    bees.annual_output.insert("beef".to_owned(), 900);
    let farm = &mut rules.buildings[0].methods;
    farm.retain(|method| method.id != "butchering");
    farm.push(bees);
    let milk = rules.goods.iter_mut().find(|good| good.id == "cow_milk");
    milk.unwrap().kcal /= 3;
    let openings = [opening(&rules, "farm", 12)];
    let food = 160 * YEAR_KCAL;
    let milked = || kept(vec![herd(&rules, "farm", CATTLE, &["milking"])]);

    // Counted whole, as the trials count, the place is short. By the month another division would leave it short of nothing.
    let herds = herds_at(&rules, 700);
    let short = |by_month| {
        division_counting(&rules, &openings, food, &herds, &[milked()], (90, by_month)).short()
    };
    assert_eq!((short(false), short(true)), (8_490_500, 0));

    // The demand as it is built counts whole: the cattle get their milkers and no more herds.
    let before = vec![kept(vec![herd(&rules, "farm", CATTLE, &[])])];
    let after = at_a_place_of(&rules, 90, |ground, demand| {
        let need = PlaceNeed { dairy: 0, food };
        let quality = FarmlandQuality::uniform(1000);
        with_dairy_herds(
            &rules, &openings, ground, demand, &quality, &need, &herds, before,
        )
        .unwrap()
    });
    assert_eq!(after[0].herds, milked().herds);
    assert!(!after[0].shearing);

    // The real placing of the same herds differs once it counts by the month.
    let placed = |by_month| {
        let placed = second_placing_counting(&rules, 12, milked(), (90, by_month));
        ["mixed_farming", "beekeeping"].map(|id| levels_of(&rules, &placed, id))
    };
    assert_eq!((placed(false), placed(true)), ([1, 5], [2, 0]));
}
