//! Shared trade-look fixtures and the table of routes.

use super::*;

/// A way of a whole number of hours at every pace, on land.
pub(super) fn fixed(hours: u64) -> Leg {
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

/// A way whose time depends on the pace: `work` hours at walking pace.
pub(super) fn paced(work: u64) -> Leg {
    Leg {
        tide: None,
        mode: Mode::Land,
        terms: vec![Term {
            work: ratio(u128::from(work) * 1000, 1),
            speed: Speed::Plain(1000),
        }],
        fixed: ratio(0, 1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    }
}

/// A table of ways between places by id: `(from, to)` to its legs. What it was asked is kept for the cases that read it.
#[derive(Default)]
pub(super) struct Table {
    pub(super) ways: BTreeMap<(String, String), Vec<Leg>>,
    pub(super) neighbours: Vec<(String, String)>,
    /// Reverses the order the destinations come in.
    pub(super) reverse: bool,
    pub(super) asked: Vec<(String, String, Modes)>,
    /// The parties the ways were asked for, as `(profile, boat only)`.
    pub(super) parties: Vec<(String, bool)>,
    /// Which way each ask was for.
    pub(super) directions: Vec<Way>,
    /// How many ways were asked for with their geometry frozen.
    pub(super) frozen: u32,
    /// Ways with several itineraries to choose from, by `(from, to)`: the network gives the quickest at walking pace on the modes of the kind
    /// it is asked for (the usual route, CK-465), whatever the load.
    pub(super) choices: BTreeMap<(String, String), Vec<Vec<Leg>>>,
    /// Gives no way to a party with no boat (the "cart" party), so that only the shapes that carry a boat are worked.
    pub(super) only_with_a_boat: bool,
}

/// The hours of an itinerary at the paces, or `None` when a leg is by a mode with none.
pub(super) fn at_paces(legs: &[Leg], paces: Paces) -> Option<Hours> {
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
    /// Gives a pair of places several itineraries each way, from which the quickest at walking pace on the modes asked for is the way.
    pub(super) fn either(mut self, a: &str, b: &str, options: Vec<Vec<Leg>>) -> Self {
        self.ways
            .insert((a.to_owned(), b.to_owned()), options[0].clone());
        self.ways
            .insert((b.to_owned(), a.to_owned()), options[0].clone());
        self.choices
            .insert((a.to_owned(), b.to_owned()), options.clone());
        self.choices.insert((b.to_owned(), a.to_owned()), options);
        self
    }

    pub(super) fn both(mut self, a: &str, b: &str, out: Vec<Leg>, back: Vec<Leg>) -> Self {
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

/// The rules of the cases that run with the peasant's own ox-cart and nothing else a trader could build.
pub(super) fn rules() -> Rules {
    rules_with(&["ox_cart"])
}

pub(super) fn look(
    rules: &Rules,
    state: &mut EconomyState,
    ways: &mut Table,
    date: Date,
) -> LookReport {
    seed_planning_cells(state);
    let mut report = LookReport::default();
    run_trade_hour_with_looks(rules, state, date, ways, &mut report).unwrap();
    report
}

pub(super) fn the_job(state: &EconomyState, place: usize) -> Option<&Plan> {
    state.places[place]
        .trade
        .jobs
        .iter()
        .chain(&[])
        .find_map(|job| match &job.kind {
            JobKind::Trade { plan } => Some(&**plan),
            _ => None,
        })
        .or_else(|| {
            state.places[place]
                .trade
                .expeditions
                .first()
                .map(|expedition| &expedition.plan)
        })
}

/// One game hour as the scheduler runs it with looks on: at noon the economy's daily step first, then the trade hour and the looks.
pub(super) fn step(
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

pub(super) fn peasant() -> u32 {
    u32::try_from(PEASANT).unwrap()
}

/// What the plan of the peasant's trip is, panicking if there is none.
pub(super) fn plan_of(state: &EconomyState) -> &Plan {
    the_job(state, 0).expect("a trip was made")
}

/// The hours a trip takes by the plan's own legs at the paces its loads give, worked by the case from the pieces the plan holds and not by
/// the chooser, for a look at hour `now`: the travel hours (the clipped way out plus the clipped way back, which the limit measures, CK-461
/// rule 2) and the round trip with the wait for the noon exchange (what the supplies and the trips a year read, rule 3).
/// The hours of `legs` for a plan's people and vehicles with `load` aboard: each leg at the pace the load gives on its own mode.
pub(super) fn way_hours(
    rules: &Rules,
    state: &EconomyState,
    plan: &Plan,
    legs: &[Leg],
    load: &[u64],
) -> Hours {
    let place = &state.places[0];
    let vehicles: Vec<ExpeditionVehicle> = plan
        .vehicles
        .iter()
        .map(|number| {
            let held = place
                .trade
                .vehicles
                .iter()
                .find(|vehicle| vehicle.number == *number)
                .unwrap();
            ExpeditionVehicle {
                number: *number,
                kind: held.kind,
                worn_hours: ratio(0, 1),
            }
        })
        .collect();
    let people: u64 = plan.people.iter().map(|(_, count)| count).sum();
    let mut total = ratio(0, 1);
    for leg in legs {
        let assigned =
            expedition::assign_leg(rules, &vehicles, people, load, &plan.supplies, leg.mode)
                .expect("the load assigns");
        let (leg_pace, _) = expedition::pace_of(
            rules,
            &vehicles,
            &assigned,
            leg.mode,
            false,
            vehicles.is_empty(),
        );
        total += leg.hours(leg_pace);
    }
    total
}

/// Every pop of every place has looked at hour `last`, with nothing pending.
pub(super) fn all_looked(state: &mut EconomyState, last: u64) {
    for place in &mut state.places {
        for pop in 0..place.pops.len() {
            place.trade.looks.insert(
                u32::try_from(pop).unwrap(),
                Look {
                    last,
                    rest: None,
                    rotation: None,
                },
            );
        }
    }
}

pub(super) fn water(hours: u64) -> Leg {
    Leg {
        mode: Mode::Water,
        ..fixed(hours)
    }
}
