//! Shared trade-look fixtures and the table of routes.

use super::*;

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
