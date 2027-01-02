//! CK-463: the arrival of a culture's goods, the saved learning sample and the last January comparison.

use ck_economy::fixtures::culture_arrivals::year;
use ck_economy::{EconomyState, Expedition, Limiter, Mode, Phase};
use ck_economy_consumption::culture_goods::{ArrivalSource, Defaults};
use ck_economy_consumption::culture_trial_places;
use ck_economy_consumption::internal::market_tests::{food_total, trial_target_goods};
use ck_economy_consumption::internal::record_trial_contacts;
use std::collections::BTreeMap;
use std::ops::Not;

/// First contact by trial demand is a positive trial target at the day's snapshot for a pop of the culture, funded or not: a good the
/// culture does not know, present at the place and listed in the pop's profile. Nothing present, or a good the culture knows, is not.
#[test]
fn a_present_unknown_good_in_a_profile_has_a_trial_target_and_is_met_once() {
    let mut rules = ck_economy::fixtures::rules();
    for profile in rules.diet_profiles.values_mut() {
        if let Some(share) = profile.remove("dairy") {
            profile.insert("cow_milk".into(), share);
        }
        if let Some(share) = profile.remove("fish") {
            profile.insert("white_fish".into(), share);
        }
    }
    let mut place = ck_economy::fixtures::place(&rules, 1);
    place.buildings.clear();
    place.pops[0].employment.clear();
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.pantry_kcal.fill(0);
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut culture = ck_economy_consumption::culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &Defaults::default(),
    );
    let fish = ck_economy::fixtures::good(&rules, "white_fish");
    let mut present = vec![false; rules.goods.len()];
    // Known and present: no trial. Unknown and absent: no trial. Unknown and present: a trial.
    present[fish] = true;
    assert!(
        trial_target_goods(&rules, &place, 0, &culture, &present)
            .unwrap()
            .is_empty()
    );
    culture[fish].known = false;
    culture[fish].arrival = None;
    assert!(
        trial_target_goods(&rules, &place, 0, &culture, &vec![false; rules.goods.len()])
            .unwrap()
            .contains(&fish)
            .not()
    );
    assert!(
        trial_target_goods(&rules, &place, 0, &culture, &present)
            .unwrap()
            .contains(&fish)
    );
    // The day's snapshot makes it present at the market; the first contact is that day's year, and no later day moves it.
    let culture_id = place.pops[0].culture.clone();
    let wanted = vec![false; rules.goods.len()];
    let base: Vec<u64> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    ck_economy_market::internal::good_market::snapshot(
        &mut place.market,
        &present,
        &wanted,
        &base,
        365,
    )
    .unwrap();
    let mut state = EconomyState {
        places: vec![place],
        culture_goods: BTreeMap::from([(culture_id.clone(), culture)]),
        ..EconomyState::default()
    };
    record_trial_contacts(&rules, &mut state, 768).unwrap();
    assert_eq!(
        state.culture_goods[&culture_id][fish].arrival,
        Some(year(768, ArrivalSource::Introduced))
    );
    record_trial_contacts(&rules, &mut state, 769).unwrap();
    assert_eq!(
        state.culture_goods[&culture_id][fish].arrival,
        Some(year(768, ArrivalSource::Introduced))
    );
}

/// The shipped diet profiles hold class entries (dairy, fish): the trial target of an unknown present good under a class is found by the
/// accepted class calculation, so the good is met, and the place is named among those trying it (the progress tooltip's places).
#[test]
fn a_class_based_diet_profile_gives_an_unknown_present_good_its_trial_and_its_places() {
    // The fixture's diet profiles list goods; the shipped ones list the classes dairy and fish. Give the pop's profile the fish class.
    let mut rules = ck_economy::fixtures::rules();
    let mut place = ck_economy::fixtures::place(&rules, 1);
    place.buildings.clear();
    place.pops[0].employment.clear();
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.pantry_kcal.fill(0);
    {
        let profile = rules.diet_profiles.get_mut(&place.pops[0].kind).unwrap();
        profile.remove("white_fish");
        profile.insert("fish".to_owned(), 100);
    }
    let profile = &rules.diet_profiles[&place.pops[0].kind];
    assert!(
        profile
            .keys()
            .any(|id| !rules.goods.iter().any(|good| &good.id == id)),
        "the fixture's diet profile has class entries"
    );
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut culture = ck_economy_consumption::culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &Defaults::default(),
    );
    let fish = rules
        .goods
        .iter()
        .position(|good| good.id == "white_fish")
        .unwrap();
    culture[fish].known = false;
    culture[fish].arrival = None;
    let mut present = vec![false; rules.goods.len()];
    assert!(
        !trial_target_goods(&rules, &place, 0, &culture, &present)
            .unwrap()
            .contains(&fish),
        "absent, no trial"
    );
    // A waiting visitor's cargo makes the fish present at the day's snapshot.
    present[fish] = true;
    let (total, _) = food_total(&rules, &place, 0).unwrap();
    assert!(
        total > 0,
        "a resident household has a food target to carve a trial from"
    );
    assert!(
        trial_target_goods(&rules, &place, 0, &culture, &present)
            .unwrap()
            .contains(&fish)
    );
    let culture_id = place.pops[0].culture.clone();
    let wanted = vec![false; rules.goods.len()];
    let base: Vec<u64> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    ck_economy_market::internal::good_market::snapshot(
        &mut place.market,
        &present,
        &wanted,
        &base,
        365,
    )
    .unwrap();
    let place_id = place.id.clone();
    let mut state = EconomyState {
        places: vec![place],
        culture_goods: BTreeMap::from([(culture_id.clone(), culture)]),
        ..EconomyState::default()
    };
    let places = culture_trial_places(&rules, &state).unwrap();
    assert_eq!(places[&(culture_id.clone(), fish)], [place_id]);
    record_trial_contacts(&rules, &mut state, 768).unwrap();
    assert_eq!(
        state.culture_goods[&culture_id][fish].arrival,
        Some(year(768, ArrivalSource::Introduced))
    );
}

/// A visitor-only witness through the daily snapshot (CK-463 section 5): the unknown fish is only in the cargo of an expedition waiting
/// at the place. The snapshot before the noon exchange leaves it out, the eligible one makes it present, and the class trial of the
/// resident pop then introduces it and names the place.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness follows one saved visitor through the daily snapshot. "
)]
fn a_waiting_visitors_cargo_alone_makes_an_unknown_class_good_present_in_the_daily_snapshot() {
    let mut rules = ck_economy::fixtures::rules();
    let mut home = ck_economy::fixtures::place(&rules, 1);
    home.id = "home".to_owned();
    let mut resident = ck_economy::fixtures::place(&rules, 1);
    resident.id = "resident".to_owned();
    resident.buildings.clear();
    resident.pops[0].employment.clear();
    resident.pops[0].stock.fill(0);
    resident.pops[0].consumption.pantry_kcal.fill(0);
    {
        let profile = rules.diet_profiles.get_mut(&resident.pops[0].kind).unwrap();
        profile.remove("white_fish");
        profile.insert("fish".to_owned(), 100);
    }
    let fish = ck_economy::fixtures::good(&rules, "white_fish");
    let culture_id = resident.pops[0].culture.clone();
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut entries = ck_economy_consumption::culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &Defaults::default(),
    );
    entries[fish].known = false;
    entries[fish].arrival = None;
    let mut state = ck_economy::fixtures::world(vec![home, resident]);
    state.culture_goods.insert(culture_id.clone(), entries);
    // The cargo is fish and nothing else; nothing resident holds or makes fish.
    let mut plan = ck_economy::fixtures::expeditions::the_plan(&rules, 4, 4);
    plan.cargo = vec![0; rules.goods.len()];
    plan.cargo[fish] = 5;
    state.places[0].trade.expeditions.push(Expedition {
        number: 1,
        trader: 0,
        food: plan.planning_food.clone(),
        cargo: plan.cargo.clone(),
        supplies: plan.supplies.clone(),
        plan,
        groups: vec![],
        vehicles: vec![],
        fleece: BTreeMap::new(),
        conditions: ck_economy::herd_condition::Conditions::default(),
        gone: false,
        fed: None,
        phase: Phase::Waiting,
        traded: false,
        received: vec![0; rules.goods.len()],
        received_live: vec![0; rules.goods.len()],
        received_spoilage: ck_economy::spoilage::Ages::default(),
        sold: vec![0; rules.goods.len()],
        homeward_load: vec![0; rules.goods.len()],
        market_packed_cargo: vec![0; rules.goods.len()],
        market_packed_supplies: vec![0; rules.goods.len()],
        market_appended: vec![0; rules.goods.len()],
        market_departure_bought: vec![0; rules.goods.len()],
        market_departure_supplies: vec![0; rules.goods.len()],
        received_fleece: BTreeMap::new(),
        received_conditions: ck_economy::herd_condition::Conditions::default(),
        cargo_spoilage: ck_economy::spoilage::Ages::default(),
        leg: 0,
        done: ck_sim::exact_ratio::ExactRatio::default(),
        pace_pm: 1000,
        limiter: Limiter::Nothing,
        reckoned: vec![],
        reckoned_cargo: vec![],
        reckoned_mode: Mode::Land,
        left: 0,
        arrived: Some(11),
        daily: false,
        loaded: vec![],
    });
    let snapshot = |state: &mut EconomyState, now: u64| {
        let mut markets = vec![ck_economy::good_market::Market::default(); state.places.len()];
        ck_economy_market::internal::good_market::advance_markets(&rules, state, &mut markets, now)
            .unwrap();
        for (place, market) in state.places.iter_mut().zip(markets) {
            place.market = market;
        }
    };
    // Before the visitor is eligible for the noon exchange: not present, so no trial and no contact.
    snapshot(&mut state, 11);
    assert!(
        !state.places[1]
            .market
            .day_presence(rules.goods.len())
            .unwrap()[fish]
    );
    record_trial_contacts(&rules, &mut state, 768).unwrap();
    assert_eq!(state.culture_goods[&culture_id][fish].arrival, None);
    assert!(
        !culture_trial_places(&rules, &state)
            .unwrap()
            .contains_key(&(culture_id.clone(), fish))
    );
    // Eligible: the cargo makes the fish present at the resident place, the class trial is met, and the place is named.
    snapshot(&mut state, 12);
    assert!(
        state.places[1]
            .market
            .day_presence(rules.goods.len())
            .unwrap()[fish]
    );
    assert_eq!(
        culture_trial_places(&rules, &state).unwrap()[&(culture_id.clone(), fish)],
        ["resident".to_owned()]
    );
    record_trial_contacts(&rules, &mut state, 768).unwrap();
    assert_eq!(
        state.culture_goods[&culture_id][fish].arrival,
        Some(year(768, ArrivalSource::Introduced))
    );
}
