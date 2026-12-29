use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::expedition::{Delays, room_for_more};
use crate::fixtures::{
    CLERGY, PEASANT, dest_place, good, home_place, rules_with, seed_planning_cells, spare, world,
};
use crate::swap_tests::{account, add_building, own, storehouse};

fn leg(mode: Mode, hours: u64) -> Leg {
    Leg {
        tide: None,
        mode,
        terms: Vec::new(),
        fixed: whole(hours),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    }
}

fn plan(rules: &Rules, destination: usize) -> Plan {
    Plan {
        destination: trade::convert(destination),
        out: Vec::new(),
        back: Vec::new(),
        market_days: 1,
        back_load: None,
        planning_food: crate::food_expedition::FoodRoster::default(),
        planned_food_kcal: 0,
        vehicles: Vec::new(),
        people: vec![(trade::convert(PEASANT), 1)],
        cargo: vec![0; rules.goods.len()],
        wanted: vec![0; rules.goods.len()],
        supplies: vec![0; rules.goods.len()],
        arrival: None,
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Each generated load checks the reference, the real fit and its carrier bound together."
)]
fn generated_return_loads_match_the_original_packing_with_the_real_carriers() {
    let rules = rules_with(&["ox_cart", "covered_wagon", "simple_barge", "currach"]);
    let vehicle = |id: &str, number| ExpeditionVehicle {
        number,
        kind: trade::convert(
            rules
                .vehicles
                .iter()
                .position(|kind| kind.id == id)
                .unwrap(),
        ),
        worn_hours: whole(0),
    };
    let barley = good(&rules, "barley");
    let fish = good(&rules, "white_fish");
    let cattle = good(&rules, "cattle");
    let goods = rules.goods.len();
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let bulk: Vec<_> = rules.goods.iter().map(|good| good.volume_ml).collect();
    let mut whole_fit = false;
    let mut partial_fit = false;
    let mut no_fit = false;
    for (mode, vehicles, people) in [
        (Mode::Land, vec![], 2),
        (
            Mode::Land,
            vec![vehicle("covered_wagon", 1), vehicle("currach", 2)],
            5,
        ),
        (
            Mode::Water,
            vec![vehicle("ox_cart", 1), vehicle("simple_barge", 2)],
            5,
        ),
    ] {
        let legs = [leg(mode, 2), leg(mode, 3), leg(mode, 1)];
        let bounds: Vec<_> = (0..goods)
            .map(|good| carrier_bound(&rules, &vehicles, people, good, mode))
            .collect();
        let mut supplies = vec![0; goods];
        supplies[fish] = 1;
        let empty = vec![0; goods];
        let base = assign_leg(&rules, &vehicles, people, &empty, &supplies, mode).unwrap();
        assert_eq!(base.carried.len(), usize::from(!vehicles.is_empty()));
        let mut animal = empty.clone();
        animal[cattle] = 1;
        let animal_load = assign_leg(&rules, &vehicles, people, &animal, &supplies, mode).unwrap();
        assert_eq!(animal_load.driven.len(), usize::from(mode == Mode::Land));
        if mode == Mode::Water {
            assert_ne!(animal_load.loads, base.loads);
        } else {
            assert_eq!(
                room_for_more(&rules, &vehicles, people, &empty, &supplies, mode, cattle),
                u64::MAX
            );
        }
        // The generated amounts straddle each good's capacity, including cargo
        // that all sold and purchases that already leave no room for a good.
        let amounts = |good: usize| [0, 1, bounds[good].saturating_add(3)];
        for barley_units in amounts(barley) {
            for fish_units in amounts(fish) {
                for cattle_units in amounts(cattle) {
                    for sold in [false, true] {
                        let mut received = empty.clone();
                        received[fish] = fish_units / 2;
                        let mut cargo = empty.clone();
                        cargo[barley] = barley_units;
                        cargo[fish] = fish_units;
                        cargo[cattle] = cattle_units;
                        let given = if sold { &cargo } else { &empty };
                        let fits = |trial: &[u64]| {
                            assign_leg(&rules, &vehicles, people, trial, &supplies, mode).is_some()
                        };
                        let expected = forecast::pack_reference(
                            &received, &cargo, given, &prices, &bulk, &bounds, fits,
                        );
                        let got = pack_return(
                            &rules, &vehicles, people, &legs, &supplies, &prices, &received,
                            &cargo, given, assign_leg,
                        );
                        assert_eq!(
                            got, expected,
                            "{mode:?}, {barley_units}/{fish_units}/{cattle_units}, sold={sold}"
                        );
                        let total = |load: &[u64]| load.iter().sum::<u64>();
                        if !sold && total(&cargo) > 0 {
                            let added = total(&got) - total(&received);
                            whole_fit |= added == total(&cargo);
                            partial_fit |= added > 0 && added < total(&cargo);
                            no_fit |= added == 0;
                        }
                        // Use the initial purchases and the completed loads as
                        // the fixed cargo when checking every candidate above the bound.
                        for loaded in [&received, &got] {
                            for good in [barley, fish, cattle] {
                                let bound = room_for_more(
                                    &rules, &vehicles, people, loaded, &supplies, mode, good,
                                );
                                for extra in (bound.saturating_add(1))..=cargo[good] {
                                    let mut trial = loaded.clone();
                                    trial[good] += extra;
                                    assert!(!fits(&trial), "{mode:?}, good {good}, added {extra}");
                                }
                            }
                        }
                    }
                }
            }
        }
        // The same mode on three legs needs one test for a wholly fitting
        // addition. Nothing unsold and a zero addition need none.
        let mut cargo = empty.clone();
        cargo[fish] = 1;
        let tested = RefCell::new(Vec::new());
        let run = |given: &[u64], received: &[u64]| {
            pack_return(
                &rules,
                &vehicles,
                people,
                &legs,
                &supplies,
                &prices,
                received,
                &cargo,
                given,
                |rules, vehicles, people, trial, supplies, mode| {
                    assert_ne!(trial, received);
                    tested.borrow_mut().push(mode);
                    assign_leg(rules, vehicles, people, trial, supplies, mode)
                },
            )
        };
        assert_eq!(run(&cargo, &empty), empty);
        assert!(tested.borrow().is_empty());
        assert_eq!(run(&empty, &empty), cargo);
        assert_eq!(*tested.borrow(), [mode]);
        tested.borrow_mut().clear();
        let mut full = empty.clone();
        full[fish] = bounds[fish];
        assert_eq!(run(&empty, &full), full);
        assert!(tested.borrow().is_empty());
    }
    assert!(whole_fit && partial_fit && no_fit);
}

fn timing(hours: u64) -> Timing {
    Timing {
        out: Journey {
            legs: vec![leg(Mode::Land, hours)],
            arrival: [0; 2],
        },
        back: Journey {
            legs: Vec::new(),
            arrival: [0; 2],
        },
        paces: (Paces::uniform(1000), Paces::uniform(1000)),
        hours: whole(hours),
        travel: whole(hours),
        home_tick: 0,
        land: whole(hours),
        water: whole(0),
        days: 1,
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Each source uses one fixture across both request orders, hit timing and the error cases."
)]
fn outgoing_age_matches_the_original_draw_from_each_stock_source() {
    let rules = rules_with(&[]);
    let fish = good(&rules, "white_fish");
    let iron = good(&rules, "wrought_iron");
    assert!(rules.goods[fish].spoil_ppm > 0);
    assert_eq!(rules.goods[iron].spoil_ppm, 0);
    let key = trade::convert(fish);
    let short_way = timing(1);
    let long_way = timing(97);
    for source in ["personal", "account", "owned building"] {
        let mut home = crate::fixtures::place(&rules, 2);
        let stock = if source == "owned building" {
            crate::fixtures::target(&rules, &home, CLERGY, "white_fish") + 12
        } else {
            12
        };
        match source {
            "personal" => {
                home.pops[CLERGY].stock[fish] = stock;
                home.pops[CLERGY]
                    .consumption
                    .stock_spoilage
                    .set(key, 900_000);
            }
            "account" => {
                let house = storehouse(&rules, &mut home);
                account(&mut home, house, CLERGY, fish, stock);
                home.buildings[house]
                    .recipe_state
                    .account_spoilage
                    .entry(trade::convert(CLERGY))
                    .or_default()
                    .set(key, 900_000);
            }
            _ => {
                let building = add_building(&rules, &mut home, "monastery", 1);
                own(&mut home, building, CLERGY, 1);
                home.buildings[building].stock[fish] = stock;
                home.buildings[building]
                    .recipe_state
                    .stock_spoilage
                    .set(key, 900_000);
            }
        }
        let state = world(vec![home]);
        let home = CachedPlace::build(&rules, &state, 0).unwrap();
        let view = home.snapshot.trader_view(&rules, &state.places[0], CLERGY);
        let (dest_want, dest_spare) = home.snapshot.place_totals();
        let market = swap::HouseholdMarket {
            want: dest_want.to_vec(),
            surplus: dest_spare.to_vec(),
        };
        let mut evaluation = Evaluation {
            input: LookInputs {
                rules: &rules,
                state: &state,
                now: 0,
                opening: false,
                home: 0,
                pop: CLERGY,
                limit: 168,
                view: &view,
                wants: &[],
                cargo_goods: &cargo_goods(&rules, &view),
                available: None,
                makeable: None,
                home_snapshot: &home.snapshot,
            },
            journey: &mut |_, _, _, _, _| Ok(None),
            observer: &mut (),
            destination: 0,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &vec![0; rules.goods.len()],
            orders: home.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        let mut draw = plan(&rules, 0);
        draw.cargo[iron] = 1;
        draw.cargo[fish] = 8;
        draw.supplies[fish] = 2;
        let mut no_draw = draw.clone();
        no_draw.supplies[fish] += no_draw.cargo[fish];
        no_draw.cargo[fish] = 0;
        let mut short_stock = draw.clone();
        short_stock.cargo[fish] = stock + 1;
        let mut overflow = draw.clone();
        overflow.cargo[fish] = u64::MAX;
        let compare = |evaluation: &mut Evaluation<'_, '_, '_>, plan, timing| {
            let expected = evaluation.forecast_outbound_reference(plan, timing);
            let got = evaluation.forecast_outbound(plan, timing);
            assert_eq!(got, expected, "{source}");
            got
        };
        let error = compare(&mut evaluation, &overflow, &short_way).unwrap_err();
        assert!(evaluation.outbound_ages.is_empty());
        assert_eq!(
            compare(&mut evaluation, &no_draw, &short_way).unwrap().0,
            no_draw.cargo
        );
        assert!(evaluation.outbound_ages.is_empty());
        let first = compare(&mut evaluation, &draw, &short_way).unwrap();
        assert_eq!(evaluation.outbound_ages.len(), 1);
        assert!(
            evaluation.outbound_ages.values().next().unwrap().get(key) > 0,
            "{source}"
        );
        assert_eq!(compare(&mut evaluation, &draw, &short_way).unwrap(), first);
        assert_ne!(
            compare(&mut evaluation, &draw, &long_way).unwrap().0,
            first.0
        );
        assert_eq!(evaluation.outbound_ages.len(), 1);
        assert_eq!(
            compare(&mut evaluation, &no_draw, &short_way).unwrap().0,
            no_draw.cargo
        );
        assert_eq!(evaluation.outbound_ages.len(), 1);
        let short = compare(&mut evaluation, &short_stock, &short_way).unwrap();
        assert_eq!(
            compare(&mut evaluation, &short_stock, &short_way).unwrap(),
            short
        );
        assert_eq!(evaluation.outbound_ages.len(), 2);
        assert_eq!(
            compare(&mut evaluation, &overflow, &short_way).unwrap_err(),
            error
        );
        assert_eq!(evaluation.outbound_ages.len(), 2);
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
        let handoff = crate::fixtures::no_imports(&rules, &mut state);
        let first = ck_sim::GameTime::from_date(ck_sim::Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 6,
        })
        .unwrap()
        .hours();
        let mut observed = Observed::default();
        let report = crate::run_opening(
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

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The same outcomes exercise the complete prefix and destination ranking contract."
)]
fn gathering_preserves_the_observer_and_cache_prefix_and_ranks_the_successes() {
    let (rules, mut state) = tie_fixture();
    let mut later = state.places[1].clone();
    "later".clone_into(&mut later.id);
    state.places.push(later.clone());
    "already cached".clone_into(&mut later.id);
    state.places.push(later);
    let snapshot = |destination| CachedPlace::build(&rules, &state, destination).unwrap();
    let worked = |destination, gain, hours| Worked {
        plan: plan(&rules, destination),
        shape: Shape {
            land: None,
            boat: None,
            crew: Crew::Foot(1),
            boat_only: false,
            out_only: None,
            back_only: None,
        },
        cost: 0,
        gain,
        hours: whole(hours),
        paces: (Paces::uniform(1000), Paces::uniform(1000)),
        new: Vec::new(),
        parts: Vec::new(),
        yearly: 0,
    };
    let early = missing_data("trade.look.journey".into(), "earliest");
    let late = missing_data("trade.look.journey".into(), "later");
    let outcome = |destination, snapshot, worked, event| {
        let mut events = DestinationEvents::default();
        events.observe(LookEvent::Destination);
        if let Some(event) = event {
            events.observe(event);
        }
        DestinationOutcome {
            destination,
            events,
            snapshot,
            worked,
        }
    };
    for existing in [false, true] {
        let mut cache = LookCache::new(state.places.len());
        if existing {
            cache.insert(4, snapshot(4));
        }
        let prior = cache.places[4]
            .as_ref()
            .map(|entry| entry.snapshot.funded_orders().as_ptr());
        let mut observer = Observed::default();
        // The later error is found first and the later successful snapshot is
        // built before the earlier destination reports its failure.
        let later_error = outcome(4, None, Err(late.clone()), None);
        let later_success = outcome(
            3,
            Some(snapshot(3)),
            Ok(Some(worked(3, 11, 2))),
            Some(LookEvent::Plan),
        );
        let failed = outcome(
            2,
            Some(snapshot(2)),
            Err(early.clone()),
            Some(LookEvent::Refused),
        );
        let first = outcome(
            1,
            Some(snapshot(1)),
            Ok(Some(worked(1, 9, 3))),
            Some(LookEvent::Plan),
        );
        let mut best = None;
        assert_eq!(
            gather_destinations(
                &state,
                &mut cache,
                &mut observer,
                &mut best,
                [first, failed, later_success, later_error]
            ),
            Err(early.clone()),
        );
        assert_eq!(
            observer.events,
            [
                LookEvent::Destination,
                LookEvent::Plan,
                LookEvent::Destination,
                LookEvent::Refused
            ]
        );
        assert!(cache.places[1].is_some() && cache.places[2].is_some());
        assert!(cache.places[3].is_none());
        assert_eq!(
            cache.places[4]
                .as_ref()
                .map(|entry| entry.snapshot.funded_orders().as_ptr()),
            prior
        );
    }
    let mut cache = LookCache::new(state.places.len());
    let mut observer = Observed::default();
    let mut best = None;
    let failed = outcome(1, None, Err(early.clone()), None);
    assert_eq!(
        gather_destinations(&state, &mut cache, &mut observer, &mut best, [failed]),
        Err(early)
    );
    assert!(cache.places[1].is_none());
    assert_eq!(observer.events, [LookEvent::Destination]);

    for (gain, hours, winner) in [(11, 9, 2), (9, 1, 1), (10, 2, 2), (10, 4, 1), (10, 3, 2)] {
        let mut cache = LookCache::new(state.places.len());
        let mut best = None;
        let second = outcome(
            2,
            Some(snapshot(2)),
            Ok(Some(worked(2, gain, hours))),
            Some(LookEvent::Plan),
        );
        let first = outcome(
            1,
            Some(snapshot(1)),
            Ok(Some(worked(1, 10, 3))),
            Some(LookEvent::Plan),
        );
        gather_destinations(&state, &mut cache, &mut (), &mut best, [first, second]).unwrap();
        assert_eq!(best.unwrap().0, winner);
        assert!(cache.places[1].is_some() && cache.places[2].is_some());
    }
}

/// The check a trader asks for each load it tries, prepared once, takes just the loads that the packer takes.
#[test]
fn the_prepared_leg_takes_the_loads_the_packer_takes() {
    let rules = rules_with(&["ox_cart", "covered_wagon", "simple_barge", "currach"]);
    let vehicle = |id: &str, number| {
        let kind = rules.vehicles.iter().position(|kind| kind.id == id);
        ExpeditionVehicle {
            number,
            kind: trade::convert(kind.unwrap()),
            worn_hours: whole(0),
        }
    };
    let goods = ["barley", "white_fish", "cattle", "wool"].map(|id| good(&rules, id));
    let wagon = || vec![vehicle("covered_wagon", 1), vehicle("currach", 2)];
    let barge = || vec![vehicle("ox_cart", 1), vehicle("simple_barge", 2)];
    // The last three cannot leave at all: too few people for the crew, nobody to row on foot, and a cart that swims.
    let trips = [
        (Mode::Land, vec![], 3, true),
        (Mode::Land, wagon(), 5, true),
        (Mode::Water, barge(), 5, true),
        (Mode::Land, wagon(), 0, false),
        (Mode::Water, vec![], 3, false),
        (Mode::Water, vec![vehicle("ox_cart", 1)], 5, false),
    ];
    for (mode, vehicles, people, leaves) in trips {
        let mut supplies = vec![0; rules.goods.len()];
        supplies[goods[1]] = 1;
        let leg = LegFit::new(&rules, &vehicles, people, &supplies, mode);
        let (mut taken, mut refused) = (0, 0);
        let mut load = vec![0; rules.goods.len()];
        let steps = goods.map(|good| {
            let most = carrier_bound(&rules, &vehicles, people, good, mode);
            [0, 1, most / 3, most / 2, most, most.saturating_add(1)]
        });
        for turn in 0..6_usize.pow(4) {
            for (place, good) in goods.iter().enumerate() {
                load[*good] = steps[place][turn / 6_usize.pow(trade::convert(place)) % 6];
            }
            let packed = assign_leg(&rules, &vehicles, people, &load, &supplies, mode).is_some();
            assert_eq!(leg.fits(&load), packed, "{mode:?} {load:?}");
            if packed {
                taken += 1;
            } else {
                refused += 1;
            }
        }
        assert_eq!(taken > 0, leaves, "{mode:?} {people}");
        assert!(refused > 0, "{mode:?} {people}");
        // A supply that is a live animal is never packed.
        supplies[goods[2]] = 1;
        let leg = LegFit::new(&rules, &vehicles, people, &supplies, mode);
        assert!(!leg.fits(&vec![0; rules.goods.len()]));
    }
}
