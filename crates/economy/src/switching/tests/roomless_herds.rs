//! Roomless herds.

use super::*;

/// An ox gives a pound of beef when it is cut up, so nobody opens a butchers' level for the herd (CK-783).
fn poor_carcasses(rules: &mut Rules) {
    let methods = rules.buildings.iter_mut().flat_map(|def| &mut def.methods);
    for recipe in methods.flat_map(|method| &mut method.recipes) {
        if matches!(recipe.input, crate::RecipeInput::Butcher(_)) {
            recipe.outputs_milli = BTreeMap::from([("beef".into(), 1000)]);
        }
    }
}

#[test]
fn a_roomless_herd_stays_without_automatic_slaughter_after_a_switch() {
    let (mut rules, state, land, cattle) = culling(118);
    without_herd_food(&mut rules);
    poor_carcasses(&mut rules);
    let (beef, hides, mutton, oats) = (
        good_at(&rules, "beef"),
        good_at(&rules, "hides"),
        good_at(&rules, "mutton"),
        good_at(&rules, "oats"),
    );
    let september = on(9, YEAR);
    let mut baseline = state.clone();
    let paid = crate::run_closing_payday(&rules, &mut baseline, september).unwrap();
    let mut moved = state.clone();
    let ledger = step_at(&rules, &mut moved, &land, september, 1000);
    // One level moves to fishing; the roomless herd has only payday's natural deaths.
    assert_eq!(methods(&moved, 0).iter().filter(|m| **m == 1).count(), 1);
    assert_eq!(
        ledger.places[0].herds_after[cattle],
        baseline.places[0].buildings[0].herds[cattle]
    );
    assert_eq!(ledger.herd_slaughter[cattle], 0);
    assert_eq!(ledger.places[0].herd_slaughter[cattle], 0);
    assert_eq!(ledger.herd_arrivals[cattle], 0);
    // No carcass or hide appears merely because the level moved.
    for good in [beef, hides, mutton] {
        assert_eq!(ledger.produced[good], paid.produced[good], "{good}");
        assert_eq!(
            ledger.places[0].payday_wages[good], paid.places[0].payday_wages[good],
            "{good}"
        );
    }
    // The daily crop is separate from the closing payday and is not carcass output.
    assert!(ledger.produced[oats] >= paid.produced[oats]);
    // Payday's split, carried on: the posted wage, paid heads and year are what payday posted.
    let after = &moved.places[0].buildings[0];
    let before = &baseline.places[0].buildings[0];
    assert_eq!(
        (&after.wage_history, &after.paid_history, &after.paid_years),
        (
            &before.wage_history,
            &before.paid_history,
            &before.paid_years
        )
    );
    // The farm's overhead is a tenth: 900 of every thousand go to wages, the rest is passed on.
    assert_eq!(after.wage_arrears, before.wage_arrears);
    assert_eq!(after.fee_pending[beef], 0);
    // The herd adds up for the pass, for the place and kind.
    let place = &ledger.places[0];
    assert_eq!(
        place.herds_before[cattle] + place.herd_births[cattle] + place.herd_arrivals[cattle],
        place.herds_after[cattle] + place.herd_deaths[cattle] + place.herd_slaughter[cattle]
    );
    // With 100 head nothing is slaughtered.
    let (rules, mut small, land, cattle) = culling(100);
    let ledger = step_at(&rules, &mut small, &land, september, 1000);
    assert_eq!(
        ledger.places[0].herds_after[cattle] + ledger.herd_deaths[cattle],
        100
    );
    assert_eq!(ledger.herd_slaughter[cattle], 0);
    assert_eq!(ledger.produced[beef], 0);
}

#[test]
fn a_roomless_switch_is_not_a_second_payday() {
    let (rules, state, land, _) = culling(118);
    let beef = good_at(&rules, "beef");
    let september = on(9, YEAR);
    let mut baseline = state.clone();
    let paid = crate::run_closing_payday(&rules, &mut baseline, september).unwrap();
    let mut moved = state.clone();
    let day = step_at(&rules, &mut moved, &land, september, 1000);
    let (after, before) = (
        &moved.places[0].buildings[0],
        &baseline.places[0].buildings[0],
    );
    // A cull creates no new wage or claim.
    assert_eq!(after.wage_arrears, before.wage_arrears);
    assert_eq!(after.wage_current, before.wage_current);
    assert_eq!(
        after.last_made, before.last_made,
        "a switch cull is not payday output"
    );
    assert_eq!(
        day.places[0].payday_wages[beef],
        paid.places[0].payday_wages[beef]
    );
    assert_eq!(day.herd_slaughter, paid.herd_slaughter);
}

/// The cull fixture made ready for the whole daily step: valid price, pop and employment dimensions.
fn daily_culling(head: u64) -> (Rules, EconomyState, LandCounts, usize) {
    let (rules, mut state, land, cattle) = culling(head);
    let place = &mut state.places[0];
    place.price_drift_carries = vec![0; rules.goods.len()];
    for pop in &mut place.pops {
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
        pop.employment.truncate(1);
        pop.consumption.necessities_pm = 1000;
        pop.consumption.niceties_pm = 1000;
        pop.consumption.luxuries_pm = 1000;
    }
    place.pops[0].workers = 24_000;
    place.pops[0].employment = vec![place.buildings[0].employment[0].clone()];
    (rules, state, land, cattle)
}

#[test]
fn a_roomless_switch_creates_no_carcass_stock_or_wage_claims() {
    let (rules, state, land, _) = culling(118);
    let mut baseline = state.clone();
    let paid = crate::run_closing_payday(&rules, &mut baseline, on(9, YEAR)).unwrap();
    let mut moved = state;
    let ledger = step_at(&rules, &mut moved, &land, on(9, YEAR), 1000);
    for good in [
        good_at(&rules, "beef"),
        good_at(&rules, "mutton"),
        good_at(&rules, "hides"),
    ] {
        assert_eq!(ledger.produced[good], paid.produced[good]);
        assert_eq!(
            ledger.places[0].payday_wages[good],
            paid.places[0].payday_wages[good]
        );
    }
    assert_eq!(
        moved.places[0].buildings[0].wage_arrears,
        baseline.places[0].buildings[0].wage_arrears
    );
}

#[test]
fn a_roomless_switch_creates_no_overflow_or_wage() {
    let (mut rules, mut state, land, _) = culling(118);
    without_herd_food(&mut rules);
    poor_carcasses(&mut rules);
    let beef = good_at(&rules, "beef");
    state.places[0].pops[0].workers = 40;
    state.places[0].buildings[0].employment[0].workers = 40;
    state.places[0].buildings[0].employment[0]
        .jobs
        .insert("peasant_labour".into(), 40);
    state.places[0].pops[0].stock[beef] = 1_000;
    let mut baseline = state.clone();
    let baseline_ledger = apply_plans(&rules, &mut baseline, &land, on(9, YEAR), 1000);
    let mut moved = state;
    let ledger = step_at(&rules, &mut moved, &land, on(9, YEAR), 1000);
    let place = &moved.places[0];
    assert_eq!(
        ledger.places[0].payday_wages[beef], baseline_ledger.places[0].payday_wages[beef],
        "the switch pays no additional wages"
    );
    assert_eq!(place.buildings[0].stock[beef], 0);
    assert_eq!(ledger.lost[beef], 0);
    assert_eq!(place.counters.current.lost[beef], 0);
    assert_eq!(place.pops[0].counters.current.losses, 0);
    assert_eq!(ledger.produced[beef], 0);
    // The wage carry stands and the posted pay is what payday posted.
    let farm = &place.buildings[0];
    let before = &baseline.places[0].buildings[0];
    assert_eq!(farm.wage_arrears, before.wage_arrears);
    assert_eq!(
        (&farm.wage_history, &farm.paid_history, &farm.paid_years),
        (
            &before.wage_history,
            &before.paid_history,
            &before.paid_years
        )
    );
}

#[test]
fn roomless_deaths_and_emergency_butchering_are_two_ledgers() {
    let (rules, mut state, land, cattle) = daily_culling(118);
    state.places[0].pops[0].consumption.necessities_pm = 400;
    state.places[0].pops[0].workers = 60_000;
    crate::tests::prepare_test_people(&mut state.places[0]);
    let lands = BTreeMap::from([("fixture".to_owned(), land)]);
    let mut day = state.clone();
    let ledger = crate::run_daily_economy_with_land(
        &rules,
        &mut day,
        on(9, YEAR),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &lands,
    )
    .unwrap();
    // The production pass records natural deaths; emergency slaughter belongs to the later daily ledger.
    assert_eq!(ledger.herd_slaughter[cattle], 0);
    let place = &ledger.places[0];
    assert_eq!(place.herds_before[cattle], 118);
    assert_eq!(place.herds_after[cattle], 109);
    assert_eq!(
        place.herds_before[cattle] + place.herd_births[cattle] + place.herd_arrivals[cattle],
        place.herds_after[cattle] + place.herd_deaths[cattle] + place.herd_slaughter[cattle]
    );
    // The day's own ledger starts from the herd surviving payday.
    let eating = ledger.supper_consumption.as_ref().unwrap();
    assert_eq!(eating.herds_before[cattle], 109);
    assert!(eating.herd_slaughter[cattle] > 0);
    assert_eq!(
        eating.herds_before[cattle] - eating.herd_slaughter[cattle],
        eating.herds_after[cattle]
    );
    assert_eq!(
        day.places[0].buildings[0].herds[cattle],
        eating.herds_after[cattle]
    );
}

#[test]
fn founders_arrive_in_a_herd_that_has_none_and_are_not_births() {
    let (rules, mut state, _, cattle) = culling(0);
    let (first, second) = switch_sea_levels_to_cattle(&rules, &mut state);
    assert_eq!(
        first.herd_arrivals[cattle], 10,
        "two founders for each of five new records"
    );
    assert_eq!(first.herd_births[cattle], 0);
    assert_eq!(
        second.herd_arrivals[cattle], 0,
        "an existing herd gets no founders"
    );
    assert_eq!(state.places[0].buildings[0].herds[cattle], 10);
}

#[test]
fn a_founder_herd_respects_the_hard_cap() {
    let (mut rules, mut state, _, cattle) = culling(0);
    rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap()
        .herds
        .get_mut("cattle")
        .unwrap()
        .maximum = 1;
    let (first, _) = switch_sea_levels_to_cattle(&rules, &mut state);
    assert_eq!(first.herd_arrivals[cattle], 10);
    assert_eq!(first.herd_deaths[cattle], 0);
}

fn switch_sea_levels_to_cattle(
    rules: &Rules,
    state: &mut EconomyState,
) -> (crate::PlaceProductionLedger, crate::PlaceProductionLedger) {
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let target = def
        .methods
        .iter()
        .position(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap();
    let place = &mut state.places[0];
    let farm = &mut place.buildings[0];
    for record in &mut farm.level_records {
        record.method = 1;
        record.ground = None;
        record.unpaid_work.clear();
    }
    farm.method_levels = vec![0; def.methods.len()];
    farm.method_levels[1] = 10;
    (farm.method_suitability, farm.herd_grazing_sums) =
        derive_level_sums(rules, def, &farm.level_records).unwrap();
    for method in &def.methods {
        for job in &method.jobs {
            farm.wage_offers.entry(job.id.clone()).or_insert(0);
        }
    }
    let groups = [LevelGroup {
        method: target,
        grounds: vec![Some("pasture".into()); 5],
        ore_claims: Vec::new(),
    }];
    let mut first =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let prices = place.prices_milli.clone();
    make_move(
        rules,
        place,
        0,
        &[0],
        &groups,
        YEAR,
        3,
        &prices,
        &crate::FarmlandQuality::uniform(1000),
        &mut first,
        0,
    )
    .unwrap();
    let sea = place.buildings[0]
        .level_records
        .iter()
        .find(|record| record.method == 1)
        .unwrap()
        .number;
    let mut second =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let prices = place.prices_milli.clone();
    make_move(
        rules,
        place,
        0,
        &[sea],
        &groups,
        YEAR + 1,
        3,
        &prices,
        &crate::FarmlandQuality::uniform(1000),
        &mut second,
        0,
    )
    .unwrap();
    (first, second)
}
