//! Fixtures and timeline helpers shared by expedition tests and external economy tests.

use super::*;

/// A level road of 6,000 work at a base speed of 1,500 metres an hour, which takes 4 hours at walking pace (spec 11b.3 rule 8).
pub(super) fn four_hour_road() -> Leg {
    Leg {
        tide: None,
        mode: Mode::Land,
        terms: vec![Term {
            work: ratio(6000, 1),
            speed: Speed::Plain(1500),
        }],
        fixed: ratio(0, 1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    }
}

// These timing witnesses end their first exchange once four fish have been bought.
pub(super) fn first_noon_plan(rules: &Rules, out: u64, back: u64) -> Plan {
    let mut plan = the_plan(rules, out, back);
    plan.wanted[good(rules, "white_fish")] = 4;
    plan
}

/// A leg of `work` over a speed of 1,500 metres an hour and `fixed` hours of delay.
pub(super) fn road(work: u128, fixed: (u128, u128)) -> Leg {
    Leg {
        tide: None,
        mode: Mode::Land,
        terms: vec![Term {
            work: ratio(work, 1),
            speed: Speed::Plain(1500),
        }],
        fixed: ratio(fixed.0, fixed.1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    }
}

/// A trip of the ox-cart and two of the peasant's people that takes one head of cattle to a destination that does not want it and
/// brings it home.
pub(crate) fn cattle_trip(rules: &mut Rules, owns_a_herd: bool) -> EconomyState {
    let mut state = two_places(rules);
    if owns_a_herd {
        // A herd of three of ten is below its standard level of seven.
        cattle_farm(rules, &mut state.places[0], 3, &[(PEASANT, 1)]);
    }
    let mut plan = first_noon_plan(rules, 6, 5);
    plan.cargo = vec![0; rules.goods.len()];
    plan.cargo[good(rules, "cattle")] = 1;
    plan.wanted = vec![0; rules.goods.len()];
    plan.supplies = vec![0; rules.goods.len()];
    plan.supplies[good(rules, "oats")] = 2;
    let made = hours(at(10, 5));
    state.order_trade(rules, 0, PEASANT, plan, made).unwrap();
    state.places[0].trade.jobs[0].animals[0] = 1;
    state
}

pub(crate) fn run_trip(rules: &Rules, state: &mut EconomyState) {
    for hour in 5..24 {
        tick(rules, state, at(10, hour));
    }
}
