//! Markets round one home, and the roads to them. The whole-day tests of `ck-economy-world` take this file by path.

use super::*;
use crate::choose::trade_looks::run_looks_worked;
use crate::fixtures::world;
use crate::trade_data::{
    self,
    expedition::{Delays, ratio},
};
use ck_economy_consumption::fixtures::{dest_place, home_place, spare, want};

/// A network whose places are `hours` apart, or have no way when that is none.
#[derive(Default)]
pub(super) struct Roads {
    /// The places the first party reaches, and those any other does.
    pub(super) reach: [Vec<String>; 2],
    pub(super) parties: Vec<Party>,
    pub(super) hours: Option<u64>,
    pub(super) broken: bool,
}

impl Roads {
    /// Both parties reach the places numbered in the two lists.
    pub(super) fn reaching(first: &[usize], other: &[usize]) -> Self {
        let ids = |list: &[usize]| list.iter().map(|index| format!("m{index}")).collect();
        Self {
            reach: [ids(first), ids(other)],
            ..Self::default()
        }
    }
}

impl Ways for Roads {
    fn neighbours(&self, _: &str, _: &str) -> bool {
        false
    }
    fn destinations(&mut self, _: &str, party: &Party) -> Result<Vec<String>, String> {
        if !self.parties.contains(party) {
            self.parties.push(party.clone());
        }
        let first = self.parties[0] == *party;
        Ok(self.reach[usize::from(!first)].clone())
    }
    fn journey(
        &mut self,
        _: &str,
        _: &str,
        _: &Party,
        _: Modes,
        _: Way,
    ) -> Result<Option<Journey>, String> {
        if self.broken {
            return Err("a broken road".to_owned());
        }
        Ok(self.hours.map(|hours| Journey {
            legs: vec![Leg {
                tide: None,
                mode: Mode::Land,
                terms: Vec::new(),
                fixed: ratio(u128::from(hours), 1),
                delays: Delays::Along,
                key: [0; 4],
                along: Vec::new(),
                path: Vec::new(),
            }],
            arrival: [0, 0],
        }))
    }
    fn freeze(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String> {
        self.journey(home, other, party, modes, way)
    }
}

/// A home whose clergy alone wants fish, and `markets` places after it named by their index, all reported to hold nothing.
pub(super) fn markets(rules: &Rules, markets: usize) -> EconomyState {
    let mut home = home_place(rules, "home", 0, 0);
    want(rules, &mut home, CLERGY, "white_fish", 40);
    spare(rules, &mut home, CLERGY, "barley", 40);
    let market = dest_place(rules, "market", 50, 40);
    let mut places = vec![home];
    for index in 1..=markets {
        let mut place = market.clone();
        place.id = format!("m{index}");
        places.push(place);
    }
    let mut state = world(places);
    for place in &mut state.places {
        place.trade.market_report = Some(vec![0; rules.goods.len()]);
    }
    state
}

pub(super) fn set_look(
    state: &mut EconomyState,
    place: usize,
    pop: usize,
    last: u64,
    rotation: Option<u32>,
) {
    state.places[place].trade.looks.insert(
        trade_data::convert(pop),
        Look {
            last,
            rest: None,
            rotation,
        },
    );
}

/// One hour's looks in which only the clergy of the first place is due: the report, and the markets worked in detail.
pub(super) fn clergy_look(
    rules: &Rules,
    state: &mut EconomyState,
    ways: &mut Roads,
    now: u64,
) -> Result<(LookReport, Vec<usize>), DataError> {
    for place in 0..state.places.len() {
        for pop in 0..state.places[place].pops.len() {
            if (place, pop) != (0, CLERGY) {
                set_look(state, place, pop, now, None);
            }
        }
    }
    let mut report = LookReport::default();
    let worked = run_looks_worked(rules, state, now, ways, &mut report)?;
    assert_eq!(report.looks, 1);
    assert_eq!(report.destinations, worked.len() as u64);
    Ok((report, worked))
}

pub(super) fn rotation(state: &EconomyState) -> Option<u32> {
    state.places[0]
        .trade
        .looks
        .get(&trade_data::convert(CLERGY))
        .and_then(|look| look.rotation)
}
