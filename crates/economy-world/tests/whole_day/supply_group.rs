//! Whole days: supply group.

use super::*;
use crate::{Date, Method, RecipeInput};
use ck_economy::internal::opening::owner_shares_readonly;
use ck_economy_opening::internal::fill_starting_employment;
use ck_economy_production::internal::opening::groups;

/// No place is in reach of another.
struct NoWays;

impl Ways for NoWays {
    fn neighbours(&self, _a: &str, _b: &str) -> bool {
        false
    }

    fn destinations(&mut self, _home: &str, _party: &Party) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    fn journey(
        &mut self,
        _home: &str,
        _other: &str,
        _party: &Party,
        _modes: Modes,
        _way: Way,
    ) -> Result<Option<Journey>, String> {
        Ok(None)
    }

    fn freeze(
        &mut self,
        _home: &str,
        _other: &str,
        _party: &Party,
        _modes: Modes,
        _way: Way,
    ) -> Result<Option<Journey>, String> {
        Ok(None)
    }

    fn clipped_hours(
        &mut self,
        _home: &str,
        _other: &str,
        _party: &Party,
    ) -> Result<Option<Hours>, String> {
        Ok(None)
    }

    fn farther_than(
        &mut self,
        _home: &str,
        _other: &str,
        _party: &Party,
        _hours: &Hours,
    ) -> Result<bool, String> {
        Ok(false)
    }
}

fn curing(rules: &Rules) -> &Method {
    rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .iter()
        .find(|method| method.id == "fish_curing")
        .unwrap()
}

#[test]
fn the_owned_curing_group_survives_the_deferred_opening_and_first_noon() {
    let mut rules = shipped();
    rules.expedition.looks = true;
    let mut alternative = curing(&rules).recipes[0].clone();
    alternative.input = RecipeInput::Good("clay".into());
    alternative.input_units = 1;
    alternative.input_denominator = 1000;
    alternative.extra_inputs.clear();
    let definition = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    let curing_index = definition
        .methods
        .iter()
        .position(|method| method.id == "fish_curing")
        .unwrap();
    definition.methods[curing_index].recipes.push(alternative);
    let units = definition.methods[curing_index].size_units;
    let scenario_data = nobles::start_data(None, 0, 0, 1);
    let starts = [StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: nobles::pasture(100, 1000),
    }];
    let date = Date {
        year: 768,
        month: 11,
        day: 1,
        hour: 0,
    };
    let (mut state, _) =
        build_structural_state(&rules, &scenario_data, &starts, date, 42, &BTreeMap::new())
            .unwrap();
    let place = &mut state.places[0];
    let farm = place
        .buildings
        .iter()
        .position(|building| building.kind == "farm")
        .unwrap();
    let building = &mut place.buildings[farm];
    building.method_levels.fill(0);
    building.method_levels[curing_index] = 1;
    building.levels = 1;
    building.units = units;
    building.herds.fill(0);
    building.stock.fill(0);
    building.recipe_state.fleece.clear();
    sync_levels(&rules, building);
    fill_starting_employment(&rules, &mut place.pops, &mut place.buildings);
    let (handoff, _) = complete_stage_a(
        &rules,
        &scenario_data,
        &starts,
        date,
        &OpeningPeople::unnamed(42),
        &mut state,
    )
    .unwrap();
    let place = &state.places[0];
    let building = &place.buildings[farm];
    assert_eq!(building.method_levels[curing_index], 1);
    assert!(building.employment.iter().any(|entry| entry.workers > 0));
    let (shares, abandoned) = owner_shares_readonly(place, farm).unwrap();
    assert!(!abandoned && shares.iter().any(|share| *share > 0));
    let definition = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    assert_eq!(
        groups(
            &rules,
            definition,
            building,
            place.supply_year,
            &place.prices_milli
        )
        .unwrap()[0]
            .recipes
            .len(),
        2
    );
    let mut ways = NoWays;
    let start = ck_sim::GameTime::from_date(date).unwrap().hours();
    run_opening(
        &rules,
        &mut state,
        &handoff,
        None,
        start,
        42,
        &mut ways,
        &mut (),
    )
    .unwrap();
    run_daily_economy(&rules, &mut state, Date { hour: 12, ..date }).unwrap();
}
