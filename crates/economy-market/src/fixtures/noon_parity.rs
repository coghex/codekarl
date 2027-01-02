//! Noon and supper beside the same steps without their shortcuts, for the parity tests of batch 19.

use std::collections::BTreeMap;

use ck_economy::fixtures::{
    self,
    noon_places::{prefix, prices},
};
use ck_economy::internal::testing::run_noon_consumption_segments;
use ck_economy::{
    contracts::PlaceAssetStage, food_energy, population::Population, resolve_owner_shares,
    resolved_owner_shares_readonly, run_supper, run_supper_staged,
};
use ck_sim::{Canonical, Date};

use crate::{EconomyState, PlaceState, PopState, Rules, market_orders::daily_market_orders};

#[must_use]
pub fn roomy_rules(camp_places: u16, farm_places: u16) -> Rules {
    let mut rules = fixtures::shipped();
    rules.hire_pm = 1000;
    rules.leave_pm = 0;
    for good in &mut rules.goods {
        good.volume_ml = 1;
        good.pop_limit_milli = 1_000_000_000;
    }
    for (building_id, job_id, places) in [
        ("lumber_camp", "fellers", camp_places),
        ("farm", "peasant_labour", farm_places),
    ] {
        let building = rules
            .buildings
            .iter_mut()
            .find(|item| item.id == building_id)
            .expect("building exists");
        let job = building.methods[0]
            .jobs
            .iter_mut()
            .find(|item| item.id == job_id)
            .expect("job exists");
        (job.places, job.sex_target, job.sex_max) = (places, None, None);
    }
    rules
}

#[must_use]
pub fn snapshot_stages(state: &EconomyState) -> Vec<PlaceAssetStage> {
    state
        .places
        .iter()
        .map(|place| {
            ck_economy::internal::market_tests::snapshot_for_book(place, &state.contracts).unwrap()
        })
        .collect()
}

pub fn verify_p4_read_parity(rules: &Rules, place: &PlaceState) {
    let mut owned_copy = place.clone();
    let expected_owners: Vec<Vec<u64>> = (0..place.buildings.len())
        .map(|index| resolve_owner_shares(&mut owned_copy, index).unwrap())
        .collect();
    for (index, expected) in expected_owners.iter().enumerate() {
        let (actual, abandoned) = resolved_owner_shares_readonly(place, index).unwrap();
        assert_eq!(&actual, expected);
        assert_eq!(abandoned, owned_copy.buildings[index].abandoned);
    }

    let food_ctx = food_energy::PlaceFoodContext::new(rules, place).unwrap();
    for pop_index in 0..place.pops.len() {
        assert_eq!(
            food_ctx.held_kcal(rules, place, pop_index),
            food_energy::held_kcal(rules, place, pop_index, &expected_owners)
        );
    }
    daily_market_orders(rules, place).unwrap();
}

#[expect(
    clippy::must_use_candidate,
    reason = "a test may need the comparison alone"
)]
pub fn assert_noon_and_supper_match_unoptimized(
    rules: &Rules,
    base: &EconomyState,
    noon_date: Date,
    threads: usize,
) -> (EconomyState, EconomyState) {
    let evening = Date {
        hour: 18,
        ..noon_date
    };
    let rows = prices(base);
    let stage_arg = snapshot_stages(base);
    let mut segs = prefix(rules);
    let mut noon_state = base.clone();
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap()
        .install(|| {
            run_noon_consumption_segments(
                rules,
                &mut noon_state,
                noon_date,
                &rows,
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                Some(&mut segs),
                Some(stage_arg),
            )
            .unwrap();
            noon_state
                .supper
                .finish_noon(rules, &noon_state.places)
                .unwrap();

            for place in &noon_state.places {
                verify_p4_read_parity(rules, place);
            }

            let mut control = noon_state.clone();
            let mut staged = noon_state.clone();
            let expected = run_supper(rules, &mut control, evening, &BTreeMap::new()).unwrap();
            let actual = run_supper_staged(
                rules,
                &mut staged,
                &noon_state.places,
                evening,
                &BTreeMap::new(),
            )
            .unwrap();
            assert_eq!(actual, expected);
            assert_eq!(staged.to_bytes().unwrap(), control.to_bytes().unwrap());
            (control, staged)
        })
}

pub fn set_men_pop(pop: &mut PopState, id: u64, kind: &str, men: u64) {
    pop.id = ck_sim::pop_id(id);
    kind.clone_into(&mut pop.kind);
    pop.cells = Population::default();
    pop.cells.men.adults = men;
    pop.workers = men;
    pop.dependents = 0;
    pop.consumption.hearth_milli = men * 1000;
}
