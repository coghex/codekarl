//! A network of fixed hours and a hand-made handoff, for the imports of the start.

use crate::opening::imports::{ImportReport, import_goods};
use ck_economy::fixtures::{good, world};
use ck_economy::internal::opening::expedition::{Hours, whole};
use ck_economy::{DataError, EconomyState, PlaceState, Rules};
use ck_economy_opening_replay::{OPENING_STOCKS_RULE_VERSION, StageAHandoff, StageAPlace};
use ck_economy_trade::{Journey, Modes, Party, Way, Ways};
use std::collections::BTreeMap;

/// A network whose one-way clipped hours between places are given, the same both ways. A pair it lacks has no way.
#[derive(Default)]
pub struct Table {
    hours: BTreeMap<(String, String), u64>,
    /// The hours the opening asked a party to be proved no farther than, in the order asked.
    pub farthest: Vec<Hours>,
}

impl Table {
    pub fn new(ways: &[(&str, &str, u64)]) -> Self {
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
    #[must_use]
    pub fn one_way(mut self, from: &str, to: &str, hours: u64) -> Self {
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

pub fn state(places: Vec<PlaceState>) -> EconomyState {
    world(places)
}

/// The handoff of the state's places in order, with each maker's gross production and surplus of a good: `(place, good, gross, surplus)`.
pub fn handoff(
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

pub fn run(
    rules: &Rules,
    state: &mut EconomyState,
    handoff: &StageAHandoff,
    table: &mut Table,
) -> Result<ImportReport, DataError> {
    import_goods(rules, state, handoff, table, 7)
}

/// Run, and expect success.
pub fn ok(
    rules: &Rules,
    state: &mut EconomyState,
    handoff: &StageAHandoff,
    table: &mut Table,
) -> ImportReport {
    run(rules, state, handoff, table).unwrap()
}
