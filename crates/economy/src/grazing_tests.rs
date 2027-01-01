//! Tests of the day's grass (CK-886).

use super::*;
use crate::{fixtures, herd_condition::Condition};

/// A farm of the first household, with these levels on their ground and these animals. Its pasture is all alike.
pub(crate) fn place_with(levels: &[(&str, &str)], heads: &[(&str, u64)]) -> (Rules, PlaceState) {
    let rules = fixtures::shipped();
    let mut place = fixtures::place(&rules, 2);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    place.buildings.retain(|building| building.kind == "farm");
    let kind = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let building = &mut place.buildings[0];
    building.method_levels = vec![0; kind.methods.len()];
    let method = |id: &str| {
        kind.methods
            .iter()
            .position(|method| method.id == id)
            .unwrap()
    };
    for (level, _) in levels {
        building.method_levels[method(level)] += 1;
    }
    crate::tests::sync_levels(&rules, building);
    let mut left = levels.to_vec();
    for record in &mut building.level_records {
        let id = &kind.methods[record.method as usize].id;
        let at = left.iter().position(|(level, _)| level == id).unwrap();
        record.ground = Some(left.remove(at).1.to_owned());
    }
    building.herds = vec![0; rules.herd_species.len()];
    for &(animal, count) in heads {
        building.herds[species(&rules, animal)] = count;
    }
    (rules, place)
}

pub(crate) fn species(rules: &Rules, animal: &str) -> usize {
    rules
        .herd_species
        .iter()
        .position(|species| species.animal == animal)
        .unwrap()
}

/// What the first building's animals find in July, when the season leaves all, and `open_pm` of the pasture lies open.
fn found(rules: &Rules, place: &PlaceState, month: u8, open_pm: u16) -> Vec<ExactRatio> {
    let places = std::slice::from_ref(place);
    let access = GrazingAccess::new(rules, places, [(&*place.id, "pasture", open_pm)]).unwrap();
    let date = fixtures::noon(768, month, 1);
    allot(rules, place, date, &access).unwrap().herds.remove(0)
}

fn heads(count: u64) -> ExactRatio {
    ExactRatio::from(count)
}

#[test]
fn ck886_a_level_feeds_its_animals_scaled_by_the_season_and_by_what_lies_open() {
    for (level, ground, animal, count) in [
        ("cattle_herding", "pasture", "cattle", 25),
        ("sheep_herding", "pasture", "sheep", 150),
        ("pig_keeping", "forest", "pigs", 60),
    ] {
        let (rules, place) = place_with(&[(level, ground)], &[(animal, 1000)]);
        let s = species(&rules, animal);
        assert_eq!(found(&rules, &place, 7, 1000)[s], heads(count), "{animal}");
    }
    let (mut rules, place) = place_with(&[("cattle_herding", "pasture")], &[("cattle", 25)]);
    rules.grazing_pm[0] = 600;
    let cattle = species(&rules, "cattle");
    assert_eq!(found(&rules, &place, 1, 1000)[cattle], heads(15));
    assert_eq!(found(&rules, &place, 1, 600)[cattle], heads(9));
    assert_eq!(found(&rules, &place, 1, 0)[cattle], heads(0));
}

#[test]
fn ck886_species_share_contested_ground_by_the_area_they_lack() {
    // Ten cattle and sixty sheep need 800 thousandths of a level. Half of that lies open.
    let (rules, place) = place_with(
        &[("cattle_herding", "pasture")],
        &[("cattle", 10), ("sheep", 60)],
    );
    let (cattle, sheep) = (species(&rules, "cattle"), species(&rules, "sheep"));
    let grass = found(&rules, &place, 7, 400);
    assert_eq!((&grass[cattle], &grass[sheep]), (&heads(5), &heads(30)));
    assert_eq!(
        [fed_pm(10, &grass[cattle]), fed_pm(60, &grass[sheep])],
        [500, 500]
    );
}

#[test]
fn ck886_a_day_feeds_once_and_the_animals_cut_up_leave_their_grass() {
    let (rules, mut place) = place_with(&[("cattle_herding", "pasture")], &[("cattle", 25)]);
    let cattle = species(&rules, "cattle");
    let places = std::slice::from_ref(&place);
    let access = GrazingAccess::new(&rules, places, [(&*place.id, "pasture", 800)]).unwrap();
    let date = fixtures::noon(768, 7, 2);
    let grass = allot(&rules, &place, date, &access).unwrap();
    assert_eq!(grass.herds[0][cattle], heads(20));
    place.buildings[0].take_heads(&rules, cattle, 5).unwrap();
    let hunger = feed(&rules, &mut place, &grass, date).unwrap();
    assert_eq!(hunger.starved[cattle], 0);
    let fed = place.buildings[0].recipe_state.conditions.of(cattle);
    assert_eq!(
        fed,
        Condition {
            fed_on: 7_680_702,
            ..Condition::default()
        }
    );
    // Whoever asks again that day, after a reload too, changes nothing.
    let again = allot(&rules, &place, date, &access).unwrap();
    assert!(again.herds[0].is_empty());
    feed(&rules, &mut place, &again, date).unwrap();
    assert_eq!(place.buildings[0].recipe_state.conditions.of(cattle), fed);
}

#[test]
fn ck886_animals_without_land_of_their_own_find_no_grass_and_starve_in_the_end() {
    let (rules, mut place) = place_with(&[], &[("sheep", 100)]);
    let sheep = species(&rules, "sheep");
    let mut starved = Vec::new();
    for day in 1..=31 {
        let date = fixtures::noon(768, 7, day);
        let grass = allot(&rules, &place, date, GrazingAccess::all_open()).unwrap();
        starved.push(feed(&rules, &mut place, &grass, date).unwrap().starved[sheep]);
    }
    // At 250 points after thirty days nobody has died yet; the day after, a hundred animals lose one.
    assert_eq!(starved[..30], [0; 30]);
    assert_eq!((starved[30], place.buildings[0].herds[sheep]), (1, 99));
    for day in 1..=9 {
        let date = fixtures::noon(768, 8, day);
        let grass = allot(&rules, &place, date, GrazingAccess::all_open()).unwrap();
        feed(&rules, &mut place, &grass, date).unwrap();
    }
    assert_eq!(place.buildings[0].herds[sheep], 0);
    // All that is left of them is this month's count of the dead, and its last day.
    let gone = place.buildings[0].recipe_state.conditions.of(sheep);
    assert_eq!(
        gone,
        Condition {
            starved: 99,
            fed_on: 7_680_809,
            ..Condition::default()
        }
    );
    assert!(gone.valid(0, 7_680_809));
}

#[test]
fn ck886_the_access_table_refuses_what_it_cannot_mean() {
    let (rules, place) = place_with(&[], &[]);
    let places = std::slice::from_ref(&place);
    let id = &*place.id;
    for rows in [
        vec![("nowhere", "pasture", 500)],
        vec![(id, "sea", 500)],
        vec![(id, "pasture", 1001)],
        vec![(id, "pasture", 500), (id, "pasture", 500)],
    ] {
        assert!(
            GrazingAccess::new(&rules, places, rows.clone()).is_err(),
            "{rows:?}"
        );
    }
}

/// Animals that a household holds for a job.
pub(crate) fn job(rules: &Rules, number: u64, pop: u32, cattle: u64) -> crate::trade::Job {
    let mut animals = vec![0; rules.herd_species.len()];
    animals[species(rules, "cattle")] = cattle;
    crate::trade::Job {
        number,
        pop,
        kind: crate::trade::JobKind::Build {
            vehicle: 0,
            trip: None,
        },
        made: 0,
        need_goods: vec![0; rules.goods.len()],
        need_animals: animals.clone(),
        stock: vec![0; rules.goods.len()],
        animals,
        fleece: BTreeMap::default(),
        conditions: crate::herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    }
}

#[test]
fn ck886_held_animals_graze_what_the_herds_leave_of_their_owners_part() {
    let (rules, mut place) = place_with(&[("cattle_herding", "pasture")], &[("cattle", 10)]);
    let cattle = species(&rules, "cattle");
    let date = fixtures::noon(768, 7, 1);
    let lots = |place: &PlaceState| {
        let grass = allot(&rules, place, date, GrazingAccess::all_open()).unwrap();
        assert_eq!(grass.herds[0][cattle], heads(10));
        grass
            .lots
            .iter()
            .map(|lot| lot[cattle].clone())
            .collect::<Vec<_>>()
    };
    // The first household owns the farm. The second has no ground.
    place.trade.jobs = vec![job(&rules, 1, 0, 20), job(&rules, 2, 1, 20)];
    assert_eq!(lots(&place), [heads(15), heads(0)]);
    place.trade.jobs = vec![job(&rules, 1, 0, 6), job(&rules, 2, 0, 24)];
    assert_eq!(lots(&place), [heads(3), heads(12)]);
    // With half the farm each may use half its ground, and both together what the herd leaves.
    crate::swap_tests::own(&mut place, 0, 1, 1);
    place.trade.jobs = vec![job(&rules, 1, 0, 20)];
    assert_eq!(lots(&place), [ExactRatio::from_unsigned(25, 2)]);
    place.trade.jobs.push(job(&rules, 2, 1, 20));
    let half = ExactRatio::from_unsigned(15, 2);
    assert_eq!(lots(&place), [half.clone(), half]);
}

#[test]
fn ck886_the_first_days_dead_are_counted_once_however_often_it_is_fed() {
    let (rules, mut place) = place_with(&[], &[("sheep", 100), ("cattle", 2)]);
    let (sheep, cattle) = (species(&rules, "sheep"), species(&rules, "cattle"));
    let conditions = &mut place.buildings[0].recipe_state.conditions;
    for (species, points) in [(sheep, 250_000), (cattle, 20_000)] {
        let standing = Condition {
            points,
            starved: 7,
            fed_on: 7_680_731,
            ..Condition::default()
        };
        conditions.set(species, standing);
    }
    let date = fixtures::noon(768, 8, 1);
    let grass = allot(&rules, &place, date, GrazingAccess::all_open()).unwrap();
    let hunger = feed(&rules, &mut place, &grass, date).unwrap();
    assert_eq!((hunger.starved[sheep], hunger.starved[cattle]), (1, 2));
    let after = place.clone();
    let starved = |species| {
        after.buildings[0]
            .recipe_state
            .conditions
            .of(species)
            .starved
    };
    assert_eq!((starved(sheep), starved(cattle)), (1, 2));
    // The thin flock and the cattle that are gone both stay as they are.
    let again = allot(&rules, &place, date, GrazingAccess::all_open()).unwrap();
    let hunger = feed(&rules, &mut place, &again, date).unwrap();
    assert_eq!(hunger.starved, vec![0; rules.herd_species.len()]);
    assert_eq!(place, after);
    // The next month forgets the cattle altogether.
    let date = fixtures::noon(768, 9, 1);
    let grass = allot(&rules, &place, date, GrazingAccess::all_open()).unwrap();
    feed(&rules, &mut place, &grass, date).unwrap();
    let gone = place.buildings[0].recipe_state.conditions.of(cattle);
    assert_eq!(gone, Condition::default());
}
