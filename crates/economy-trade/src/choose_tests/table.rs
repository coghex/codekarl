//! The table of routes, and the hour of a game that uses it. The whole-day tests of `ck-economy-world` take this file by path.

use super::*;

/// A way of a whole number of hours at every pace, on land.
pub(crate) fn fixed(hours: u64) -> Leg {
    Leg {
        tide: None,
        mode: Mode::Land,
        terms: Vec::new(),
        fixed: ratio(u128::from(hours), 1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    }
}

/// A table of ways between places by id: `(from, to)` to its legs. What it was asked is kept for the cases that read it.
#[derive(Default)]
pub(crate) struct Table {
    pub(crate) ways: BTreeMap<(String, String), Vec<Leg>>,
    pub(crate) neighbours: Vec<(String, String)>,
    /// Reverses the order the destinations come in.
    pub(crate) reverse: bool,
    pub(crate) asked: Vec<(String, String, Modes)>,
    /// The parties the ways were asked for, as `(profile, boat only)`.
    pub(crate) parties: Vec<(String, bool)>,
    /// Which way each ask was for.
    pub(crate) directions: Vec<Way>,
    /// How many ways were asked for with their geometry frozen.
    pub(crate) frozen: u32,
    /// Ways with several itineraries to choose from, by `(from, to)`: the network gives the quickest at walking pace on the modes of the kind
    /// it is asked for (the usual route, CK-465), whatever the load.
    pub(crate) choices: BTreeMap<(String, String), Vec<Vec<Leg>>>,
    /// Gives no way to a party with no boat (the "cart" party), so that only the shapes that carry a boat are worked.
    pub(crate) only_with_a_boat: bool,
}

/// The hours of an itinerary at the paces, or `None` when a leg is by a mode with none.
pub(crate) fn at_paces(legs: &[Leg], paces: Paces) -> Option<Hours> {
    let mut total = ratio(0, 1);
    for leg in legs {
        let pace = paces.on(leg.mode);
        if pace == 0 {
            return None;
        }
        total += leg.hours(pace);
    }
    Some(total)
}

impl Table {
    pub(crate) fn both(mut self, a: &str, b: &str, out: Vec<Leg>, back: Vec<Leg>) -> Self {
        self.ways.insert((a.to_owned(), b.to_owned()), out);
        self.ways.insert((b.to_owned(), a.to_owned()), back);
        self
    }
}

impl Ways for Table {
    fn neighbours(&self, a: &str, b: &str) -> bool {
        self.neighbours
            .iter()
            .any(|(x, y)| (x == a && y == b) || (x == b && y == a))
    }

    fn destinations(&mut self, home: &str, _party: &Party) -> Result<Vec<String>, String> {
        let mut found: Vec<String> = self
            .ways
            .keys()
            .filter(|(from, to)| {
                from == home && self.ways.contains_key(&(to.clone(), home.to_owned()))
            })
            .map(|(_, to)| to.clone())
            .collect();
        if self.reverse {
            found.reverse();
        }
        Ok(found)
    }

    fn journey(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String> {
        self.asked.push((home.to_owned(), other.to_owned(), modes));
        self.parties.push((party.profile.clone(), party.boat_only));
        self.directions.push(way);
        if self.only_with_a_boat && party.profile == "cart" {
            return Ok(None);
        }
        let key = match way {
            Way::Out => (home.to_owned(), other.to_owned()),
            Way::Back => (other.to_owned(), home.to_owned()),
        };
        if let Some(options) = self.choices.get(&key) {
            let quickest = options
                .iter()
                .filter_map(|legs| at_paces(legs, modes.usual_paces()).map(|hours| (hours, legs)))
                .min_by(|a, b| a.0.cmp(&b.0));
            return Ok(quickest.map(|(_, legs)| Journey {
                legs: legs.clone(),
                arrival: [0, 0],
            }));
        }
        Ok(self.ways.get(&key).map(|legs| Journey {
            legs: legs.clone(),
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
        self.frozen += 1;
        self.journey(home, other, party, modes, way)
    }
}

/// One game hour as the scheduler runs it with looks on: at noon the economy's daily step first, then the trade hour and the looks.
pub(crate) fn step(
    rules: &Rules,
    state: &mut EconomyState,
    ways: &mut Table,
    hour: u64,
) -> LookReport {
    let date = date_of(hour);
    seed_planning_cells(state);
    if date.hour == 12 {
        let prices: Vec<Vec<u64>> = state
            .places
            .iter()
            .map(|p| p.prices_milli.clone())
            .collect();
        for (place, opening) in state.places.iter_mut().zip(&prices) {
            trade::take_waiting(rules, place, opening).unwrap();
        }
        swap::run_noon_exchange(rules, state, &prices, &BTreeMap::new(), hour).unwrap();
        for place in &mut state.places {
            trade::start_ready(rules, place, &mut state.trade, hour, true).unwrap();
            trade::count_days_away(place);
        }
    }
    if date.hour == 18 {
        for place in &mut state.places {
            expedition::feed(rules, place, hour).unwrap();
        }
    }
    let mut report = LookReport::default();
    run_trade_hour_with_looks(rules, state, date, ways, &mut report).unwrap();
    report
}
