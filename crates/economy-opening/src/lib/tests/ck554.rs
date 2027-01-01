//! The start of a place: ck554.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::fixtures::{
    CLERGY, PEASANT, dest_place, good, home_place, rules_with, seed_planning_cells, spare, world,
};
use crate::opening_tests::no_imports;

fn leg(mode: Mode, hours: u64) -> Leg {
    Leg {
        tide: None,
        mode,
        terms: Vec::new(),
        fixed: expedition::whole(hours),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Observed {
    events: Vec<LookEvent>,
    trace: Vec<String>,
}

impl LookObserver for Observed {
    fn observe(&mut self, event: LookEvent) {
        self.events.push(event);
    }

    fn tracing(&self) -> bool {
        true
    }

    fn trace(&mut self, line: &str) {
        self.trace.push(line.to_owned());
    }
}

struct TwoWays;

impl TwoWays {
    fn route(home: &str, other: &str) -> Option<Journey> {
        (home == "home" || other == "home").then(|| Journey {
            legs: vec![leg(Mode::Land, 6)],
            arrival: [0, 0],
        })
    }
}

impl Ways for TwoWays {
    fn neighbours(&self, _: &str, _: &str) -> bool {
        false
    }

    fn destinations(&mut self, home: &str, _: &Party) -> Result<Vec<String>, String> {
        Ok(if home == "home" {
            vec!["z-place".into(), "a-place".into()]
        } else {
            vec!["home".into()]
        })
    }

    fn journey(
        &mut self,
        home: &str,
        other: &str,
        _: &Party,
        _: Modes,
        _: Way,
    ) -> Result<Option<Journey>, String> {
        Ok(Self::route(home, other))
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

#[derive(Default)]
struct ParallelWays(AtomicUsize);

impl Ways for ParallelWays {
    fn neighbours(&self, a: &str, b: &str) -> bool {
        TwoWays.neighbours(a, b)
    }

    fn destinations(&mut self, home: &str, party: &Party) -> Result<Vec<String>, String> {
        TwoWays.destinations(home, party)
    }

    fn journey(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String> {
        TwoWays.journey(home, other, party, modes, way)
    }

    fn concurrent_journey(&mut self) -> Option<ConcurrentJourney<'_>> {
        Some(Box::new(|home, other, _, _, _| {
            assert!(rayon::current_thread_index().is_some());
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(TwoWays::route(home, other))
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
        TwoWays.freeze(home, other, party, modes, way)
    }
}

fn tie_fixture() -> (Rules, EconomyState) {
    let mut rules = rules_with(&["ox_cart"]);
    let barley = good(&rules, "barley");
    rules.goods[barley].weight_g = 500;
    let home = home_place(&rules, "home", 40, 40);
    let mut first = dest_place(&rules, "z-place", 25, 100);
    spare(&rules, &mut first, CLERGY, "oats", 500);
    let mut second = first.clone();
    "a-place".clone_into(&mut second.id);
    let mut state = world(vec![home, first, second]);
    seed_planning_cells(&mut state);
    (rules, state)
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The tied-destination fixture compares serial and pooled live and opening choices together."
)]
fn destinations_tie_in_gain_and_time_on_both_pools_and_the_serial_network() {
    let (rules, state) = tie_fixture();
    let run = |ways: &mut dyn Ways| {
        let mut cache = LookCache::new(state.places.len());
        let mut observed = Observed::default();
        let decision = Looker {
            rules: &rules,
            state: &state,
            now: 240,
            ways,
            observer: &mut observed,
            cache: &mut cache,
            opening: false,
            reason: "",
            chosen: None,
            rotation: None,
        }
        .look(0, PEASANT)
        .unwrap();
        let snapshots: Vec<_> = cache
            .places
            .into_iter()
            .map(|slot| {
                slot.map(|entry| {
                    let (want, spare) = entry.snapshot.place_totals();
                    (
                        want.to_vec(),
                        spare.to_vec(),
                        entry.snapshot.funded_orders().clone(),
                    )
                })
            })
            .collect();
        (decision, observed, snapshots)
    };
    let serial = run(&mut TwoWays);
    let Some(Decision::Trade(plan)) = &serial.0 else {
        panic!("fixture chose no trip: {:?}", serial.1);
    };
    assert_eq!(
        plan.destination, 2,
        "a-place wins over the identical z-place"
    );
    assert_eq!(
        serial
            .1
            .events
            .iter()
            .filter(|&&event| event == LookEvent::Destination)
            .count(),
        2
    );
    assert_eq!(serial.1.trace.len(), 1);
    assert!(serial.2.iter().all(Option::is_some));
    for threads in [1, 8] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let parallel = pool.install(|| {
            let mut ways = ParallelWays::default();
            let result = run(&mut ways);
            assert!(ways.0.load(Ordering::Relaxed) > 0);
            result
        });
        assert_eq!(serial, parallel);
    }
    let first_looks = |ways: &mut dyn Ways| {
        let mut state = state.clone();
        let handoff = no_imports(&rules, &mut state);
        let first = ck_sim::GameTime::from_date(Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 6,
        })
        .unwrap()
        .hours();
        let mut observed = Observed::default();
        let report = run_opening(
            &rules,
            &mut state,
            &handoff,
            None,
            first,
            42,
            ways,
            &mut observed,
        )
        .unwrap();
        (report, state, observed)
    };
    let serial_opening = first_looks(&mut TwoWays);
    assert!(serial_opening.2.events.contains(&LookEvent::Destination));
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(8)
        .build()
        .unwrap();
    let parallel_opening = pool.install(|| {
        let mut ways = ParallelWays::default();
        let result = first_looks(&mut ways);
        assert!(ways.0.load(Ordering::Relaxed) > 0);
        result
    });
    assert_eq!(serial_opening, parallel_opening);
}
