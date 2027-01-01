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
pub(crate) fn job(rules: &Rules, number: u64, pop: u32, cattle: u64) -> crate::trade_data::Job {
    let mut animals = vec![0; rules.herd_species.len()];
    animals[species(rules, "cattle")] = cattle;
    crate::trade_data::Job {
        number,
        pop,
        kind: crate::trade_data::JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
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
    let loose = |rules: &Rules, number, pop, cattle| crate::trade_data::Job {
        given_up: Some(0),
        ..job(rules, number, pop, cattle)
    };
    // The first household owns the farm. The second has no ground.
    place.trade.jobs = vec![loose(&rules, 1, 0, 20), loose(&rules, 2, 1, 20)];
    assert_eq!(lots(&place), [heads(15), heads(0)]);
    place.trade.jobs = vec![loose(&rules, 1, 0, 6), loose(&rules, 2, 0, 24)];
    assert_eq!(lots(&place), [heads(3), heads(12)]);
    // With half the farm each may use half its ground, and both together what the herd leaves.
    crate::swap_tests::own(&mut place, 0, 1, 1);
    place.trade.jobs = vec![loose(&rules, 1, 0, 20)];
    assert_eq!(lots(&place), [ExactRatio::from_unsigned(25, 2)]);
    place.trade.jobs.push(loose(&rules, 2, 1, 20));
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

#[test]
fn ck882_teams_and_animals_held_for_one_graze_before_the_herd_and_those_away_do_not() {
    let (rules, mut place) = place_with(&[("cattle_herding", "pasture")], &[("cattle", 30)]);
    let cattle = species(&rules, "cattle");
    let date = fixtures::noon(768, 7, 1);
    let access = GrazingAccess::all_open();
    let ox_cart = rules.vehicles.iter().position(|kind| kind.id == "ox_cart");
    let cart = |number, pop| {
        let kind = ox_cart.unwrap();
        crate::trade_data::Vehicle::given(&rules, (number, kind, pop), |_| true).unwrap()
    };
    // The pasture feeds 25. The first household owns the farm, the second nothing, and the third cart is away.
    let away = crate::trade_data::Vehicle {
        free: false,
        ..cart(3, 0)
    };
    place.trade.vehicles = vec![cart(1, 0), cart(2, 1), away];
    place.trade.jobs = vec![job(&rules, 1, 0, 4)];
    let before = place.trade.vehicles[2].clone();
    let grass = allot(&rules, &place, date, access).unwrap();
    assert_eq!(grass.herds[0][cattle], heads(20));
    assert_eq!(grass.lots[0][cattle], heads(4));
    assert_eq!(grass.teams[0][cattle], heads(1));
    assert_eq!(grass.teams[1][cattle], heads(0));
    assert!(grass.teams[2].is_empty());
    let homes = grass.eaters(&place).into_iter().map(|eater| eater.home);
    let landless = Home::Team { vehicle: 1, pop: 1 };
    assert_eq!(homes.collect::<Vec<_>>(), [Home::Building(0), landless]);
    feed(&rules, &mut place, &grass, date).unwrap();
    let fed = |vehicle: usize| place.trade.vehicles[vehicle].conditions.of(cattle);
    assert_eq!((fed(0).fed_pm, fed(1).fed_pm), (1000, 0));
    assert_eq!(fed(0).fed_on, fed(1).fed_on);
    assert!(fed(0).points == crate::herd_condition::FULL && fed(1).points < fed(0).points);
    assert_eq!(place.trade.vehicles[2], before);

    // Ten held for a cart and twenty of a given-up job have the same ground: the ten first, then the herd, then the twenty.
    place.trade.vehicles.clear();
    place.buildings[0].herds[cattle] = 8;
    let given_up = crate::trade_data::Job {
        given_up: Some(0),
        ..job(&rules, 2, 0, 20)
    };
    place.trade.jobs = vec![job(&rules, 1, 0, 10), given_up];
    let date = fixtures::noon(768, 7, 2);
    let grass = allot(&rules, &place, date, access).unwrap();
    assert_eq!(grass.lots[0][cattle], heads(10));
    assert_eq!(grass.herds[0][cattle], heads(8));
    assert_eq!(grass.lots[1][cattle], heads(7));
}

#[test]
fn ck882_a_team_counts_its_dead_by_their_own_month_also_when_it_was_away_on_the_first() {
    // An ox, a horse, and a horse that leaves another one behind. Cattle come first among the species and horses last.
    for (kind, animal, left) in [
        ("ox_cart", "cattle", 0),
        ("covered_wagon", "horses", 0),
        ("covered_wagon", "horses", 1),
    ] {
        let (mut rules, mut place) = place_with(&[("cattle_herding", "pasture")], &[("cattle", 0)]);
        let of = rules.vehicles.iter().position(|item| item.id == kind);
        let of = of.unwrap();
        rules.vehicles[of].animals[0].count = 1 + left;
        let species = species(&rules, animal);
        let mut team = crate::trade_data::Vehicle::given(&rules, (1, of, 0), |_| true).unwrap();
        team.animals[species] = left;
        let june = Condition {
            fed_on: day_number(fixtures::noon(768, 6, 20)),
            starved: 1,
            starving: if left > 0 { 7 } else { 0 },
            ..Default::default()
        };
        team.conditions.set(species, june);
        place.trade.vehicles = vec![team];
        let access = GrazingAccess::all_open();
        let day = |place: &mut PlaceState, month, day| {
            let date = fixtures::noon(768, month, day);
            let grass = allot(&rules, place, date, access).unwrap();
            feed(&rules, place, &grass, date).unwrap();
            // A game that is saved and loaded says the same.
            let saved = ck_sim::Canonical::to_bytes(&place.trade).unwrap();
            place.trade = ck_sim::Canonical::from_bytes(&saved).unwrap();
            let team = &place.trade.vehicles[0];
            assert_eq!(team.animals[species], left);
            let condition = team.conditions.of(species);
            assert_eq!(condition.starving, june.starving, "what it owes stays");
            (condition.starved, condition.fed_on)
        };
        let fed = |date: u32| if left > 0 { date } else { june.fed_on };
        assert_eq!(day(&mut place, 6, 21), (1, fed(768_0621)), "{kind} {left}");
        place.trade.vehicles[0].free = false;
        let away = day(&mut place, 7, 1);
        assert_eq!(away, (1, fed(768_0621)), "{kind} {left} is away");
        place.trade.vehicles[0].back_home();
        let back = day(&mut place, 7, 9);
        assert_eq!(
            back,
            (0, if left > 0 { 768_0709 } else { 0 }),
            "{kind} {left}"
        );
    }
}
