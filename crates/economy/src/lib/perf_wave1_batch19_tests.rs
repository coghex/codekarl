//! Parity checks comparing Wave-1 P4/P5 paths against unoptimized Batch 19 rules
//! (CK-744 shared-store orders, 900/100 splits, unused shares, skipped lords, staged contracts,
//! CK-745 staffing changes, and speculative supper retry error ordering).

use super::*;
use crate::contracts::{Contract, ContractBook, Credit, Period, PlaceAssetStage, Schedule};
use crate::place_hiring::{FillInputs, fill_places};
use crate::population::{Population, Sex};
use crate::{
    food_energy, food_targets, market_orders, resolved_owner_shares_readonly, run_supper,
    run_supper_staged,
};
use ck_sim::{Canonical, GameTime};

fn roomy_rules(camp_places: u16, farm_places: u16) -> Rules {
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

fn snapshot_stages(state: &EconomyState) -> Vec<PlaceAssetStage> {
    state
        .places
        .iter()
        .map(|place| PlaceAssetStage::snapshot_for_book(place, &state.contracts).unwrap())
        .collect()
}

fn verify_p4_read_parity(rules: &Rules, place: &PlaceState) {
    let mut owned_copy = place.clone();
    let expected_owners: Vec<Vec<u64>> = (0..place.buildings.len())
        .map(|index| crate::resolve_owner_shares(&mut owned_copy, index).unwrap())
        .collect();
    for (index, expected) in expected_owners.iter().enumerate() {
        let (actual, abandoned) = resolved_owner_shares_readonly(place, index).unwrap();
        assert_eq!(&actual, expected);
        assert_eq!(abandoned, owned_copy.buildings[index].abandoned);
    }

    let food_ctx = food_energy::PlaceFoodContext::new(rules, place).unwrap();
    let mut shares_slot = None;
    for pop_index in 0..place.pops.len() {
        assert_eq!(
            food_targets::live_food_targets_with_shares(rules, place, pop_index, &mut shares_slot)
                .unwrap(),
            food_targets::live_food_targets(rules, place, pop_index).unwrap()
        );
        assert_eq!(
            food_ctx.held_kcal(rules, place, pop_index),
            food_energy::held_kcal(rules, place, pop_index, &expected_owners)
        );
    }
    market_orders::daily_market_orders(rules, place).unwrap();
}

fn assert_noon_and_supper_match_unoptimized(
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
            run_noon_consumption(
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

fn set_men_pop(pop: &mut crate::PopState, id: u64, kind: &str, men: u64) {
    pop.id = ck_sim::pop_id(id);
    pop.kind = kind.to_owned();
    pop.cells = Population::default();
    pop.cells.men.adults = men;
    pop.workers = men;
    pop.dependents = 0;
    pop.consumption.hearth_milli = men * 1000;
}

fn build_batch19_hospitality_and_split_world(
    rules: &Rules,
    lord_first: bool,
    lord_hands: u64,
    partner_hands: u64,
) -> EconomyState {
    let oats = fixtures::good(rules, "oats");
    let barley = fixtures::good(rules, "barley");
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();

    // Place 0 ("zeta"): co-owned farm with a 900/100 (or 100/900) split, a noble lord who is
    // skipped in pass 1 under winter hospitality, a peasant partner, a client feeding the lord in
    // pass 2, plus a paused co-owned estate farm whose contracts are staged from noon to supper.
    let mut zeta = fixtures::place(rules, 3);
    zeta.id = "zeta".to_owned();
    zeta.buildings.clear();
    for pop in &mut zeta.pops {
        pop.employment.clear();
    }
    let extra = zeta.pops[2].clone();
    zeta.pops.push(extra);
    let (lord_slot, partner_slot) = if lord_first { (0, 1) } else { (1, 0) };
    set_men_pop(&mut zeta.pops[lord_slot], 1, "noble", 10);
    set_men_pop(&mut zeta.pops[partner_slot], 2, "peasant", 10_000);
    set_men_pop(&mut zeta.pops[2], 3, "peasant", 500);
    set_men_pop(&mut zeta.pops[3], 4, "peasant", 10);
    zeta.pops[2].stock[oats] = 200;
    zeta.pops[partner_slot].consumption.food_part_pm = 299;

    let shared_farm = swap_tests::add_building(rules, &mut zeta, "farm", 1);
    swap_tests::own(&mut zeta, shared_farm, lord_slot, lord_hands);
    swap_tests::own(&mut zeta, shared_farm, partner_slot, partner_hands);
    zeta.buildings[shared_farm].stock[oats] = 1_000;
    zeta.buildings[shared_farm].herds = vec![0; rules.herd_species.len()];
    zeta.buildings[shared_farm].herds[cattle] = 10;

    let estate_farm = swap_tests::add_building(rules, &mut zeta, "farm", 1);
    swap_tests::own(&mut zeta, estate_farm, partner_slot, 9);
    swap_tests::own(&mut zeta, estate_farm, 3, 1);
    zeta.buildings[estate_farm].stock[barley] = 120;
    zeta.buildings[estate_farm].paused_owners =
        BTreeMap::from([(u32::try_from(partner_slot).unwrap(), 900)]);

    // Place 1 ("alpha"): 900/100 shared farm where the first owner already has full home stores
    // (unused shares), leaving the remainder for the second co-owner in either order.
    let mut alpha = fixtures::place(rules, 2);
    alpha.id = "alpha".to_owned();
    alpha.buildings.clear();
    for pop in &mut alpha.pops {
        pop.employment.clear();
    }
    let (a_slot, b_slot) = if lord_first { (0, 1) } else { (1, 0) };
    set_men_pop(&mut alpha.pops[a_slot], 5, "peasant", 10_000);
    set_men_pop(&mut alpha.pops[b_slot], 6, "peasant", 10_000);
    alpha.pops[a_slot].stock[oats] = 5_000_000;
    let alpha_farm = swap_tests::add_building(rules, &mut alpha, "farm", 1);
    swap_tests::own(&mut alpha, alpha_farm, a_slot, 9);
    swap_tests::own(&mut alpha, alpha_farm, b_slot, 1);
    alpha.buildings[alpha_farm].stock[oats] = 1_000;

    let mut state = fixtures::world(vec![zeta, alpha]);
    let yesterday = Date {
        year: 768,
        month: 11,
        day: 30,
        hour: 18,
    };
    state.supper.last_completed = Some(GameTime::from_date(yesterday).unwrap().hours());

    // Add winter hospitality clientship + estate capture (staged contracts).
    let start = Date {
        year: 768,
        month: 3,
        day: 1,
        hour: 12,
    };
    let mut contracts = ContractBook::default();
    let lord_id = state.places[0].pops[lord_slot].id;
    let client_id = state.places[0].pops[2].id;
    contracts.credit.insert(lord_id, Credit::new(500).unwrap());
    contracts
        .credit
        .insert(client_id, Credit::new(500).unwrap());
    contracts
        .insert(Contract {
            kind: "base_clientship".to_owned(),
            parties: [lord_id, client_id],
            start: GameTime::from_date(start).unwrap().hours(),
            number: 0,
            schedule: Schedule::new(start, Period::Monthly, Some(84)).unwrap(),
            directions: Vec::new(),
        })
        .unwrap();
    contracts.capture_estate(&state.places[0], 3).unwrap();
    swap_tests::own(&mut state.places[0], estate_farm, 3, 0);
    swap_tests::leave_nobody(&mut state.places[0], 3);
    state.contracts = contracts;
    state.next_pop_serial = 7;
    state
}

#[test]
fn batch19_staged_supper_matches_unoptimized_for_orders_splits_unused_skipped_lord_and_contracts() {
    let mut rules = roomy_rules(20, 80);
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    for item in &mut rules.herd_species[cattle].yields {
        item.units = 1;
    }
    let oats = fixtures::good(&rules, "oats");
    let dec1_noon = Date {
        year: 768,
        month: 12,
        day: 1,
        hour: 12,
    };

    for threads in [1, 8] {
        for lord_first in [true, false] {
            for (lord_hands, partner_hands) in [(9, 1), (1, 9)] {
                let state = build_batch19_hospitality_and_split_world(
                    &rules,
                    lord_first,
                    lord_hands,
                    partner_hands,
                );
                let (_, staged) =
                    assert_noon_and_supper_match_unoptimized(&rules, &state, dec1_noon, threads);

                // The skipped lord stayed in the denominator on Dec 1: the peasant partner took
                // at most its own share (100/1000 or 900/1000), leaving the lord's oats untouched.
                let partner_slot = usize::from(lord_first);
                let partner_oats_left = staged.places[0].buildings[0].stock[oats];
                let expected_taken = if partner_hands == 1 { 100 } else { 900 };
                assert_eq!(partner_oats_left, 1_000 - expected_taken);
                assert!(
                    staged.places[0].pops[partner_slot].stock[oats]
                        + staged.places[0].pops[partner_slot].consumption.pantry_kcal[oats]
                            / rules.goods[oats].kcal
                        <= expected_taken
                );
                // Unused shares in alpha: when the full owner comes first, it wants 0 so the
                // second co-owner takes all 1,000; when B comes first, B is capped at 100.
                let b_slot = usize::from(lord_first);
                let b_drawn = staged.places[1].pops[b_slot].stock[oats]
                    + (staged.places[1].pops[b_slot].consumption.last_food_eaten
                        + staged.places[1].pops[b_slot].consumption.pantry_kcal[oats])
                        / rules.goods[oats].kcal;
                if lord_first {
                    assert_eq!(b_drawn, 1_000);
                    assert_eq!(staged.places[1].buildings[0].stock[oats], 0);
                } else {
                    assert_eq!(b_drawn, 100);
                    assert_eq!(staged.places[1].buildings[0].stock[oats], 900);
                }
            }
        }
    }
}

#[test]
fn batch19_changed_staffing_rebuilds_ownership_and_preserves_p4_p5_parity() {
    let mut rules = roomy_rules(20, 80);
    swap_tests::hire_kinds(&mut rules, "lumber_camp", &["peasant", "labourer"]);
    let oats = fixtures::good(&rules, "oats");
    let mut place = fixtures::place(&rules, 2);
    place.id = "zeta".to_owned();
    set_men_pop(&mut place.pops[0], 1, "peasant", 135);
    set_men_pop(&mut place.pops[1], 2, "peasant", 15);

    let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels[0] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 100_000);
    assert!(place.buildings[farm].employment[0].add_sex_job("peasant_labour", Sex::Man, 61));
    assert!(place.buildings[farm].employment[1].add_sex_job("peasant_labour", Sex::Man, 9));
    place.pops[0].employment[farm] = place.buildings[farm].employment[0].clone();
    place.pops[1].employment[farm] = place.buildings[farm].employment[1].clone();
    place.buildings[farm].stock[oats] = 1_000;

    let camp = swap_tests::add_building(&rules, &mut place, "lumber_camp", 1);
    place.buildings[camp].method_levels[0] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[camp]);
    place.buildings[camp]
        .wage_offers
        .insert("fellers".into(), 100_000);
    place.buildings[camp].owner_type = Some("peasant".into());
    place.buildings[camp].stock[oats] = 500;

    verify_p4_read_parity(&rules, &place);
    let camp_before = resolved_owner_shares_readonly(&place, camp).unwrap().0;
    let farm_before = resolved_owner_shares_readonly(&place, farm).unwrap().0;

    let mut state = fixtures::world(vec![place]);
    let yesterday = Date {
        year: 768,
        month: 10,
        day: 8,
        hour: 18,
    };
    state.supper.last_completed = Some(GameTime::from_date(yesterday).unwrap().hours());
    state.next_pop_serial = 3;

    // Hiring fills both farm (worker-owned) and camp (type-owned) across the two peasant
    // households, shifting farm ownership shares from [871, 129] while keeping camp at [900, 100].
    let named = BTreeMap::from([(
        state.places[0].id.clone(),
        vec![Population::default(); state.places[0].pops.len()],
    )]);
    let fill = FillInputs {
        named: &named,
        nearby: &BTreeMap::new(),
        degree_hours: &BTreeMap::new(),
        placement: None,
    };
    fill_places(&rules, &mut state, &fill).unwrap();

    let updated = &state.places[0];
    assert!(updated.buildings[camp].employment[0].workers > 0);
    assert!(updated.buildings[camp].employment[1].workers > 0);
    assert!(updated.buildings[farm].employment[0].workers > 61);
    assert_eq!(camp_before, vec![900, 100]);
    assert_eq!(farm_before, vec![871, 129]);
    assert_eq!(
        resolved_owner_shares_readonly(updated, camp).unwrap().0,
        vec![900, 100]
    );
    assert_ne!(
        resolved_owner_shares_readonly(updated, farm).unwrap().0,
        farm_before
    );
    verify_p4_read_parity(&rules, updated);

    let noon_date = Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 12,
    };
    for threads in [1, 8] {
        assert_noon_and_supper_match_unoptimized(&rules, &state, noon_date, threads);
    }
}

#[test]
fn batch19_run_supper_staged_speculative_retry_matches_first_error_and_preserves_originals() {
    let rules = roomy_rules(20, 80);
    let oats = fixtures::good(&rules, "oats");
    let noon_date = Date {
        year: 768,
        month: 12,
        day: 1,
        hour: 12,
    };
    let evening = Date {
        hour: 18,
        ..noon_date
    };

    for threads in [1, 8] {
        for first_order in [true, false] {
            let mut base = build_batch19_hospitality_and_split_world(&rules, first_order, 9, 1);
            let rows = prices(&base);
            let stage_arg = snapshot_stages(&base);
            let mut segs = prefix(&rules);
            run_noon_consumption(
                &rules,
                &mut base,
                noon_date,
                &rows,
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                Some(&mut segs),
                Some(stage_arg),
            )
            .unwrap();
            base.supper.finish_noon(&rules, &base.places).unwrap();

            // Force a late speculative consumption failure in place 1 (`alpha`) after place 0
            // succeeds in parallel gather, triggering ConsumptionError::Retry and serial replay.
            let b_slot = usize::from(first_order);
            base.places[1].pops[b_slot]
                .consumption
                .pantry_spoilage
                .set(u32::try_from(oats).unwrap(), u128::MAX);
            let original_places = base.places.clone();

            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap()
                .install(|| {
                    let mut control = base.clone();
                    let mut staged = base.clone();
                    let expected_err =
                        run_supper(&rules, &mut control, evening, &BTreeMap::new()).unwrap_err();
                    let actual_err = run_supper_staged(
                        &rules,
                        &mut staged,
                        &original_places,
                        evening,
                        &BTreeMap::new(),
                    )
                    .unwrap_err();
                    assert_eq!(expected_err.entry, "food.supper");
                    assert_eq!(actual_err, expected_err);
                    assert_eq!(base.places, original_places);
                });
        }
    }
}
