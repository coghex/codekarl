//! Whole-day workshop upkeep test (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use super::*;

fn add_wright(rules: &Rules, state: &mut EconomyState, levels: u32, wrights: u64) -> usize {
    let place = &mut state.places[0];
    let mut building = wright_workshop(rules, place.pops.len(), levels, None).unwrap();
    let entry = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("wrights".to_owned(), wrights)]),
        workers: wrights,
        labour: BTreeMap::new(),
    };
    for (index, pop) in place.pops.iter_mut().enumerate() {
        if index == 0 {
            pop.workers += wrights;
            pop.employment.push(entry.clone());
        } else {
            pop.employment.push(Employment::default());
        }
    }
    building.employment[0] = entry;
    place.buildings.push(building);
    place.buildings.len() - 1
}

/// A single April day of a fully staffed wright level uses 25 hardwood loads, makes timber and chips, and respects its tools factor.
#[test]
fn a_wright_level_hews_daily_and_needs_hardwood_and_upkeep() {
    for (loads, upkeep) in [(25_u64, true), (25, false), (0, false)] {
        let mut rules = shipped();
        flatten_pasture(&mut rules);
        let mut state = production_fixture(&rules);
        let workshop = add_wright(&rules, &mut state, 1, 4);
        let (hardwood, beams, faggots) = (
            good_at(&rules, "hardwood"),
            good_at(&rules, "hewn_timber_hard"),
            good_at(&rules, "brushwood"),
        );
        let place = &mut state.places[0];
        let building = place.buildings.remove(workshop);
        place.buildings = vec![building];
        for pop in &mut place.pops {
            pop.employment = vec![pop.employment.remove(workshop)];
        }
        place.buildings[0].stock.fill(0);
        place.buildings[0].stock[hardwood] = loads;
        if upkeep {
            place.buildings[0].stock[hardwood] += 20;
            place.buildings[0].stock[good_at(&rules, "hemp")] += 50;
            place.buildings[0].stock[good_at(&rules, "iron_tools")] = 20;
        }
        prepare_test_people(place);
        rehydrate_market_prices(&rules, &mut state).unwrap();
        let day = run_daily_economy(
            &rules,
            &mut state,
            Date {
                year: 768,
                month: 4,
                day: 15,
                hour: 12,
            },
        )
        .unwrap();
        // Upkeep met: daily work factor 1000‰ takes 25 hardwood, makes 10 hewn_timber_hard and 25 brushwood; without tools or
        // maintenance goods the daily work factor is cut to 500‰ and yields half.
        match (loads, upkeep) {
            (25, true) => {
                assert_eq!((day.produced[beams], day.produced[faggots]), (10, 25));
                assert_eq!(day.recipe_inputs_opened[hardwood], 25);
            }
            (25, false) => assert_eq!((day.produced[beams], day.produced[faggots]), (5, 12)),
            _ => assert_eq!((day.produced[beams], day.produced[faggots]), (0, 0)),
        }
    }
}
