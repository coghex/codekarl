//! A building's gathering and drying by the day, in play.

use crate::{EconomyState, PlaceState, Rules};
use ck_economy::fixtures::hearths::MANURE;
use ck_economy::fixtures::{
    add_building, good as at, manure_rates as rates, own, place as fixture_place, shipped, world,
};
use ck_economy::internal::consumption_tests::herds::{BUNDLE, DRYING_DAYS};
use ck_economy::internal::opening::Drying;
use ck_sim::{Canonical, Date};

/// A farm of one household with these levels and heads, where a level of cattle has room for fifty.
fn farm(rules: &Rules, levels: &[(&str, u32)], heads: &[(&str, u64)]) -> EconomyState {
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let mut place = fixture_place(rules, 1);
    let farm = add_building(rules, &mut place, "farm", 1);
    own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    for &(id, count) in levels {
        let method = definition.methods.iter().position(|m| m.id == id).unwrap();
        building.method_levels[method] = count;
    }
    building.levels = levels.iter().map(|&(_, count)| count).sum();
    ck_economy::fixtures::sync_levels(rules, building);
    building.herds = rules
        .herd_species
        .iter()
        .map(|species| {
            let of = heads.iter().find(|(animal, _)| *animal == species.animal);
            of.map_or(0, |&(_, count)| count)
        })
        .collect();
    world(vec![place])
}

fn rules() -> Rules {
    let mut rules = shipped();
    ck_economy::fixtures::flatten_pasture(&mut rules);
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    farm.herds.get_mut("cattle").unwrap().maximum = 50;
    rules
}

/// One raw day with this much of each place's work done, in thousandths; gives the bundles made.
fn day(rules: &Rules, state: &mut EconomyState, date: Date, work_pm: u64) -> u64 {
    let place = &mut state.places[0];
    let kind = &place.buildings[0].kind;
    let definition = rules.buildings.iter().find(|b| b.id == *kind).unwrap();
    let levels = crate::working_method_levels(&place.buildings[0]).unwrap();
    let today = ck_economy::level_job_pools(definition, &levels)
        .unwrap()
        .iter()
        .map(|pool| ((0, 0, pool.job.id.clone()), pool.places * 1000 * work_pm))
        .collect();
    let goods = rules.goods.len();
    let prices = place.prices_milli.clone();
    // What the building has no room for goes to the owner's home.
    let held = |place: &PlaceState| {
        let manure = at(rules, MANURE);
        place.buildings[0].stock[manure] + place.pops[0].stock[manure]
    };
    let before = held(place);
    let made = crate::daily_stage::raw_place::RawPlaceDay {
        rules,
        contracts: &state.contracts,
        waters: &place.waters.clone(),
        seed: 0,
        date,
        quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &prices,
        today: &today,
        crews: &ck_economy::internal::consumption::daily_production::PresentCrews::new(),
        reserved_stock: &[vec![0; goods]],
        reserved_pantry_milli: &[vec![0; goods]],
    }
    .settle(place)
    .unwrap()
    .ledger
    .produced[at(rules, MANURE)];
    assert_eq!(held(place) - before, made);
    made
}

/// The days from 9 October of a year.
fn from_october(year: u16) -> impl Iterator<Item = Date> {
    (9..=31)
        .map(|day| (10, day))
        .chain((1..=30).map(|day| (11, day)))
        .map(move |(month, day)| Date {
            year,
            month,
            day,
            hour: 12,
        })
}

/// Gather on the first day only, with `change` made after it, and give what each of the first sixteen days makes.
fn gathered_once(
    rules: &Rules,
    state: &mut EconomyState,
    work_pm: u64,
    change: impl FnOnce(&mut PlaceState),
) -> Vec<u64> {
    let mut dates = from_october(767);
    let mut made = vec![day(rules, state, dates.next().unwrap(), work_pm)];
    change(&mut state.places[0]);
    made.extend(dates.take(15).map(|date| day(rules, state, date, 0)));
    made
}

fn on_the_fifteenth(bundles: u64) -> Vec<u64> {
    let mut days = vec![0; 16];
    days[14] = bundles;
    days
}

const HERDERS: &[(&str, u32)] = &[("cattle_herding", 2), ("milking", 1), ("butchering", 1)];

#[test]
fn a_hundred_cattle_give_their_share_of_a_year_fifteen_days_on() {
    let rules = rules();
    let part = BUNDLE / 365;
    for (work_pm, bundles, left) in [(1000, 2, 170 * part), (500, 1, 85 * part)] {
        // Milkers and a butcher count no head again, and twenty heads beyond the herders' room give nothing.
        for heads in [100, 120] {
            let mut state = farm(&rules, HERDERS, &[("cattle", heads)]);
            let made = gathered_once(&rules, &mut state, work_pm, |_| {});
            assert_eq!(made, on_the_fifteenth(bundles), "{heads} heads");
            let drying = &state.places[0].buildings[0].recipe_state.drying;
            assert_eq!(
                {
                    let (carry, due) =
                        ck_economy::internal::consumption_tests::drying_parts(drying);
                    (carry, due.iter().sum::<u64>())
                },
                (left, 0)
            );
        }
    }
    let mut state = farm(&rules, HERDERS, &[("cattle", 100)]);
    assert_eq!(gathered_once(&rules, &mut state, 0, |_| {}), [0; 16]);
    assert!(state.places[0].buildings[0].recipe_state.drying.is_empty());
}

#[test]
fn drying_goes_on_when_the_gathering_ends() {
    let rules = rules();
    let pause = |place: &mut PlaceState| {
        for record in &mut place.buildings[0].level_records {
            record.paused = true;
        }
    };
    let abandon = |place: &mut PlaceState| place.buildings[0].abandoned = true;
    let lose_herd = |place: &mut PlaceState| place.buildings[0].herds.fill(0);
    let changes: [&dyn Fn(&mut PlaceState); 3] = [&pause, &abandon, &lose_herd];
    for change in changes {
        let mut state = farm(&rules, HERDERS, &[("cattle", 100)]);
        let made = gathered_once(&rules, &mut state, 1000, change);
        assert_eq!(made, on_the_fifteenth(2));
    }
    // Nothing is gathered at levels at rest or without an owner, whatever the penalty of the building.
    for change in &changes[..2] {
        let mut state = farm(&rules, HERDERS, &[("cattle", 100)]);
        change(&mut state.places[0]);
        gathered_once(&rules, &mut state, 1000, |_| {});
        assert!(state.places[0].buildings[0].recipe_state.drying.is_empty());
    }
}

#[test]
fn a_sheeps_part_completes_a_bundle_only_when_it_is_dry() {
    let rules = rules();
    let mut state = farm(&rules, &[("sheep_herding", 1)], &[("sheep", 1)]);
    let sheep = BUNDLE / 365;
    state.places[0].buildings[0].recipe_state.drying =
        ck_economy::internal::consumption_tests::drying(BUNDLE - sheep, vec![0; DRYING_DAYS]);
    let made = gathered_once(&rules, &mut state, 1000, |_| {});
    assert_eq!(made, on_the_fifteenth(1));
    assert!(state.places[0].buildings[0].recipe_state.drying.is_empty());
}

#[test]
fn a_save_in_the_middle_of_the_drying_changes_nothing() {
    let rules = rules();
    let mut state = farm(&rules, HERDERS, &[("cattle", 100)]);
    crate::rehydrate_market_prices(&rules, &mut state).unwrap();
    let mut dates = from_october(767);
    for date in dates.by_ref().take(7) {
        day(&rules, &mut state, date, 1000);
    }
    let mut loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    crate::rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(
        loaded.places[0].buildings[0].recipe_state,
        state.places[0].buildings[0].recipe_state
    );
    for date in dates.take(16) {
        let made = day(&rules, &mut state, date, 1000);
        assert_eq!(day(&rules, &mut loaded, date, 1000), made);
    }
    assert_eq!(loaded, state);

    let building = &state.places[0].buildings[0];
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let check = |rules: &Rules, drying: Drying| {
        let mut building = building.clone();
        building.recipe_state.drying = drying;
        ck_economy::internal::opening_replay::check_recipe_state(
            rules, definition, &building, "fort",
        )
    };
    let kept = building.recipe_state.drying.clone();
    check(&rules, kept.clone()).unwrap();
    check(&rules, Drying::default()).unwrap();
    let (carry, due) = ck_economy::internal::consumption_tests::drying_parts(&kept);
    let full = ck_economy::internal::consumption_tests::drying(BUNDLE, due.to_vec());
    let short =
        ck_economy::internal::consumption_tests::drying(carry, due[..due.len() - 1].to_vec());
    let huge = ck_economy::internal::consumption_tests::drying(carry, vec![u64::MAX; due.len()]);
    let zero = ck_economy::internal::consumption_tests::drying(0, vec![0; DRYING_DAYS]);
    for drying in [full, short, huge, zero] {
        assert!(check(&rules, drying).is_err());
    }
    let mut without = rates::without_manure();
    ck_economy::fixtures::flatten_pasture(&mut without);
    let refused = check(&without, kept).unwrap_err();
    assert!(refused.contains("drying"), "{refused}");
}
