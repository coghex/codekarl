//! The fixtures the import cases share: rules and places with the design's isolating conditions, a network of fixed hours, and a
//! hand-made handoff.

use std::collections::BTreeMap;

use crate::choose::{Party, Ways};
use crate::expedition::{Hours, whole};
use crate::opening::imports::{ImportReport, import_goods};
use crate::opening_replay::{OPENING_STOCKS_RULE_VERSION, StageAHandoff, StageAPlace};
use crate::{DataError, EconomyState, PlaceState, Rules};
use crate::{Journey, Modes, Way};

pub(super) use crate::fixtures::good;

/// A network whose one-way clipped hours between places are given, the same both ways. A pair it lacks has no way.
#[derive(Default)]
pub(crate) struct Table {
    hours: BTreeMap<(String, String), u64>,
    /// The hours the opening asked a party to be proved no farther than, in the order asked.
    pub(super) farthest: Vec<Hours>,
}

impl Table {
    pub(crate) fn new(ways: &[(&str, &str, u64)]) -> Self {
        let mut table = BTreeMap::new();
        for (a, b, hours) in ways {
            table.insert(((*a).to_owned(), (*b).to_owned()), *hours);
            table.insert(((*b).to_owned(), (*a).to_owned()), *hours);
        }
        Self {
            hours: table,
            farthest: Vec::new(),
        }
    }

    /// The same table where the way from the first place to the second has these hours, and the way back what it had.
    pub(crate) fn one_way(mut self, from: &str, to: &str, hours: u64) -> Self {
        self.hours.insert((from.to_owned(), to.to_owned()), hours);
        self
    }
}

impl Ways for Table {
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
        home: &str,
        other: &str,
        _party: &Party,
    ) -> Result<Option<Hours>, String> {
        Ok(self
            .hours
            .get(&(home.to_owned(), other.to_owned()))
            .map(|hours| whole(*hours)))
    }

    fn farther_than(
        &mut self,
        _home: &str,
        _other: &str,
        _party: &Party,
        hours: &Hours,
    ) -> Result<bool, String> {
        self.farthest.push(hours.clone());
        Ok(false)
    }
}

/// The shipped rules with the design's isolating conditions: a share of 1000 per-mille, goods days equal to the target days.
pub(super) fn rules() -> Rules {
    let mut rules = crate::fixtures::rules();
    rules.expedition.looks = true;
    rules.expedition.opening.share_pm = [1000, 1000];
    rules.expedition.opening.goods_days = rules.expedition.opening.target_days;
    rules
}

/// A place of one peasant pop of `workers` and `dependents` people, holding nothing but the clothing its year needs, with its
/// derived prices filled.
pub(super) fn place(rules: &Rules, id: &str, workers: u64, dependents: u64) -> PlaceState {
    let mut place = crate::fixtures::place(rules, 1);
    id.clone_into(&mut place.id);
    let pop = &mut place.pops[0];
    pop.workers = workers;
    pop.dependents = dependents;
    pop.cells = crate::population::Population::opening(workers, dependents, false);
    pop.clothing_state.balance_tenths = crate::clothing::daily_need(&pop.cells).unwrap() * 365;
    place.month_opening_prices_milli = place.prices_milli.clone();
    place
}

pub(super) fn state(places: Vec<PlaceState>) -> EconomyState {
    crate::fixtures::world(places)
}

/// The handoff of the state's places in order, with each maker's gross production and surplus of a good: `(place, good, gross, surplus)`.
pub(super) fn handoff(
    rules: &Rules,
    state: &EconomyState,
    makers: &[(&str, &str, u64, u64)],
) -> StageAHandoff {
    let goods = rules.goods.len();
    let mut places: Vec<StageAPlace> = state
        .places
        .iter()
        .map(|place| StageAPlace {
            place_id: place.id.clone(),
            gross_produced: vec![0; goods],
            export_surplus: vec![0; goods],
        })
        .collect();
    for (place, id, gross, surplus) in makers {
        let at = state
            .places
            .iter()
            .position(|item| item.id == *place)
            .unwrap();
        places[at].gross_produced[good(rules, id)] = *gross;
        places[at].export_surplus[good(rules, id)] = *surplus;
    }
    StageAHandoff {
        rule_version: OPENING_STOCKS_RULE_VERSION,
        places,
        staffing: Vec::new(),
        herds: Vec::new(),
    }
}

pub(super) fn run(
    rules: &Rules,
    state: &mut EconomyState,
    handoff: &StageAHandoff,
    table: &mut Table,
) -> Result<ImportReport, DataError> {
    import_goods(rules, state, handoff, table, 7)
}

/// Run, and expect success.
pub(super) fn ok(
    rules: &Rules,
    state: &mut EconomyState,
    handoff: &StageAHandoff,
    table: &mut Table,
) -> ImportReport {
    run(rules, state, handoff, table).unwrap()
}

/// Make the wright's one recipe a recipe of `input` that asks `units` thousandths over `denominator` of it per batch, and `batches` a
/// year (a non-leap year, the level's four places working every day).
pub(super) fn recipe_of(
    rules: &mut Rules,
    input: crate::RecipeInput,
    units: u64,
    denominator: u64,
    batches: u64,
) {
    // No structural material is wanted, so that only the recipe and the tools ask.
    for costs in rules.building_costs.values_mut() {
        for cost in costs.values_mut() {
            *cost = crate::BuildingCost {
                work_days: 1,
                ..crate::BuildingCost::default()
            };
        }
    }
    let wright = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "wright")
        .unwrap();
    let recipe = &mut wright.methods[0].recipes[0];
    recipe.input = input;
    recipe.input_units = units;
    recipe.input_denominator = denominator;
    recipe.work_milli = 4 * 365 * 1000 / batches;
}

/// A wright's workshop of one working level in the place, holding the tools it needs (so that only its recipe asks),
/// and no owner (the peasants' limit then applies). Returns its index.
pub(super) fn add_workshop(rules: &Rules, place: &mut PlaceState) -> usize {
    place.supply_year = 769;
    let index = crate::fixtures::add_building(rules, place, "wright", 1);
    let building = &mut place.buildings[index];
    building.method_levels[0] = 1;
    building
        .level_records
        .push(crate::fixtures::level(0, 0, None, 13));
    building.stock[good(rules, "iron_tools")] = 1;
    index
}
