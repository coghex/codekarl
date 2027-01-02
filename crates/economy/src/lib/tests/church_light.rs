//! Light for services (CK-801): the lamps, the light opened for them, and the month of it that a church keeps.

use super::*;
use crate::church_light;
use crate::church_light::Month;
use crate::contracts::PlaceEstateLocks;
use crate::fixtures::church_light::{choir, even_rules, on};
use ck_sim::{Canonical, Reader};

fn lamps(rules: &Rules, place: &PlaceState) -> Vec<(usize, u64)> {
    let lamps = church_light::lamps(rules, place).unwrap();
    lamps.into_iter().collect()
}

#[test]
fn a_choir_has_a_lamp_and_one_more_for_every_twenty_five() {
    let rules = even_rules();
    for (people, expected) in [(0, 0), (1, 2), (25, 2), (26, 3), (50, 3), (202, 10)] {
        let mut state = choir(&rules, people, &["monastery"]);
        let place = &mut state.places[0];
        let found = lamps(&rules, place);
        assert_eq!(found.first().map_or(0, |found| found.1), expected);
        // Dependents sing too, and a paused level holds services.
        place.pops[0].dependents = place.pops[0].workers / 2;
        place.pops[0].workers -= place.pops[0].dependents;
        place.buildings[0].level_records = vec![level(0, 0, None, 13)].into();
        place.buildings[0].level_records[0].paused = true;
        assert_eq!(lamps(&rules, place), found);
        place.pops[0].kind = "labourer".into();
        assert!(lamps(&rules, place).is_empty());
    }
    let mut state = choir(&rules, 51, &["monastery", "farm", "nunnery"]);
    let place = &mut state.places[0];
    assert_eq!(lamps(&rules, place), [(0, 3), (2, 2)]);
    place.buildings[0].abandoned = true;
    assert_eq!(lamps(&rules, place), [(2, 4)]);
    place.buildings[2].levels = 0;
    assert!(lamps(&rules, place).is_empty());
}

#[test]
fn the_nights_and_the_length_of_the_year_set_the_month() {
    let need = |month| church_light::day_need(2, month).unwrap();
    assert_eq!([3, 4, 9, 10].map(need), [72, 48, 48, 72]);
    // 1,799.01 of light in a common year, 1,800 in a leap year.
    for year in [767, 768] {
        let month = |opened| Month::new(2, opened, year).lacks(1);
        assert_eq!((month(0), month(799)), (1800, 1001));
        assert_eq!(Month::new(2, 0, year).lacks(1000), 2);
        assert_eq!(Month::new(2, 800, year).lacks(1000), 1);
        assert_eq!(Month::new(2, 1800, year).lacks(1000), 0);
    }
    // Fractions are kept until whole goods are chosen: one of tallow and one of wax.
    let rules = even_rules();
    let state = choir(&rules, 25, &["monastery"]);
    let place = &state.places[0];
    let (tallow, wax) = (good_at(&rules, "tallow"), good_at(&rules, "beeswax"));
    let kept = |free: [u64; 2]| {
        let free = |good: usize| if good == tallow { free[0] } else { free[1] };
        let (goods, month) = church_light::kept(
            &rules,
            &place.buildings[0],
            2,
            767,
            &place.prices_milli,
            free,
        );
        (goods, month.lacks(1000))
    };
    assert_eq!(kept([3, 3]), (vec![(tallow, 2)], 0));
    assert_eq!(kept([1, 3]), (vec![(tallow, 1), (wax, 1)], 0));
    assert_eq!(kept([1, 0]), (vec![(tallow, 1)], 1));
}

#[test]
fn what_a_unit_leaves_over_burns_on_the_days_that_follow() {
    let rules = even_rules();
    let (tallow, wax) = (good_at(&rules, "tallow"), good_at(&rules, "beeswax"));
    let key = u32::try_from(tallow).unwrap();
    for held_wax in [0, 1] {
        let mut state = choir(&rules, 25, &["monastery"]);
        let place = &mut state.places[0];
        let prices = place.prices_milli.clone();
        place.buildings[0].stock[tallow] = 1;
        place.buildings[0].monthly_make.insert(key, 1);
        let mut opened = vec![0; rules.goods.len()];
        let mut light = |place: &mut PlaceState, day| {
            church_light::burn(
                &rules,
                place,
                on(767, 4, day),
                &prices,
                &PlaceEstateLocks::default(),
                &mut opened,
            )
            .unwrap();
            place.buildings[0].recipe_state.church_light
        };
        assert_eq!(light(place, 1), 952);
        assert_eq!(place.buildings[0].stock[tallow], 0);
        assert!(place.buildings[0].monthly_make.is_empty());
        for day in 2..=20 {
            // A day without singers burns nothing.
            let people = std::mem::take(&mut place.pops[0].workers);
            let before = place.buildings[0].recipe_state.church_light;
            assert_eq!(light(place, day), before);
            place.pops[0].workers = people;
            // A saved day goes on as if it had not been saved.
            let mut saved = Vec::new();
            place.buildings[0].recipe_state.encode(&mut saved).unwrap();
            let loaded = RecipeState::decode(&mut Reader::new(&saved)).unwrap();
            assert_eq!(loaded, place.buildings[0].recipe_state);
            place.buildings[0].recipe_state = loaded;
            light(place, day);
        }
        assert_eq!(place.buildings[0].recipe_state.church_light, 40);
        place.buildings[0].stock[wax] = held_wax;
        // Eight are missing. They are not owed on a later day.
        assert_eq!(light(place, 21), if held_wax == 1 { 4992 } else { 0 });
        assert_eq!((opened[tallow], opened[wax]), (1, held_wax));
    }
}

#[test]
fn opened_light_is_part_of_a_valid_save_only_in_a_standing_church() {
    let rules = even_rules();
    let state = choir(&rules, 25, &["monastery", "farm"]);
    let mut buildings = state.places[0].buildings.clone();
    buildings[0].recipe_state.church_light = 4999;
    assert!(church_light::valid(&rules, &buildings[0]));
    let mut hashes = Vec::new();
    for light in [4998, 4999] {
        buildings[0].recipe_state.church_light = light;
        let mut bytes = Vec::new();
        buildings[0].recipe_state.encode(&mut bytes).unwrap();
        hashes.push(bytes);
    }
    assert_ne!(hashes[0], hashes[1]);
    buildings[0].recipe_state.church_light = 5000;
    buildings[1].recipe_state.church_light = 1;
    assert!(
        buildings
            .iter()
            .all(|building| !church_light::valid(&rules, building))
    );
    buildings[0].recipe_state.church_light = 1;
    buildings[0].abandoned = true;
    assert!(!church_light::valid(&rules, &buildings[0]));
}

#[test]
fn a_church_that_nobody_owns_any_more_has_no_opened_light() {
    let rules = even_rules();
    let mut state = choir(&rules, 25, &["monastery"]);
    let place = &mut state.places[0];
    place.buildings[0].recipe_state.church_light = 500;
    place.buildings[0].heir = None;
    place.pops[0].workers = 0;
    resolve_owner_shares(place, 0).unwrap();
    assert!(place.buildings[0].abandoned);
    assert_eq!(place.buildings[0].recipe_state.church_light, 0);
}

#[test]
fn a_failed_count_leaves_the_church_as_it_was() {
    let rules = even_rules();
    let tallow = good_at(&rules, "tallow");
    let mut state = choir(&rules, 25, &["monastery"]);
    let place = &mut state.places[0];
    let prices = place.prices_milli.clone();
    place.buildings[0].stock[tallow] = 3;
    place.buildings[0].recipe_state.church_light = 7;
    let before = place.clone();
    let mut opened = vec![u64::MAX; rules.goods.len()];
    church_light::burn(
        &rules,
        place,
        on(767, 4, 1),
        &prices,
        &PlaceEstateLocks::default(),
        &mut opened,
    )
    .unwrap_err();
    assert_eq!(place.buildings, before.buildings);
    // More make than stock is no valid store.
    place.buildings[0]
        .monthly_make
        .insert(u32::try_from(tallow).unwrap(), 9);
    let before = place.clone();
    let mut opened = vec![0; rules.goods.len()];
    church_light::burn(
        &rules,
        place,
        on(767, 4, 1),
        &prices,
        &PlaceEstateLocks::default(),
        &mut opened,
    )
    .unwrap_err();
    assert_eq!(place.buildings, before.buildings);
    assert!(opened.iter().all(|&units| units == 0));
}

#[test]
fn a_church_keeps_its_light_at_payday() {
    let rules = even_rules();
    let tallow = good_at(&rules, "tallow");
    let mut state = choir(&rules, 25, &["monastery"]);
    let place = &mut state.places[0];
    let church = &mut place.buildings[0];
    church.stock[tallow] = 5;
    church.level_records = vec![level(0, 0, None, 13)].into();
    let prices = &place.prices_milli;
    let kept = |church: &BuildingState, lamps| {
        payday_plan::month_of_inputs(
            &rules,
            church,
            0,
            &PlaceEstateLocks::default(),
            767,
            prices,
            lamps,
        )
        .unwrap()[tallow]
    };
    assert_eq!((kept(church, None), kept(church, Some(2))), (0, 2));
    church.recipe_state.church_light = 900;
    assert_eq!(kept(church, Some(2)), 1);
}

#[test]
fn a_church_neither_burns_nor_counts_what_an_estate_holds() {
    let rules = even_rules();
    let tallow = good_at(&rules, "tallow");
    let key = u32::try_from(tallow).unwrap();
    // Of three pounds an estate holds so many. A month of two lamps is two pounds, and a day of them opens one.
    for (held, left, light, lacks) in [(0, 2, 952, None), (2, 2, 952, Some(1)), (3, 3, 0, Some(2))]
    {
        let mut state = choir(&rules, 25, &["monastery"]);
        let place = &mut state.places[0];
        let prices = place.prices_milli.clone();
        place.buildings[0].stock[tallow] = 3;
        let row = BTreeMap::from([(contracts::Resource::Good(key), held)]);
        let hold = contracts::EstateHold {
            pop: place.pops[0].id,
            place: place.id.clone(),
            buildings: BTreeMap::from([(0, row)]),
            ..Default::default()
        };
        let mut book = contracts::ContractBook::default();
        if held > 0 {
            book.estates.insert(7, hold);
        }
        let locks = PlaceEstateLocks::snapshot(place, &book).unwrap();
        let orders = church_light::orders(&rules, place, &locks, 0, 2).unwrap();
        let order = orders.into_iter().find(|&(good, _)| good == tallow);
        assert_eq!(order, lacks.map(|units| (tallow, units)), "{held}");
        let mut opened = vec![0; rules.goods.len()];
        church_light::burn(&rules, place, on(767, 4, 1), &prices, &locks, &mut opened).unwrap();
        assert_eq!(place.buildings[0].stock[tallow], left, "{held}");
        assert_eq!(place.buildings[0].recipe_state.church_light, light);
        assert_eq!(opened[tallow], 3 - left);
    }
}
