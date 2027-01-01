//! Tests for night soil: its rule, a day's settlement, full stores and people who move (CK-875).

use super::*;
use crate::{
    EconomyState,
    fixtures::{good as at, place as fixture_place, shipped, world},
    place_deaths::LapsedWork,
};
use ck_sim::Canonical;

const LOAD: u64 = 1_000_000;

fn refused(change: impl FnOnce(&mut Rules)) -> String {
    let mut rules = shipped();
    change(&mut rules);
    rules.validate("fixture").unwrap_err().to_string()
}

/// Settles a day on which the first home ate this much and nobody else ate.
fn eat(rules: &Rules, place: &mut PlaceState, kcal: u64) -> Loads {
    for pop in &mut place.pops {
        pop.consumption.last_food_eaten = 0;
    }
    place.pops[0].consumption.last_food_eaten = kcal;
    settle_day(rules, place).unwrap().unwrap().1
}

#[test]
fn the_shipped_goods_feed_fields_and_faulty_rules_are_refused() {
    let rules = shipped();
    let (soil, per_unit) = output(&rules).unwrap();
    assert_eq!((soil, per_unit), (at(&rules, "night_soil"), LOAD));
    // Manure is a fuel first; night soil gives no heat, so a cold home finds none in it.
    let manure = &rules.goods[at(&rules, "manure")];
    assert_eq!(manure.tags, ["fuel", FERTILIZER]);
    let worth = |good: &crate::Good| [FERTILIZER, "fuel"].map(|id| good.category_supplied(id, 1));
    assert_eq!(worth(manure), [1000, 100]);
    assert_eq!(worth(&rules.goods[soil]), [1000, 0]);
    assert_eq!(rules.goods[soil].tags, [FERTILIZER]);
    assert!(!rules.goods_class[FERTILIZER].alternatives);

    let made = |rules: &mut Rules, good: &str| {
        rules.meal_output.as_mut().unwrap().good = good.into();
    };
    for wrong in ["nothing", "oats", "manure", "wool"] {
        assert!(refused(|rules| made(rules, wrong)).contains("meal_output.good"));
    }
    let none = refused(|rules| rules.meal_output.as_mut().unwrap().kcal_per_unit = 0);
    assert!(none.contains("meal_output.kcal_per_unit"));
    let worthless = refused(|rules| {
        rules.goods[soil].supplies.insert(FERTILIZER.into(), 0);
    });
    assert!(worthless.contains("goods.night_soil.supplies"));
    let twice = refused(|rules| {
        let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        farm.methods[0].byproducts.insert("night_soil".into(), 1);
    });
    assert!(twice.contains("second source"));
}

#[test]
fn a_home_without_a_building_makes_a_load_of_two_days_meals_across_a_save() {
    let rules = shipped();
    let soil = at(&rules, "night_soil");
    let mut state = world(vec![fixture_place(&rules, 1)]);
    assert!(state.places[0].buildings.is_empty());
    assert_eq!(eat(&rules, &mut state.places[0], 600_000), Loads::default());
    let mut state = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    let place = &mut state.places[0];
    assert_eq!(place.pops[0].consumption.night_soil_kcal, 600_000);
    let loads = eat(&rules, place, 550_000);
    assert_eq!(loads, Loads { made: 1, lost: 0 });
    assert_eq!(place.pops[0].consumption.night_soil_kcal, 150_000);
    assert_eq!(place.pops[0].stock[soil], 1);
    assert_eq!(place.counters.current.produced[soil], 1);
    // The load is new: it has no age, and a save makes no second one.
    let key = u32::try_from(soil).unwrap();
    assert_eq!(place.pops[0].consumption.stock_spoilage.get(key), 0);
    let again = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(again.places[0].pops, state.places[0].pops);
    crate::validate_food_state(&rules, &again).unwrap();

    state.places[0].pops[0].consumption.night_soil_kcal = LOAD;
    assert!(crate::validate_food_state(&rules, &state).is_err());
    let mut without = rules.clone();
    without.meal_output = None;
    let place = &mut state.places[0];
    place.pops[0].consumption.night_soil_kcal = 0;
    assert_eq!(settle_day(&without, place).unwrap(), None);
}

#[test]
fn only_the_loads_that_a_full_home_refuses_go_on_and_the_rest_is_lost_once() {
    let rules = shipped();
    let soil = at(&rules, "night_soil");
    // A thousand people keep four thousand loads. The labourers take what is given away.
    for (theirs, lost) in [(3_999, 1), (4_000, 2)] {
        let mut place = fixture_place(&rules, 3);
        for (pop, units) in place.pops.iter_mut().zip([4_000, 0, theirs]) {
            pop.stock[soil] = units;
        }
        let wool = at(&rules, "wool");
        place.pops[0].stock[wool] = 7;
        // The clergy are not hungry, and so take no alms.
        place.pops[1].stock[at(&rules, "oats")] = 1_000_000;
        let loads = eat(&rules, &mut place, 2 * LOAD + 5);
        assert_eq!(loads, Loads { made: 2, lost });
        let held: Vec<_> = place.pops.iter().map(|pop| pop.stock[soil]).collect();
        assert_eq!(held, [4_000, 0, 4_000]);
        assert_eq!(place.pops[0].stock[wool], 7);
        assert_eq!(place.pops[0].consumption.night_soil_kcal, 5);
        let counters = &place.counters.current;
        assert_eq!((counters.produced[soil], counters.lost[soil]), (2, lost));
        assert_eq!(counters.losses, lost);
        assert_eq!(place.pops[0].counters.current.losses, lost);
    }
}

#[test]
fn a_cold_home_burns_none_of_it() {
    let rules = shipped();
    let mut place = fixture_place(&rules, 1);
    let mut warmth = |good: &str, units: u64| {
        let mut home = place.pops[0].clone();
        home.stock[at(&rules, good)] = units;
        place.pops[0].stock.fill(0);
        crate::fixtures::survival_fuel_at_noon(&rules, &place, &home)
    };
    let nothing = warmth("night_soil", 0);
    assert_eq!(warmth("night_soil", 4_000), nothing);
    assert_ne!(warmth("manure", 4_000), nothing);
}

#[test]
fn a_remainder_is_shared_by_heads_and_joins_another() {
    let (here, there) = ((0, 0), (1, 2));
    let shared = shares(150_000, vec![(there, 2), (here, 1)]).unwrap();
    assert_eq!(shared, [(here, 50_000), (there, 100_000)]);
    // One calorie too many goes to the first of equal parts, by place and pop.
    let shared = shares(3, vec![(there, 1), (here, 1)]).unwrap();
    assert_eq!(shared, [(here, 2), (there, 1)]);
    // Nobody stays: all of it goes.
    let shared = shares(9, vec![(there, 4), (here, 0)]).unwrap();
    assert_eq!(shared, [(here, 0), (there, 9)]);

    let rules = shipped();
    let soil = at(&rules, "night_soil");
    let mut place = fixture_place(&rules, 1);
    place.pops[0].consumption.night_soil_kcal = 980_000;
    let [made, lost] = arrive(&rules, &mut place, 0, 50_000).unwrap();
    assert_eq!((made[soil], lost[soil]), (1, 0));
    assert_eq!(place.pops[0].stock[soil], 1);
    assert_eq!(place.pops[0].consumption.night_soil_kcal, 30_000);
    assert_eq!(place.counters.current.produced[soil], 1);
}

#[test]
fn a_pop_that_dies_out_leaves_no_remainder_unless_the_death_is_undone() {
    let rules = shipped();
    let mut place = fixture_place(&rules, 1);
    place.pops[0].consumption.night_soil_kcal = 70;
    let before = place.clone();
    let lapsed = LapsedWork::clear(&mut place, 0);
    assert_eq!(place.pops[0].consumption.night_soil_kcal, 0);
    lapsed.restore(&mut place, 0);
    assert!(place == before);
}
