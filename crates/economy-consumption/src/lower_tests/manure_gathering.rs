//! A building's gathering and drying by the day, in play.

use crate::fixtures::manure_days::HERDERS;
use crate::fixtures::manure_days::day;
use crate::fixtures::manure_days::farm;
use crate::fixtures::manure_days::from_october;
use crate::fixtures::manure_days::rules;
use crate::{EconomyState, PlaceState, Rules};
use ck_economy::internal::consumption_tests::herds::{BUNDLE, DRYING_DAYS};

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
