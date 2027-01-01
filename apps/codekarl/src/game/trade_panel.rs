//! Hourly vehicles and jobs for each pop's panel.
use std::sync::Arc;

use super::{
    expedition_map::{self, ExpeditionMap},
    expedition_panel::{self, PanelRulesCache, VehicleView},
};
use ck_economy::{EconomyState, Job, JobKind, PlaceState, Rules, TakenApart, Vehicle};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct JobView {
    pub label: String,
    pub state: &'static str,
    pub done: Option<u64>,
    pub lacks: Vec<(String, u64)>,
}
/// A vehicle that the pop took apart for its fire or for food.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TakenView {
    pub number: u64,
    pub kind: String,
    pub hour: u64,
    pub for_food: bool,
    pub parts: Vec<(String, u64)>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PopTrade {
    pub place: String,
    pub pop: u32,
    pub vehicles: Vec<VehicleView>,
    pub jobs: Vec<JobView>,
    pub taken: Vec<TakenView>,
}

struct PlaceRange {
    id: String,
    pop_kinds: Vec<String>,
    prev_vehicles: Vec<Vehicle>,
    prev_jobs: Vec<Job>,
    prev_taken: Vec<TakenApart>,
    had_expeditions: bool,
    start: usize,
    len: usize,
}

/// Shared hourly snapshot cache for expedition maps and per-pop trade panels under one immutable
/// [`Rules`] instance.
///
/// Builds each active expedition's [`expedition_panel::PanelView`] once for both readbacks and
/// skips rebuilding places whose vehicles, jobs, pop kinds, and absence of expeditions are
/// unchanged, returning the previous `Arc<Vec<PopTrade>>` whenever no place changed.
pub(crate) struct TradeSnapshotCache {
    rules_cache: PanelRulesCache,
    empty_expeditions: Arc<Vec<ExpeditionMap>>,
    prev_pop_trade: Arc<Vec<PopTrade>>,
    place_ranges: Vec<PlaceRange>,
    initialized: bool,
}

impl TradeSnapshotCache {
    pub(crate) fn new(rules: &Rules) -> Self {
        Self {
            rules_cache: PanelRulesCache::new(rules),
            empty_expeditions: Arc::new(Vec::new()),
            prev_pop_trade: Arc::new(Vec::new()),
            place_ranges: Vec::new(),
            initialized: false,
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Coordinates layout verification, per-place unchanged fast path, and shared expedition building."
    )]
    pub(crate) fn build(
        &mut self,
        state: &EconomyState,
        rules: &Rules,
        now: u64,
        include_expeditions: bool,
    ) -> (Arc<Vec<ExpeditionMap>>, Arc<Vec<PopTrade>>) {
        let mut trips = Vec::new();
        let layout_matches = self.initialized
            && state.places.len() == self.place_ranges.len()
            && state
                .places
                .iter()
                .zip(&self.place_ranges)
                .all(|(place, range)| {
                    place.id == range.id && place.pops.len() == range.pop_kinds.len()
                });

        if layout_matches {
            let mut updates: Vec<(usize, Vec<PopTrade>)> = Vec::new();
            for (home, place) in state.places.iter().enumerate() {
                let range = &mut self.place_ranges[home];
                let pop_kinds_unchanged = place
                    .pops
                    .iter()
                    .zip(&range.pop_kinds)
                    .all(|(pop, kind)| pop.kind == *kind);
                if place.trade.expeditions.is_empty()
                    && !range.had_expeditions
                    && pop_kinds_unchanged
                    && place.trade.vehicles == range.prev_vehicles
                    && place.trade.jobs == range.prev_jobs
                    && place.trade.taken_apart == range.prev_taken
                {
                    continue;
                }
                let rows = if nothing_to_show(place) {
                    build_empty_place_rows(place)
                } else {
                    build_active_place_rows(
                        state,
                        home,
                        place,
                        rules,
                        now,
                        &self.rules_cache,
                        include_expeditions.then_some(&mut trips),
                    )
                };
                if !pop_kinds_unchanged {
                    range.pop_kinds = place.pops.iter().map(|pop| pop.kind.clone()).collect();
                }
                if place.trade.vehicles != range.prev_vehicles {
                    range.prev_vehicles.clone_from(&place.trade.vehicles);
                }
                if place.trade.jobs != range.prev_jobs {
                    range.prev_jobs.clone_from(&place.trade.jobs);
                }
                if place.trade.taken_apart != range.prev_taken {
                    range.prev_taken.clone_from(&place.trade.taken_apart);
                }
                range.had_expeditions = !place.trade.expeditions.is_empty();
                if rows.as_slice() != &self.prev_pop_trade[range.start..range.start + range.len] {
                    updates.push((home, rows));
                }
            }
            if !updates.is_empty() {
                let mut next = (*self.prev_pop_trade).clone();
                for (home, rows) in updates {
                    let range = &self.place_ranges[home];
                    debug_assert_eq!(rows.len(), range.len);
                    for (slot, row) in next[range.start..range.start + range.len]
                        .iter_mut()
                        .zip(rows)
                    {
                        *slot = row;
                    }
                }
                self.prev_pop_trade = Arc::new(next);
            }
        } else {
            let total_pops: usize = state.places.iter().map(|place| place.pops.len()).sum();
            let mut views = Vec::with_capacity(total_pops);
            self.place_ranges.clear();
            self.place_ranges.reserve(state.places.len());
            for (home, place) in state.places.iter().enumerate() {
                let start = views.len();
                let rows = if nothing_to_show(place) {
                    build_empty_place_rows(place)
                } else {
                    build_active_place_rows(
                        state,
                        home,
                        place,
                        rules,
                        now,
                        &self.rules_cache,
                        include_expeditions.then_some(&mut trips),
                    )
                };
                let len = rows.len();
                views.extend(rows);
                self.place_ranges.push(PlaceRange {
                    id: place.id.clone(),
                    pop_kinds: place.pops.iter().map(|pop| pop.kind.clone()).collect(),
                    prev_vehicles: place.trade.vehicles.clone(),
                    prev_jobs: place.trade.jobs.clone(),
                    prev_taken: place.trade.taken_apart.clone(),
                    had_expeditions: !place.trade.expeditions.is_empty(),
                    start,
                    len,
                });
            }
            self.prev_pop_trade = Arc::new(views);
            self.initialized = true;
        }

        let expeditions = if trips.is_empty() {
            Arc::clone(&self.empty_expeditions)
        } else {
            trips.sort_by_key(|trip| trip.number);
            Arc::new(trips)
        };
        (expeditions, Arc::clone(&self.prev_pop_trade))
    }
}

fn nothing_to_show(place: &PlaceState) -> bool {
    let trade = &place.trade;
    trade.vehicles.is_empty()
        && trade.jobs.is_empty()
        && trade.expeditions.is_empty()
        && trade.taken_apart.is_empty()
}

/// The vehicles that a pop took apart in the last month, the last one first.
fn taken_by(place: &PlaceState, rules: &Rules, pop: u32) -> Vec<TakenView> {
    let taken = place.trade.taken_apart.iter().rev();
    let view = |item: &TakenApart| {
        let good = |&(good, units): &(u32, u64)| {
            let good = rules.goods.get(good as usize)?;
            Some((good.id.clone(), units))
        };
        Some(TakenView {
            number: item.number,
            kind: rules.vehicles.get(item.kind as usize)?.id.clone(),
            hour: item.hour,
            for_food: item.for_food,
            parts: item.parts.iter().filter_map(good).collect(),
        })
    };
    taken
        .filter(|item| item.pop == pop)
        .filter_map(view)
        .collect()
}

fn build_empty_place_rows(place: &PlaceState) -> Vec<PopTrade> {
    let pop_count = place.pops.len();
    let mut rows = Vec::with_capacity(pop_count);
    for index in 0..pop_count {
        let Ok(pop) = u32::try_from(index) else {
            continue;
        };
        rows.push(PopTrade {
            place: place.id.clone(),
            pop,
            vehicles: Vec::new(),
            jobs: Vec::new(),
            taken: Vec::new(),
        });
    }
    rows
}

#[expect(
    clippy::too_many_lines,
    reason = "Single-pass per-place bucketing of vehicles, jobs and expeditions into per-pop panel views."
)]
fn build_active_place_rows(
    state: &EconomyState,
    home: usize,
    place: &PlaceState,
    rules: &Rules,
    now: u64,
    rules_cache: &PanelRulesCache,
    mut trips: Option<&mut Vec<ExpeditionMap>>,
) -> Vec<PopTrade> {
    let pop_count = place.pops.len();
    let mut vehicles_by_pop: Vec<Vec<VehicleView>> = vec![Vec::new(); pop_count];
    for v in &place.trade.vehicles {
        let slot = v.pop as usize;
        if slot < pop_count
            && let Some(view) =
                expedition_panel::vehicle_base_cached(place, v, rules, Some(rules_cache))
        {
            vehicles_by_pop[slot].push(view);
        }
    }
    let mut jobs_by_pop: Vec<Vec<JobView>> = vec![Vec::new(); pop_count];
    for job in &place.trade.jobs {
        if job.given_up.is_some() {
            continue;
        }
        let slot = job.pop as usize;
        if slot >= pop_count {
            continue;
        }
        let label = match &job.kind {
            JobKind::Build { vehicle, .. } => rules
                .vehicles
                .get(*vehicle as usize)
                .map(|v| format!("building {}", v.id)),
            JobKind::Replace { vehicle, .. } => place
                .trade
                .vehicles
                .iter()
                .find(|item| item.number == *vehicle)
                .and_then(|item| rules.vehicles.get(item.kind as usize))
                .map(|kind| format!("team for {}", kind.id)),
            JobKind::Trade { plan } => state
                .places
                .get(plan.destination as usize)
                .map(|p| format!("trip to {}", p.id)),
            JobKind::Held { .. } => None,
        };
        let Some(label) = label else { continue };
        let mut lacks: Vec<_> = rules
            .goods
            .iter()
            .zip(&job.need_goods)
            .zip(&job.stock)
            .filter(|((_, need), held)| need > held)
            .map(|((good, need), held)| (good.id.clone(), need - held))
            .collect();
        lacks.extend(
            rules
                .herd_species
                .iter()
                .zip(&job.need_animals)
                .zip(&job.animals)
                .filter(|((_, need), held)| need > held)
                .map(|((animal, need), held)| (animal.animal.clone(), need - held)),
        );
        jobs_by_pop[slot].push(JobView {
            label,
            state: if job.hands.is_some() {
                "building"
            } else {
                "gathering"
            },
            done: job.hands.as_ref().map(|h| h.done),
            lacks,
        });
    }
    for trip in &place.trade.expeditions {
        let slot = trip.trader as usize;
        let panel_and_mv =
            expedition_panel::build_cached(state, home, trip, rules, now, Some(rules_cache));
        if let Some(trips_out) = trips.as_deref_mut() {
            let (panel, map_vehicle) = match panel_and_mv {
                Some((panel, mv)) => {
                    if slot < pop_count {
                        for vehicle in &panel.vehicles {
                            if let Some(existing) = vehicles_by_pop[slot]
                                .iter_mut()
                                .find(|v| v.number == vehicle.number)
                            {
                                *existing = vehicle.clone();
                            }
                        }
                        jobs_by_pop[slot].push(JobView {
                            label: format!("trip to {}", panel.destination),
                            state: panel.phase,
                            done: None,
                            lacks: Vec::new(),
                        });
                    }
                    (Some(panel), expedition_map::MapVehicle::Known(mv))
                }
                None => (None, expedition_map::MapVehicle::Compute),
            };
            if let Some(map_entry) = expedition_map::one_with_panel(trip, rules, map_vehicle, panel)
            {
                trips_out.push(map_entry);
            }
        } else if slot < pop_count
            && let Some((panel, _)) = panel_and_mv
        {
            for vehicle in panel.vehicles {
                if let Some(existing) = vehicles_by_pop[slot]
                    .iter_mut()
                    .find(|v| v.number == vehicle.number)
                {
                    *existing = vehicle;
                }
            }
            jobs_by_pop[slot].push(JobView {
                label: format!("trip to {}", panel.destination),
                state: panel.phase,
                done: None,
                lacks: Vec::new(),
            });
        }
    }
    let mut rows = Vec::with_capacity(pop_count);
    for (index, (vehicles, jobs)) in vehicles_by_pop.into_iter().zip(jobs_by_pop).enumerate() {
        let Ok(pop) = u32::try_from(index) else {
            continue;
        };
        rows.push(PopTrade {
            place: place.id.clone(),
            pop,
            vehicles,
            jobs,
            taken: taken_by(place, rules, pop),
        });
    }
    rows
}

#[cfg(test)]
pub(crate) fn build(state: &EconomyState, rules: &Rules, now: u64) -> Vec<PopTrade> {
    let mut cache = TradeSnapshotCache::new(rules);
    (*cache.build(state, rules, now, false).1).clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ck_economy::{
        Delays, Expedition, ExpeditionVehicle, Group, Hands, Leg, Limiter, Mode, Phase, Plan,
        Speed, Term,
    };
    use ck_sim::exact_ratio::ExactRatio;

    fn fresh_expeditions(state: &EconomyState, rules: &Rules, now: u64) -> Vec<ExpeditionMap> {
        let mut out = Vec::new();
        for (home, place) in state.places.iter().enumerate() {
            for trip in &place.trade.expeditions {
                let panel = expedition_panel::build(state, home, trip, rules, now);
                if let Some(entry) = expedition_map::one_with_panel(
                    trip,
                    rules,
                    expedition_map::MapVehicle::Compute,
                    panel,
                ) {
                    out.push(entry);
                }
            }
        }
        out.sort_by_key(|entry| entry.number);
        out
    }

    fn make_land_leg(distance: i64) -> Leg {
        Leg {
            tide: None,
            mode: Mode::Land,
            terms: vec![Term {
                work: ExactRatio::from(distance),
                speed: Speed::Plain(3000),
            }],
            fixed: ExactRatio::ZERO,
            delays: Delays::Along,
            key: [0; 4],
            path: vec![[0, 0], [100, 0], [100, 200]],
            along: vec![0, 100, 300],
        }
    }

    fn make_test_expedition(
        rules: &Rules,
        number: u64,
        destination: u32,
        vehicle_number: u64,
        vehicle_kind: u32,
    ) -> Expedition {
        let goods = rules.goods.len();
        let oats = rules.goods.iter().position(|g| g.id == "oats").unwrap();
        let mut cargo = vec![0; goods];
        let mut supplies = vec![0; goods];
        cargo[oats] = 1;
        supplies[oats] = 1;
        let people = rules.vehicles[vehicle_kind as usize].crew_full.max(4);
        Expedition {
            number,
            trader: 0,
            plan: Plan {
                market_days: 1,
                back_load: None,
                destination,
                out: vec![make_land_leg(6000)],
                back: vec![make_land_leg(6000)],
                vehicles: vec![0],
                people: vec![(0, people)],
                cargo: cargo.clone(),
                wanted: vec![0; goods],
                supplies: supplies.clone(),
                arrival: Some([100, 200]),
                planned_food_kcal: 0,
                planning_food: ck_economy::food_expedition::FoodRoster::default(),
            },
            groups: vec![Group {
                pop: 0,
                count: people,
                by_building: Vec::new(),
                rows: Vec::new(),
                paid: Vec::new(),
            }],
            vehicles: vec![ExpeditionVehicle {
                number: vehicle_number,
                kind: vehicle_kind,
                worn_hours: ExactRatio::ZERO,
            }],
            cargo: cargo.clone(),
            fleece: std::collections::BTreeMap::new(),
            conditions: ck_economy::herd_condition::Conditions::default(),
            supplies: supplies.clone(),
            food: ck_economy::food_expedition::FoodRoster::default(),
            gone: false,
            fed: None,
            phase: Phase::Outbound,
            traded: false,
            received: vec![0; goods],
            received_live: vec![0; goods],
            received_spoilage: ck_economy::spoilage::Ages::default(),
            sold: vec![0; goods],
            homeward_load: cargo.clone(),
            market_packed_cargo: cargo.clone(),
            market_packed_supplies: supplies.clone(),
            market_appended: vec![0; goods],
            market_departure_bought: cargo.clone(),
            market_departure_supplies: supplies.clone(),
            received_fleece: std::collections::BTreeMap::new(),
            received_conditions: ck_economy::herd_condition::Conditions::default(),
            cargo_spoilage: ck_economy::spoilage::Ages::default(),
            leg: 0,
            done: ExactRatio::from_signed(1, 3),
            pace_pm: rules.expedition.walking_pace_pm,
            limiter: Limiter::Walkers,
            reckoned: supplies.clone(),
            reckoned_cargo: cargo,
            reckoned_mode: Mode::Land,
            left: 100,
            arrived: None,
            daily: false,
            loaded: supplies,
        }
    }

    fn assert_matches_fresh(
        cache: &mut TradeSnapshotCache,
        economy: &EconomyState,
        rules: &Rules,
        now: u64,
        build_expeditions: bool,
    ) -> (Arc<Vec<ExpeditionMap>>, Arc<Vec<PopTrade>>) {
        let (expeditions, pop_trade) = cache.build(economy, rules, now, build_expeditions);
        let expected_expeditions = if build_expeditions {
            fresh_expeditions(economy, rules, now)
        } else {
            Vec::new()
        };
        assert_eq!(*expeditions, expected_expeditions);
        assert_eq!(*pop_trade, build(economy, rules, now));
        (expeditions, pop_trade)
    }

    fn make_build_job(rules: &Rules, vehicle: u32) -> Job {
        let goods = rules.goods.len();
        let species = rules.herd_species.len();
        let mut need_goods = vec![0; goods];
        need_goods[0] = 2;
        Job {
            number: 10,
            pop: 0,
            kind: JobKind::Build {
                vehicle,
                trip: None,
                parts: Vec::new(),
            },
            made: 103,
            need_goods,
            need_animals: vec![0; species],
            stock: vec![0; goods],
            animals: vec![0; species],
            fleece: std::collections::BTreeMap::new(),
            conditions: ck_economy::herd_condition::Conditions::default(),
            hands: None,
            given_up: None,
        }
    }

    fn assert_job_transitions(
        cache: &mut TradeSnapshotCache,
        economy: &mut EconomyState,
        rules: &Rules,
        land_kind: u32,
    ) {
        economy.places[0]
            .trade
            .jobs
            .push(make_build_job(rules, land_kind));
        let (_, t_job_gather) = assert_matches_fresh(cache, economy, rules, 104, true);
        assert_eq!(t_job_gather[0].jobs.len(), 1);
        assert_eq!(t_job_gather[0].jobs[0].state, "gathering");
        assert!(!t_job_gather[0].jobs[0].lacks.is_empty());

        economy.places[0].trade.jobs[0].stock[0] = 2;
        economy.places[0].trade.jobs[0].hands = Some(Hands {
            pop: 0,
            count: 2,
            by_building: Vec::new(),
            rows: Vec::new(),
            started: 105,
            done: 120,
            paid: Vec::new(),
        });
        let (_, t_job_progress) = assert_matches_fresh(cache, economy, rules, 105, true);
        assert_eq!(t_job_progress[0].jobs[0].state, "building");
        assert_eq!(t_job_progress[0].jobs[0].done, Some(120));
        assert!(t_job_progress[0].jobs[0].lacks.is_empty());

        economy.places[0].trade.jobs.clear();
        let (_, t_job_removed) = assert_matches_fresh(cache, economy, rules, 106, true);
        assert!(t_job_removed[0].jobs.is_empty());
    }

    #[test]
    fn cache_reuses_unchanged_pop_trade_arc_and_tracks_all_mutations() {
        let rules = ck_economy::fixtures::shipped();
        let land_kind = u32::try_from(
            rules
                .vehicles
                .iter()
                .position(|v| v.land_pace_pm.is_some())
                .unwrap(),
        )
        .unwrap();
        let mut economy = EconomyState {
            places: vec![
                ck_economy::fixtures::place(&rules, 2),
                ck_economy::fixtures::place(&rules, 1),
            ],
            ..EconomyState::default()
        };
        economy.places[0].id = "alpha".into();
        economy.places[1].id = "beta".into();
        economy.places[0]
            .trade
            .vehicles
            .push(Vehicle::given(&rules, (1, land_kind as usize, 0), |_| true).unwrap());
        let mut cache = TradeSnapshotCache::new(&rules);

        let (e1, t1) = assert_matches_fresh(&mut cache, &economy, &rules, 100, true);

        // Second call with unchanged vehicles/jobs/pops reuses the exact same Arcs.
        let (e2, t2) = assert_matches_fresh(&mut cache, &economy, &rules, 101, true);
        assert!(Arc::ptr_eq(&t1, &t2));
        assert!(Arc::ptr_eq(&e1, &e2));

        // Mutating a vehicle's free flag invalidates that place and matches a fresh build.
        economy.places[0].trade.vehicles[0].free = false;
        let (_, t3) = assert_matches_fresh(&mut cache, &economy, &rules, 102, true);
        assert!(!Arc::ptr_eq(&t2, &t3));

        // Mutating pop.kind updates vehicle owner label cleanly.
        economy.places[0].pops[0].kind = "merchant".into();
        let (_, t4) = assert_matches_fresh(&mut cache, &economy, &rules, 103, false);
        assert_eq!(t4[0].vehicles[0].owner, "merchant");

        // Job creation (gathering), progress (hands started), and removal all invalidate cleanly.
        assert_job_transitions(&mut cache, &mut economy, &rules, land_kind);

        // Active expedition departure, expedition-layer toggle off/on, phase transitions,
        // panel-failure fallback chip, and removal of the last expedition.
        economy.places[0]
            .trade
            .expeditions
            .push(make_test_expedition(&rules, 7, 1, 1, land_kind));
        let (e_out, t_out) = assert_matches_fresh(&mut cache, &economy, &rules, 107, true);
        assert_eq!(e_out.len(), 1);
        assert!(e_out[0].panel.is_some());
        assert_eq!(t_out[0].vehicles[0].expedition, Some(7));

        // Toggling expedition layer off returns empty map chips while preserving pop trade rows.
        let (e_off, t_off) = assert_matches_fresh(&mut cache, &economy, &rules, 108, false);
        assert!(e_off.is_empty());
        assert_eq!(t_off[0].vehicles[0].expedition, Some(7));

        // Phase transitions (Waiting -> Homeward) and toggling layer back on stay exact.
        economy.places[0].trade.expeditions[0].phase = Phase::Waiting;
        let (e_wait, _) = assert_matches_fresh(&mut cache, &economy, &rules, 109, true);
        assert_eq!(e_wait[0].panel.as_ref().unwrap().phase, "waiting");

        economy.places[0].trade.expeditions[0].phase = Phase::Homeward;
        let (e_back, t_back) = assert_matches_fresh(&mut cache, &economy, &rules, 110, true);
        assert_eq!(e_back[0].panel.as_ref().unwrap().phase, "homeward");
        assert_eq!(t_back[0].vehicles[0].expedition, Some(7));

        // Fallback where panel construction fails (invalid destination) while map chip remains.
        economy.places[0].trade.expeditions[0].plan.destination = 99;
        let (e_fallback, _) = assert_matches_fresh(&mut cache, &economy, &rules, 111, true);
        assert_eq!(e_fallback.len(), 1);
        assert!(e_fallback[0].panel.is_none());

        // Restore valid expedition and verify its cached assignment and trip job exist right
        // before clearing expeditions with vehicles, jobs, and pop kinds otherwise unchanged.
        economy.places[0].trade.expeditions[0].plan.destination = 1;
        let (e_restored, t_restored) =
            assert_matches_fresh(&mut cache, &economy, &rules, 112, true);
        assert!(e_restored[0].panel.is_some());
        assert_eq!(t_restored[0].vehicles[0].expedition, Some(7));
        assert!(t_restored[0].jobs.iter().any(|j| j.state == "homeward"));

        // Removing the last expedition clears both its vehicle assignment and trip job.
        economy.places[0].trade.expeditions.clear();
        let (e_cleared, t_cleared) = assert_matches_fresh(&mut cache, &economy, &rules, 113, true);
        assert!(e_cleared.is_empty());
        assert_eq!(t_cleared[0].vehicles[0].expedition, None);
        assert!(t_cleared[0].jobs.is_empty());

        // Removing the vehicle and adding a pop update the cached layout cleanly.
        economy.places[0].trade.vehicles.clear();
        let (_, t5) = assert_matches_fresh(&mut cache, &economy, &rules, 114, true);
        assert!(t5[0].vehicles.is_empty());
        // What its home took apart is the only thing left to show.
        economy.places[0].trade.taken_apart = vec![TakenApart {
            number: 1,
            kind: land_kind,
            pop: 0,
            hour: 113,
            for_food: true,
            parts: vec![(0, 2)],
        }];
        let (_, taken) = assert_matches_fresh(&mut cache, &economy, &rules, 114, true);
        let parts = vec![(rules.goods[0].id.clone(), 2)];
        assert_eq!(taken[0].taken[0].parts, parts);
        assert!(taken[0].taken[0].for_food && taken[1].taken.is_empty());
        let extra_pop = economy.places[1].pops[0].clone();
        economy.places[1].pops.push(extra_pop);
        let (_, t6) = assert_matches_fresh(&mut cache, &economy, &rules, 115, true);
        assert_eq!(t6.len(), 4);
    }
}
