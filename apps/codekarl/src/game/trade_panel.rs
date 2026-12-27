//! Hourly vehicles and jobs for each pop's panel.
use std::collections::BTreeMap;

use super::expedition_panel::{self, VehicleView};
use ck_economy::{EconomyState, JobKind, Rules};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct JobView {
    pub label: String,
    pub state: &'static str,
    pub done: Option<u64>,
    pub lacks: Vec<(String, u64)>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PopTrade {
    pub place: String,
    pub pop: u32,
    pub vehicles: Vec<VehicleView>,
    pub jobs: Vec<JobView>,
}

#[expect(
    clippy::too_many_lines,
    reason = "Single-pass per-place bucketing of vehicles, jobs and expeditions into per-pop panel views."
)]
pub(crate) fn build(state: &EconomyState, rules: &Rules, now: u64) -> Vec<PopTrade> {
    let total_pops: usize = state.places.iter().map(|place| place.pops.len()).sum();
    let mut views = Vec::with_capacity(total_pops);
    for (home, place) in state.places.iter().enumerate() {
        let pop_count = place.pops.len();
        if place.trade.vehicles.is_empty()
            && place.trade.jobs.is_empty()
            && place.trade.expeditions.is_empty()
        {
            for index in 0..pop_count {
                let Ok(pop) = u32::try_from(index) else {
                    continue;
                };
                views.push(PopTrade {
                    place: place.id.clone(),
                    pop,
                    vehicles: Vec::new(),
                    jobs: Vec::new(),
                });
            }
            continue;
        }
        let mut vehicles_by_pop: Vec<Vec<VehicleView>> = vec![Vec::new(); pop_count];
        let mut vehicle_slot_by_pop: Vec<BTreeMap<u64, usize>> = vec![BTreeMap::new(); pop_count];
        for v in &place.trade.vehicles {
            let slot = v.pop as usize;
            if slot < pop_count
                && let Some(view) = expedition_panel::vehicle_base(place, v, rules)
            {
                let pos = vehicles_by_pop[slot].len();
                vehicle_slot_by_pop[slot].entry(view.number).or_insert(pos);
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
            if slot >= pop_count {
                continue;
            }
            if let Some(panel) = expedition_panel::build(state, home, trip, rules, now) {
                for vehicle in panel.vehicles {
                    if let Some(&pos) = vehicle_slot_by_pop[slot].get(&vehicle.number) {
                        vehicles_by_pop[slot][pos] = vehicle;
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
        for (index, (vehicles, jobs)) in vehicles_by_pop.into_iter().zip(jobs_by_pop).enumerate() {
            let Ok(pop) = u32::try_from(index) else {
                continue;
            };
            views.push(PopTrade {
                place: place.id.clone(),
                pop,
                vehicles,
                jobs,
            });
        }
    }
    views
}
