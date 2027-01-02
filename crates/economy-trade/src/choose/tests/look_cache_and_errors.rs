//! Look cache reuse, failure order, and invalidation.

use super::*;
use crate::TradeOrders as _;
use crate::expedition::{Delays, ratio};
use crate::fixtures::{CLERGY, PEASANT, THIRD, good};
use crate::fixtures::{rules_with, seed_planning_cells, world};
use ck_economy_consumption::fixtures::{dest_place, home_place};
use ck_economy_consumption::fixtures::{spare, want};

struct FixedWays {
    pairs: Vec<(String, String)>,
    hours: u64,
}

impl FixedWays {
    fn leg(&self) -> Leg {
        Leg {
            tide: None,
            mode: Mode::Land,
            terms: Vec::new(),
            fixed: ratio(u128::from(self.hours), 1),
            delays: Delays::Along,
            key: [0; 4],
            along: Vec::new(),
            path: Vec::new(),
        }
    }
}

impl Ways for FixedWays {
    fn neighbours(&self, _: &str, _: &str) -> bool {
        false
    }
    fn destinations(&mut self, home: &str, _: &Party) -> Result<Vec<String>, String> {
        Ok(self
            .pairs
            .iter()
            .filter(|(from, _)| from == home)
            .map(|(_, to)| to.clone())
            .collect())
    }
    fn journey(
        &mut self,
        home: &str,
        other: &str,
        _: &Party,
        _: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String> {
        let key = match way {
            Way::Out => (home.to_owned(), other.to_owned()),
            Way::Back => (other.to_owned(), home.to_owned()),
        };
        Ok(self.pairs.contains(&key).then(|| Journey {
            legs: vec![self.leg()],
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

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture compares fresh and aged stock after retiming the same route."
)]
fn ck539_aged_home_stock_and_retiming_use_the_fresh_count() {
    let mut rules = rules_with(&[]);
    rules.food_energy.basal_pm = 1000;
    rules.food_energy.basal[1] = [[0, 3411]; 2];
    rules.food_energy.expedition_met = 1;
    rules.expedition.pack_g = 80;
    rules.expedition.pack_ml = 80;
    let fish = good(&rules, "white_fish");
    let mut home = home_place(&rules, "home", 8, 8);
    home.pops[PEASANT].stock[fish] = 40;
    let dest = dest_place(&rules, "dest", 30, 50);
    let mut state = world(vec![home, dest]);
    seed_planning_cells(&mut state);
    for good in &mut rules.goods {
        good.kcal = 0;
        good.weight_g = 1;
        good.volume_ml = 1;
    }
    rules.goods[fish].kcal = 370;
    rules.goods[fish].spoil_ppm = 300_000;
    let mut aged = state.clone();
    aged.places[0].pops[PEASANT]
        .consumption
        .stock_spoilage
        .set(trade::convert(fish), 999_999);
    let shape = Shape {
        land: None,
        boat: None,
        crew: Crew::Foot(1),
        boat_only: false,
        out_only: None,
        back_only: None,
    };
    let empty = vec![0; rules.goods.len()];
    for state in [&state, &aged] {
        let mut ways = FixedWays {
            pairs: vec![
                ("home".into(), "dest".into()),
                ("dest".into(), "home".into()),
            ],
            hours: 6,
        };
        let mut cache = LookCache::new(state.places.len());
        let looker = Looker {
            rules: &rules,
            state,
            now: 0,
            ways: &mut ways,
            observer: &mut (),
            cache: &mut cache,
            opening: false,
            reason: "",
            chosen: None,
            rotation: None,
        };
        let view = swap::trader_view(&rules, &state.places[0], PEASANT).unwrap();
        let (dest_want, dest_spare) = swap::place_totals(&rules, &state.places[1]).unwrap();
        let home = CachedPlace::build(looker.rules, looker.state, 0).unwrap();
        let destination = CachedPlace::build(looker.rules, looker.state, 1).unwrap();
        let mut journey = |home: &str, other: &str, party: &Party, modes, way| {
            looker.ways.journey(home, other, party, modes, way)
        };
        let market = swap::HouseholdMarket {
            want: dest_want,
            surplus: dest_spare,
        };
        let mut evaluation = Evaluation {
            input: LookInputs {
                rules: looker.rules,
                state: looker.state,
                now: looker.now,
                opening: looker.opening,
                home: 0,
                pop: PEASANT,
                limit: 100,
                view: &view,
                wants: &[],
                cargo_goods: &cargo_goods(looker.rules, &view),
                available: None,
                makeable: None,
                home_snapshot: &home.snapshot,
                home_entry: &home,
                own_food_parties: &BTreeMap::new(),
            },
            journey: &mut journey,
            observer: looker.observer,
            destination: 1,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &empty,
            orders: destination.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        let settled = evaluation
            .settle(&shape, &[], 1, &empty, &empty, 3)
            .unwrap()
            .unwrap();
        assert_eq!(evaluation.meal_suppers(&settled.timing), 2);
        let units = settled.supplies.units[fish];
        let roster = crate::food_expedition::planning_roster(
            &rules,
            &state.places[0],
            &[(u32::try_from(PEASANT).unwrap(), 1)],
        )
        .unwrap();
        let burn = roster.burn(&rules.food_energy).unwrap();
        assert_eq!(
            crate::food_expedition::fresh_supplies_feed(
                &rules.goods[fish],
                units,
                0,
                settled.timing.home_tick,
                burn
            ),
            Some(true)
        );
        assert_eq!(
            crate::food_expedition::fresh_supplies_feed(
                &rules.goods[fish],
                units - 1,
                0,
                settled.timing.home_tick,
                burn
            ),
            Some(false)
        );
        let retimed = evaluation
            .timing(
                &shape,
                &[],
                1,
                &settled.cargo,
                (&empty, 3),
                &settled.supplies.units,
            )
            .unwrap()
            .unwrap();
        assert_eq!(
            evaluation.supplies_for(&retimed, &shape, &[], 1),
            Some(settled.supplies)
        );
    }
}

#[derive(Default)]
struct TraceCollector(Vec<String>);

impl LookObserver for TraceCollector {
    fn observe(&mut self, _: LookEvent) {}
    fn tracing(&self) -> bool {
        true
    }
    fn trace(&mut self, line: &str) {
        self.0.push(line.to_owned());
    }
}

#[test]
fn first_error_precedence_and_early_no_limit_path() {
    let mut rules = rules_with(&["ox_cart"]);
    let oats = good(&rules, "oats");
    let mut state = world(vec![home_place(&rules, "home", 40, 40)]);
    seed_planning_cells(&mut state);
    state.places[0].pops[PEASANT].id = 77;
    // Enable look_taste check and corrupt market presence (extra good index >= rules.goods.len()
    // -> day_presence returns None -> `market.presence` error).
    state.culture_goods.insert("connachta".into(), Vec::new());
    let extra = rules.goods.len() + 1;
    ck_economy_market::internal::good_market::snapshot(
        &mut state.places[0].market,
        &vec![true; extra],
        &vec![true; extra],
        &vec![1000; extra],
        365,
    )
    .unwrap();
    // Also introduce a competing estate-lock failure: capture an estate hold on pop 0 (`id = 77`).
    state.places[0].pops[PEASANT].stock[oats] = 10;
    state
        .contracts
        .capture_estate(&state.places[0], PEASANT)
        .unwrap();

    let mut ways = FixedWays {
        pairs: Vec::new(),
        hours: 6,
    };
    let mut obs = ();

    // 1) Competing `market.presence` vs `trade.look` (missing pop id in estate hold ->
    // `PlaceEstateLocks::snapshot` returns None): `market.presence` must win, and the
    // `trade.looks` stamp written before `Looker::look` stays persisted.
    let mut s_presence_vs_lock = state.clone();
    s_presence_vs_lock.places[0].pops[PEASANT].id = 999; // breaks PlaceEstateLocks::snapshot
    let err = run_looks(
        &rules,
        &mut s_presence_vs_lock,
        50,
        &[],
        &mut ways,
        &mut obs,
        &BTreeMap::new(),
    )
    .unwrap_err();
    assert_eq!(err.entry, "market.presence");
    assert_eq!(
        s_presence_vs_lock.places[0].trade.looks[&trade::convert(PEASANT)].last,
        50
    );

    // 2) Valid `market.presence` + missing pop id in estate hold -> `trade.look` wins, stamp persisted.
    let mut s_lock_snapshot = state.clone();
    s_lock_snapshot.culture_goods.clear();
    s_lock_snapshot.places[0].pops[PEASANT].id = 999;
    let err = run_looks(
        &rules,
        &mut s_lock_snapshot,
        55,
        &[],
        &mut ways,
        &mut obs,
        &BTreeMap::new(),
    )
    .unwrap_err();
    assert_eq!(err.entry, "trade.look");
    assert_eq!(
        s_lock_snapshot.places[0].trade.looks[&trade::convert(PEASANT)].last,
        55
    );

    // 3) Valid `market.presence` + valid snapshot with hold (10) > stock (0) -> `swap.estate` wins,
    // stamp persisted.
    let mut s_estate = state.clone();
    s_estate.culture_goods.clear();
    s_estate.places[0].pops[PEASANT].stock[oats] = 0;
    let err = run_looks(
        &rules,
        &mut s_estate,
        60,
        &[],
        &mut ways,
        &mut obs,
        &BTreeMap::new(),
    )
    .unwrap_err();
    assert_eq!(err.entry, "swap.estate");
    assert_eq!(
        s_estate.places[0].trade.looks[&trade::convert(PEASANT)].last,
        60
    );

    // 4) Early no-limit path (`limit_hours` removed for all pop kinds) returns Ok(()) without
    // touching malformed `market.presence` or malformed `PlaceEstateLocks::snapshot`.
    rules.expedition.limit_hours.clear();
    let mut s_nolimit = state;
    s_nolimit.places[0].pops[PEASANT].id = 999;
    run_looks(
        &rules,
        &mut s_nolimit,
        70,
        &[],
        &mut ways,
        &mut obs,
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(
        s_nolimit.places[0].trade.looks[&trade::convert(PEASANT)].last,
        70
    );
}

fn cache_test_rules() -> Rules {
    let mut rules = rules_with(&["ox_cart"]);
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 500;
        }
    }
    rules
}

fn funded_dest(rules: &Rules, id: &str, fish: u64, barley: u64) -> PlaceState {
    let mut dest = dest_place(rules, id, fish, barley);
    spare(rules, &mut dest, CLERGY, "oats", 500);
    dest
}

fn three_place_cache_fixture(rules: &Rules) -> (EconomyState, FixedWays) {
    // Place 0 ("home"):
    //   pop 0 (peasant, 0 barley): wants white_fish -> evaluates "near" and "rich" (warming
    //     cache.places[0..=2] and cache.forecasts), then decides None.
    //   pop 1 (clergy): decides None (verifying cache reuse across a no-decision look).
    //   pop 2 (THIRD, cart + 40 barley + 40 fish want): commits to "rich", mutating home's
    //     local market/vehicles and updating Forecasts::spoken["rich"] while "rich" is unchanged.
    //   pop 3 (second profitable trader at home with cart): must see fresh home market AND
    //     fresh Forecasts::spoken["rich"], choosing "near" instead of "rich".
    let mut home = home_place(rules, "home", 40, 40);
    let barley = good(rules, "barley");
    home.pops[PEASANT].stock[barley] = 0; // pop 0 warms cache then decides None

    want(rules, &mut home, THIRD, "white_fish", 40);
    spare(rules, &mut home, THIRD, "barley", 40);
    let mut trader_d = home.pops[THIRD].clone();
    trader_d.id = 201;
    home.pops.push(trader_d);
    for b in &mut home.buildings {
        while b.employment.len() < home.pops.len() {
            b.employment.push(crate::Employment::default());
        }
    }
    let cart = rules
        .vehicles
        .iter()
        .position(|v| v.id == "ox_cart")
        .unwrap();
    let mut counters = crate::TradeCounters {
        vehicles: home.trade.vehicles.len() as u64,
        ..crate::TradeCounters::default()
    };
    trade::give_vehicle(rules, &mut home, &mut counters, THIRD, cart).unwrap();
    trade::give_vehicle(rules, &mut home, &mut counters, 3, cart).unwrap();

    let near = funded_dest(rules, "near", 25, 100);
    let rich = funded_dest(rules, "rich", 50, 100);
    let mut state = world(vec![home, near, rich]);
    state.trade = counters;
    seed_planning_cells(&mut state);

    let ways = FixedWays {
        pairs: vec![
            ("home".into(), "near".into()),
            ("near".into(), "home".into()),
            ("home".into(), "rich".into()),
            ("rich".into(), "home".into()),
        ],
        hours: 6,
    };
    (state, ways)
}

fn chosen_destination(state: &EconomyState, home: usize, pop: usize) -> Option<String> {
    let trade = &state.places[home].trade;
    let dest = trade
        .jobs
        .iter()
        .find(|job| job.pop as usize == pop)
        .and_then(|job| match &job.kind {
            trade::JobKind::Trade { plan } => Some(plan.destination),
            _ => None,
        })
        .or_else(|| {
            trade
                .expeditions
                .iter()
                .find(|expedition| expedition.trader as usize == pop)
                .map(|expedition| expedition.plan.destination)
        })?;
    Some(state.places[dest as usize].id.clone())
}

#[test]
fn ck474_cached_and_uncached_looks_agree_during_a_stay() {
    use crate::expedition_tests::{at, hours, the_plan, tick, two_places};

    let mut rules = cache_test_rules();
    let mut source = two_places(&mut rules);
    let plan = the_plan(&rules, 6, 5);
    source
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut source, at(10, hour));
    }
    let fish = good(&rules, "white_fish");
    let mut waiting = source.places[0].trade.expeditions[0].clone();
    waiting.received[fish] = 3;
    let (mut cached_state, mut cached_ways) = three_place_cache_fixture(&rules);
    cached_state.places[0].trade.expeditions.push(waiting);
    let mut uncached_state = cached_state.clone();
    let mut uncached_ways = FixedWays {
        pairs: cached_ways.pairs.clone(),
        hours: cached_ways.hours,
    };
    let mut cached = LookCache::new(cached_state.places.len());
    let mut uncached = LookCache::disabled(uncached_state.places.len());
    let mut cached_trace = TraceCollector::default();
    let mut uncached_trace = TraceCollector::default();
    let order = [(0, THIRD), (0, 3)];
    let a = run_first_looks_with_cache(
        &rules,
        &mut cached_state,
        240,
        241,
        &order,
        &mut cached_ways,
        &mut cached_trace,
        &mut cached,
    )
    .unwrap();
    let b = run_first_looks_with_cache(
        &rules,
        &mut uncached_state,
        240,
        241,
        &order,
        &mut uncached_ways,
        &mut uncached_trace,
        &mut uncached,
    )
    .unwrap();
    assert_eq!(a, b);
    assert_eq!(cached_state, uncached_state);
    assert_eq!(cached_trace.0, uncached_trace.0);
    assert!(!cached_trace.0.is_empty());
}

#[test]
fn run_looks_cache_reuse_invalidation_and_stale_detection() {
    let rules = cache_test_rules();
    let (base_state, mut ways_cached) = three_place_cache_fixture(&rules);
    let mut ways_uncached = FixedWays {
        pairs: ways_cached.pairs.clone(),
        hours: ways_cached.hours,
    };

    let mut s_cached = base_state.clone();
    let mut s_uncached = base_state.clone();
    let mut cache = LookCache::new(s_cached.places.len());
    let mut disabled = LookCache::disabled(s_uncached.places.len());
    let mut trace_cached = TraceCollector::default();
    let mut trace_uncached = TraceCollector::default();

    run_looks_with_cache(
        &rules,
        &mut s_cached,
        240,
        &[],
        &mut ways_cached,
        &mut trace_cached,
        &mut cache,
    )
    .unwrap();
    run_looks_with_cache(
        &rules,
        &mut s_uncached,
        240,
        &[],
        &mut ways_uncached,
        &mut trace_uncached,
        &mut disabled,
    )
    .unwrap();

    assert_eq!(s_cached, s_uncached);
    assert_eq!(trace_cached.0, trace_uncached.0);
    // pop 2 commits to "rich"; pop 3 must see fresh Forecasts::spoken["rich"] and pick "near".
    assert_eq!(
        chosen_destination(&s_cached, 0, THIRD).as_deref(),
        Some("rich")
    );
    assert_eq!(chosen_destination(&s_cached, 0, 3).as_deref(), Some("near"));
    // Alone (without pop 2's commit), pop 3 would pick "rich" -> proves stale forecasts would fail.
    let mut alone = base_state;
    want(&rules, &mut alone.places[0], THIRD, "white_fish", 0);
    let mut ways_alone = FixedWays {
        pairs: ways_cached.pairs.clone(),
        hours: ways_cached.hours,
    };
    let mut alone_cache = LookCache::new(alone.places.len());
    run_looks_with_cache(
        &rules,
        &mut alone,
        240,
        &[],
        &mut ways_alone,
        &mut (),
        &mut alone_cache,
    )
    .unwrap();
    assert_eq!(chosen_destination(&alone, 0, 3).as_deref(), Some("rich"));

    assert!(
        cache.forecast_builds >= 2,
        "forecasts must be warmed before commit and rebuilt after commit"
    );
    assert!(
        cache.place_builds < disabled.place_builds,
        "cache must reuse snapshots across no-decision looks and unchanged dests ({} vs {})",
        cache.place_builds,
        disabled.place_builds
    );
}

#[test]
fn run_first_looks_cache_reuse_invalidation_and_stale_detection() {
    let rules = cache_test_rules();
    let (base_state, mut ways_cached) = three_place_cache_fixture(&rules);
    let mut ways_uncached = FixedWays {
        pairs: ways_cached.pairs.clone(),
        hours: ways_cached.hours,
    };
    // pop 0 warms cache & decides None -> pop 1 reuses cache & decides None -> pop 2 commits
    // to "rich" -> pop 3 sees fresh home market & fresh Forecasts::spoken["rich"], picks "near".
    let order = vec![(0, 0), (0, 1), (0, THIRD), (0, 3)];

    let mut s_cached = base_state.clone();
    let mut s_uncached = base_state.clone();
    let mut cache = LookCache::new(s_cached.places.len());
    let mut disabled = LookCache::disabled(s_uncached.places.len());
    let mut trace_cached = TraceCollector::default();
    let mut trace_uncached = TraceCollector::default();

    let r_cached = run_first_looks_with_cache(
        &rules,
        &mut s_cached,
        240,
        241,
        &order,
        &mut ways_cached,
        &mut trace_cached,
        &mut cache,
    )
    .unwrap();
    let r_uncached = run_first_looks_with_cache(
        &rules,
        &mut s_uncached,
        240,
        241,
        &order,
        &mut ways_uncached,
        &mut trace_uncached,
        &mut disabled,
    )
    .unwrap();

    assert_eq!(r_cached, r_uncached);
    assert_eq!(s_cached, s_uncached);
    assert_eq!(trace_cached.0, trace_uncached.0);
    assert_eq!(r_cached.jobs, 2);
    assert_eq!(
        chosen_destination(&s_cached, 0, THIRD).as_deref(),
        Some("rich")
    );
    assert_eq!(chosen_destination(&s_cached, 0, 3).as_deref(), Some("near"));
    // Alone, pop 3 picks "rich" -> proves stale forecasts would change pop 3's opening decision.
    let mut alone = base_state;
    let mut ways_alone = FixedWays {
        pairs: ways_cached.pairs.clone(),
        hours: ways_cached.hours,
    };
    let mut alone_cache = LookCache::new(alone.places.len());
    run_first_looks_with_cache(
        &rules,
        &mut alone,
        240,
        241,
        &[(0, 3)],
        &mut ways_alone,
        &mut (),
        &mut alone_cache,
    )
    .unwrap();
    assert_eq!(chosen_destination(&alone, 0, 3).as_deref(), Some("rich"));
    assert_eq!(
        cache.place_builds, 4,
        "3 places warmed once + 1 rebuild of home after pop 2's commit (near/rich stayed cached)"
    );
    assert_eq!(
        cache.forecast_builds, 2,
        "forecasts warmed once before commit, rebuilt once after commit"
    );
    assert!(cache.place_builds < disabled.place_builds);
}
