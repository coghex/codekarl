//! Dispatch wages, market days, driven livestock, and saved-clock state checks.

use super::*;
use ck_economy_consumption::fixtures::{settle_the_rest, spare, target, want};

#[test]
fn hired_hands_are_paid_for_both_days_of_a_thirty_five_hour_trip() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let farm = add_building(&rules, &mut state.places[0], "farm", 0);
    state.places[0].buildings[farm].employment[CLERGY].workers = 600;
    state.places[0].pops[CLERGY].employment[farm].workers = 600;
    state.places[0].buildings[farm].employment[CLERGY]
        .jobs
        .insert("peasant_labour".into(), 600);
    state.places[0].pops[CLERGY].employment[farm]
        .jobs
        .insert("peasant_labour".into(), 600);
    state.places[0].buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 6000);
    state.places[0].prices_milli.fill(100);
    let mut plan = the_plan(&rules, 30, 5);
    plan.people = vec![
        (u32::try_from(PEASANT).unwrap(), 1),
        (u32::try_from(CLERGY).unwrap(), 1),
    ];
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    assert_eq!(trade::pop_wage(&rules, &state.places[0], CLERGY), 6000);
    tick(&rules, &mut state, at(10, 5));
    let paid = &trip_expedition(&state).groups[1].paid;
    assert_eq!(paid.len(), 1);
    // Two days of a 6,000 monthly wage plus the minimum increment is 401.
    assert_eq!(paid[0].1, 5);
}

#[test]
fn ck474_dispatch_wages_include_saved_market_days() {
    let mut rules = herd_rules();
    let mut base = two_places(&mut rules);
    let farm = add_building(&rules, &mut base.places[0], "farm", 0);
    base.places[0].buildings[farm].employment[CLERGY].workers = 600;
    base.places[0].pops[CLERGY].employment[farm].workers = 600;
    base.places[0].buildings[farm].employment[CLERGY]
        .jobs
        .insert("peasant_labour".into(), 600);
    base.places[0].pops[CLERGY].employment[farm]
        .jobs
        .insert("peasant_labour".into(), 600);
    base.places[0].buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 6000);
    base.places[0].prices_milli.fill(100);
    for good in 0..rules.goods.len() {
        base.places[0]
            .market
            .enter(u32::try_from(good).unwrap(), 100);
    }
    let mut payments = Vec::new();
    for days in [1, 2] {
        let mut state = base.clone();
        let mut plan = the_plan(&rules, 30, 5);
        plan.market_days = days;
        plan.people = vec![
            (u32::try_from(PEASANT).unwrap(), 1),
            (u32::try_from(CLERGY).unwrap(), 1),
        ];
        state
            .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
            .unwrap();
        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        let mut restored = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
        rehydrate_market_prices(&rules, &mut restored).unwrap();
        assert_eq!(
            trade::pop_wage(&rules, &state.places[0], CLERGY),
            trade::pop_wage(&rules, &restored.places[0], CLERGY),
            "fixture wages survive the save"
        );
        assert_eq!(
            state.places[0].prices_milli, restored.places[0].prices_milli,
            "fixture prices survive the save"
        );
        tick(&rules, &mut state, at(10, 5));
        tick(&rules, &mut restored, at(10, 5));
        let paid = trip_expedition(&state).groups[1].paid[0].1;
        assert_eq!(paid, trip_expedition(&restored).groups[1].paid[0].1);
        payments.push(paid);
    }
    assert_eq!(payments, [5, 7]);
}

#[test]
fn ck474_market_day_limit_is_checked_in_the_rules() {
    for limit in [0, 367] {
        let mut rules = herd_rules();
        rules.expedition.most_market_days = limit;
        assert!(rules.validate("market days").is_err());
    }
    for limit in [1, 366] {
        let mut rules = herd_rules();
        rules.expedition.most_market_days = limit;
        assert!(rules.validate("market days").is_ok());
    }
}

#[test]
fn ck474_packed_return_load_sets_dispatch_wages_even_after_reload() {
    let mut rules = herd_rules();
    let mut base = two_places(&mut rules);
    let farm = add_building(&rules, &mut base.places[0], "farm", 0);
    base.places[0].buildings[farm].employment[CLERGY].workers = 600;
    base.places[0].pops[CLERGY].employment[farm].workers = 600;
    base.places[0].buildings[farm].employment[CLERGY]
        .jobs
        .insert("peasant_labour".into(), 600);
    base.places[0].pops[CLERGY].employment[farm]
        .jobs
        .insert("peasant_labour".into(), 600);
    base.places[0].buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 6000);
    base.places[0].prices_milli.fill(100);
    for good in 0..rules.goods.len() {
        base.places[0]
            .market
            .enter(u32::try_from(good).unwrap(), 100);
    }
    let now = hours(at(10, 5));
    let carts = vehicles(&rules, &["ox_cart"]);
    let mut light = the_plan(&rules, 6, 5);
    light.people = vec![
        (u32::try_from(PEASANT).unwrap(), 1),
        (u32::try_from(CLERGY).unwrap(), 1),
    ];
    light.back_load = Some(light.wanted.clone());
    let mut heavy = light.clone();
    heavy.back_load = Some(
        heavy
            .cargo
            .iter()
            .zip(&heavy.wanted)
            .map(|(out, want)| out + want)
            .collect(),
    );
    let mut boundary = None;
    for work in (10_000..=100_000).step_by(500) {
        light.back = vec![road(work, (0, 1))];
        heavy.back.clone_from(&light.back);
        let a = expedition::dispatch_and_returns::plan_days(&rules, &carts, 2, &light, now, now)
            .unwrap();
        let b = expedition::dispatch_and_returns::plan_days(&rules, &carts, 2, &heavy, now, now)
            .unwrap();
        if b > a {
            boundary = Some((a, b));
            break;
        }
    }
    assert!(
        boundary.is_some(),
        "the heavier return must cross a wage-day boundary"
    );
    let mut payments = Vec::new();
    for plan in [light, heavy] {
        let mut state = base.clone();
        state.order_trade(&rules, 0, PEASANT, plan, now).unwrap();
        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        let mut restored = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
        rehydrate_market_prices(&rules, &mut restored).unwrap();
        tick(&rules, &mut state, at(10, 5));
        tick(&rules, &mut restored, at(10, 5));
        let paid = trip_expedition(&state).groups[1].paid[0].1;
        assert_eq!(paid, trip_expedition(&restored).groups[1].paid[0].1);
        payments.push(paid);
    }
    assert!(payments[1] > payments[0]);
}

#[test]
fn a_held_jobs_states_are_checked_against_the_saved_clock() {
    let mut rules = herd_rules();
    let mut state = cattle_trip(&mut rules, false);
    run_trip(&rules, &mut state);
    let since = hours(at(10, 16));
    let slaughter = since + rules.held_animal_hours;
    // The clock of a saved state is the hour whose systems have not run: the head is still on offer at a clock of the slaughter hour
    // (its work is still to come) and not after it.
    validate_trade_state_at(&rules, &state, slaughter - 1).unwrap();
    validate_trade_state_at(&rules, &state, slaughter).unwrap();
    assert!(validate_trade_state_at(&rules, &state, slaughter + 1).is_err());
    // After the slaughter has run (a clock one hour on) the pending yield is valid and not before.
    let beef = good(&rules, "beef");
    let people = state.places[0].pops[PEASANT].workers + state.places[0].pops[PEASANT].dependents;
    let (cap, _) = pop_store_limits(&rules, people, beef).unwrap();
    state.places[0].pops[PEASANT].stock[beef] = cap;
    run_trade_hour(&rules, &mut state, date_of(slaughter)).unwrap();
    validate_trade_state_at(&rules, &state, slaughter + 1).unwrap();
    assert!(validate_trade_state_at(&rules, &state, slaughter).is_err());
}

// ---- Review 3 (CK-432): the reviewer's probes ----
#[test]
fn unsold_livestock_can_walk_home_with_an_expedition_on_foot() {
    for points in [herd_condition::FULL, 500_000] {
        unsold_it_walks_home(points);
    }
}

fn unsold_it_walks_home(points: u32) {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let cattle = good(&rules, "cattle");
    let species = species_of(&rules, cattle).unwrap();
    let mut plan = the_plan(&rules, 6, 5);
    plan.vehicles.clear();
    plan.people = vec![(u32::try_from(PEASANT).unwrap(), 1)];
    plan.cargo.fill(0);
    plan.wanted.fill(0);
    plan.supplies.fill(0);
    plan.cargo[cattle] = 1;
    let made = hours(at(10, 5));
    state.order_trade(&rules, 0, PEASANT, plan, made).unwrap();
    // A local swap delivers the head to its reserved job, as in the shipped cattle-trip fixture.
    state.places[0].trade.jobs[0].animals[species] = 1;
    let condition = herd_condition::Condition {
        points,
        ..Default::default()
    };
    let job = &mut state.places[0].trade.jobs[0];
    job.conditions.set(species, condition);
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let visitor = trip_expedition(&state);
    assert_eq!(visitor.phase, Phase::Waiting);
    // What it is worth to the one who brought it is known from the animal itself, on the way and back at home (CK-881).
    let worth = herd_condition::price_pm(visitor.conditions.points(species));
    let left = herd_condition::price_pm(points);
    assert!(worth <= left && left - worth <= 5, "{left} {worth}");
    assert_eq!(visitor.cargo[cattle], 1);
    assert!(visitor.assigns_home(&rules, &visitor.cargo));
    tick(&rules, &mut state, at(10, 12));
    assert_eq!(trip_expedition(&state).phase, Phase::Homeward);
    assert_eq!(trip_expedition(&state).cargo[cattle], 1);
    for hour in 13..=16 {
        tick(&rules, &mut state, at(10, hour));
    }
    assert_eq!(state.places[0].trade.offered(PEASANT, species), 1);
    let job = &state.places[0].trade.jobs[0];
    let now = herd_condition::price_pm(job.conditions.points(species));
    assert!(now <= worth && worth - now <= 5, "{worth} {now}");
}

#[test]
fn a_noon_departure_that_reaches_the_destination_at_eleven_pays_no_extra_wait() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let farm = add_building(&rules, &mut state.places[0], "farm", 0);
    state.places[0].buildings[farm].employment[CLERGY].workers = 600;
    state.places[0].pops[CLERGY].employment[farm].workers = 600;
    state.places[0].buildings[farm].employment[CLERGY]
        .jobs
        .insert("peasant_labour".into(), 600);
    state.places[0].pops[CLERGY].employment[farm]
        .jobs
        .insert("peasant_labour".into(), 600);
    state.places[0].buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 6000);
    state.places[0].prices_milli.fill(100);
    let mut plan = first_noon_plan(&rules, 24, 1);
    plan.people = vec![
        (u32::try_from(PEASANT).unwrap(), 1),
        (u32::try_from(CLERGY).unwrap(), 1),
    ];
    let start = hours(at(10, 12));
    state.order_trade(&rules, 0, PEASANT, plan, start).unwrap();
    tick(&rules, &mut state, at(10, 12));
    let paid = trip_expedition(&state).groups[1].paid[0].1;
    for hour in (start + 1)..=(start + 23) {
        tick(&rules, &mut state, date_of(hour));
    }
    assert_eq!(trip_expedition(&state).arrived, Some(hours(at(11, 11))));
    tick(&rules, &mut state, at(11, 12));
    assert!(state.places[0].trade.expeditions.is_empty());
    assert!(
        paid <= 5,
        "at most two days of wages are due, but {paid} units were paid"
    );
}

#[test]
fn an_on_offer_head_survives_loading_at_the_clock_of_its_due_hour() {
    use ck_sim::{Cadence, Scheduler, Simulation};

    let mut rules = herd_rules();
    let mut state = cattle_trip(&mut rules, false);
    run_trip(&rules, &mut state);
    let due = hours(at(10, 16)) + rules.held_animal_hours;
    let mut scheduler = Scheduler::new();
    let rules_for_tick = rules.clone();
    scheduler
        .register("trade", Cadence::Hourly, move |state, tick| {
            run_trade_hour(&rules_for_tick, state, tick.date()).map_err(|error| {
                Box::new(std::io::Error::other(error)) as Box<dyn Error + Send + Sync>
            })
        })
        .unwrap();
    let mut game = Simulation::new(
        GameTime::from_hours(due - 1),
        0,
        state,
        scheduler,
        |_, _: u8| {},
    );
    assert!(game.step().unwrap().is_empty());
    assert_eq!(game.time().hours(), due);
    assert_eq!(game.state().places[0].trade.offered(PEASANT, 0), 1);
    let mut bytes = Vec::new();
    game.state().encode(&mut bytes).unwrap();
    let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    // This is the same boundary clock both application load paths pass to trade validation.
    validate_trade_state_at(&rules, &decoded, game.time().hours()).unwrap();
}

#[test]
fn a_trade_plan_past_the_calendar_is_declined_without_a_tick_panic() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let date = at(10, 5);
    let now = hours(date);
    let mut plan = the_plan(&rules, 6, 5);
    plan.out[0].fixed = ratio(u128::MAX - u128::from(now), 1);
    if state.order_trade(&rules, 0, PEASANT, plan, now).is_ok() {
        let after_order = state.clone();
        assert!(run_trade_hour(&rules, &mut state, date).is_err());
        assert_eq!(state, after_order);
    }
}

#[test]
fn a_pending_yield_saved_after_the_slaughter_hour_ran_reloads_and_the_state_before_it_still_holds_the_head()
 {
    use ck_sim::{Cadence, Scheduler, Simulation};

    let mut rules = herd_rules();
    let mut state = cattle_trip(&mut rules, false);
    run_trip(&rules, &mut state);
    let beef = good(&rules, "beef");
    let people = state.places[0].pops[PEASANT].workers + state.places[0].pops[PEASANT].dependents;
    let (cap, _) = pop_store_limits(&rules, people, beef).unwrap();
    state.places[0].pops[PEASANT].stock[beef] = cap;
    let due = hours(at(10, 16)) + rules.held_animal_hours;
    let mut scheduler = Scheduler::new();
    let for_tick = rules.clone();
    scheduler
        .register("trade", Cadence::Hourly, move |state, tick| {
            run_trade_hour(&for_tick, state, tick.date()).map_err(|error| {
                Box::new(std::io::Error::other(error)) as Box<dyn Error + Send + Sync>
            })
        })
        .unwrap();
    let mut game = Simulation::new(
        GameTime::from_hours(due - 1),
        0,
        state,
        scheduler,
        |_, _: u8| {},
    );
    // The two clocks either side of the due hour: before its work runs the head is on offer, after it the pending yield is held.
    for (clock, on_offer) in [(due, true), (due + 1, false)] {
        assert!(game.step().unwrap().is_empty());
        assert_eq!(game.time().hours(), clock);
        let job = &game.state().places[0].trade.jobs[0];
        assert_eq!(job.animals.iter().sum::<u64>() > 0, on_offer);
        assert_eq!(job.stock[beef] > 0, !on_offer);
        let mut bytes = Vec::new();
        game.state().encode(&mut bytes).unwrap();
        let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
        validate_trade_state_at(&rules, &decoded, clock).unwrap();
    }
}

#[test]
fn a_driven_head_is_kept_and_one_can_be_bought_to_drive_home_by_an_expedition_on_foot() {
    // Its one measure is worth 9. That is too much for a healthy head at 2, and for one at three quarters of 3.
    for (points, price, bought) in [
        (herd_condition::FULL, 2, 0),
        (herd_condition::FULL, 3, 1),
        (500_000, 3, 0),
        (500_000, 4, 1),
    ] {
        assert_eq!(drives_home(points, price), bought, "{points} at {price}");
    }
}

/// How many heads a visitor with one measure of barley at 9 buys in this condition, where a healthy one costs `price`. The price moves
/// after the order, and a save is made before the market.
fn drives_home(points: u32, price: u64) -> u64 {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let (cattle, fish) = (good(&rules, "cattle"), good(&rules, "white_fish"));
    // The destination's herd owner has a head to spare and wants the visitor's barley; the visitor, on foot, wants one head and drives it
    // home with its one person as the drover (cattle are not carried on land, so they take no room in a 25 kg pack).
    let mut plan = the_plan(&rules, 6, 5);
    plan.vehicles.clear();
    plan.people = vec![(u32::try_from(PEASANT).unwrap(), 2)];
    plan.cargo = vec![0; rules.goods.len()];
    plan.cargo[fish] = 0;
    plan.wanted = vec![0; rules.goods.len()];
    plan.wanted[cattle] = 1;
    plan.cargo[good(&rules, "barley")] = 1;
    plan.supplies = vec![0; rules.goods.len()];
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    let farm = cattle_farm(&rules, &mut state.places[1], 10, &[(CLERGY, 1)]);
    let condition = herd_condition::Condition {
        points,
        ..Default::default()
    };
    let conditions = &mut state.places[1].buildings[farm].recipe_state.conditions;
    conditions.set(0, condition);
    set_price(&rules, &mut state.places[1], "cattle", 2);
    set_price(&rules, &mut state.places[1], "barley", 9);
    want(&rules, &mut state.places[1], CLERGY, "barley", 1);
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    set_price(&rules, &mut state.places[1], "cattle", price);
    // The prices of the test are no part of a save.
    let prices = state.places.iter().map(|place| place.prices_milli.clone());
    let prices = prices.collect::<Vec<_>>();
    let mut state = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    for (place, prices) in state.places.iter_mut().zip(prices) {
        place.prices_milli = prices;
    }
    tick(&rules, &mut state, at(10, 12));
    let visitor = trip_expedition(&state);
    // As thin as the herd it was bought from.
    assert!(visitor.conditions.points(0) <= points || visitor.cargo[cattle] == 0);
    assert!(visitor.assigns_home(&rules, &visitor.cargo));
    visitor.cargo[cattle]
}

#[test]
fn a_save_cannot_claim_the_supplies_are_gone_while_food_is_aboard() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let departure = hours(at(10, 5));
    let mut plan = the_plan(&rules, 30, 5);
    plan.out[0] = road(45_000, (0, 1));
    state
        .order_trade(&rules, 0, PEASANT, plan, departure)
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    let clock = departure + 1;
    validate_trade_state_at(&rules, &state, clock).unwrap();
    let oats = good(&rules, "oats");
    let expedition = &mut state.places[0].trade.expeditions[0];
    assert_eq!(expedition.supplies[oats], 8);
    assert!(rules.goods[oats].kcal > 0);
    assert!(!expedition.gone);
    assert_eq!(rules.expedition.no_supplies_pace_pm, 500);
    expedition.gone = true;
    expedition.pace_pm /= 2;
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    assert!(validate_trade_state_at(&rules, &decoded, clock).is_err());
}

#[test]
fn a_save_cannot_recover_full_pace_after_the_crew_has_eaten_its_last_food() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let oats = good(&rules, "oats");
    rules.goods[oats].kcal = 100;
    let departure = hours(at(10, 5));
    let mut plan = the_plan(&rules, 30, 5);
    plan.out[0] = road(45_000, (0, 1));
    state
        .order_trade(&rules, 0, PEASANT, plan, departure)
        .unwrap();
    for hour in 5..=18 {
        tick(&rules, &mut state, at(10, hour));
    }
    let clock = hours(at(10, 18)) + 1;
    validate_trade_state_at(&rules, &state, clock).unwrap();
    let expedition = &mut state.places[0].trade.expeditions[0];
    assert!(expedition.gone);
    assert_eq!(
        (expedition.supplies[oats], expedition.food.pantry_kcal[oats]),
        (0, 0)
    );
    assert_eq!(rules.expedition.no_supplies_pace_pm, 500);
    expedition.gone = false;
    let assignment = assign_leg(
        &rules,
        &expedition.vehicles,
        expedition.people(),
        &expedition.cargo,
        &expedition.reckoned,
        expedition.reckoned_mode,
    )
    .unwrap();
    let (pace, limiter) = pace_of(
        &rules,
        &expedition.vehicles,
        &assignment,
        expedition.reckoned_mode,
        false,
        false,
    );
    expedition.pace_pm = pace;
    expedition.limiter = limiter;
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    assert!(validate_trade_state_at(&rules, &decoded, clock).is_err());
}

#[test]
fn one_hour_on_a_mixed_speed_leg_reaches_the_end_of_its_one_hour_stretch() {
    let leg = Leg {
        tide: None,
        mode: Mode::Water,
        terms: vec![
            Term {
                work: ratio(6000, 1),
                speed: Speed::Plain(6000),
            },
            Term {
                work: ratio(6000, 1),
                speed: Speed::Plain(2000),
            },
        ],
        fixed: ratio(0, 1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: vec![[0, 0], [200, 0], [400, 0]],
    };
    let mut index = 0;
    let mut done = ratio(0, 1);
    assert_eq!(leg.hours(1000), ratio(4, 1));
    assert!(!trade_data::expedition::advance(
        std::slice::from_ref(&leg),
        &mut index,
        &mut done,
        ratio(1, 1),
        |_| 1000,
        |_, _| {},
        |_| true,
    ));
    assert_eq!(leg.position(&done), Some((ratio(200, 1), ratio(0, 1))));
}

#[test]
fn a_valid_load_still_reloads_after_consuming_one_unit_of_provisions() {
    // This is the submission's own nonmonotone first-fit case with the variable item as food.
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let fleet = vehicles(&rules, &["hand_cart", "ox_cart", "covered_wagon"]);
    state.places[0].trade.vehicles = fleet
        .iter()
        .map(|v| Vehicle::given(&rules, (v.number, v.kind as usize, PEASANT), |_| true).unwrap())
        .collect();
    state.trade.vehicles = 3;
    state.places[0].pops[PEASANT].workers = 3;
    for (vehicle, (space, weight)) in fleet.iter().zip([(3, 13), (10, 14), (2, 18)]) {
        let kind = &mut rules.vehicles[vehicle.kind as usize];
        kind.carries_ml = space;
        kind.carries_g = weight;
    }
    for (id, space, weight) in [
        ("oats", 2, 5),
        ("barley", 1, 9),
        ("white_fish", 1, 5),
        ("hides", 1, 1),
    ] {
        let index = good(&rules, id);
        let item = &mut rules.goods[index];
        item.volume_ml = space;
        item.weight_g = weight;
    }
    let oats = good(&rules, "oats");
    rules.goods[oats].hunger_centi = 3;
    let mut plan = the_plan(&rules, 30, 5);
    plan.vehicles = vec![1, 2, 3];
    plan.people = vec![(u32::try_from(PEASANT).unwrap(), 3)];
    plan.cargo = goods(&rules, &[("barley", 2), ("white_fish", 1), ("hides", 3)]);
    plan.wanted.fill(0);
    plan.supplies = goods(&rules, &[("oats", 3)]);
    for (good, units) in plan.cargo.iter().enumerate() {
        state.places[0].pops[PEASANT].stock[good] += units;
    }
    assert!(assign_leg(&rules, &fleet, 3, &plan.cargo, &plan.supplies, Mode::Land).is_some());
    let smaller = goods(&rules, &[("oats", 2)]);
    assert!(assign_leg(&rules, &fleet, 3, &plan.cargo, &smaller, Mode::Land).is_none());
    // The same non-monotone load remains assigned when a cargo unit spoils.
    let mut packed_cargo = plan.cargo.clone();
    packed_cargo[oats] = 3;
    let mut live_cargo = packed_cargo.clone();
    live_cargo[oats] = 2;
    let no_supplies = vec![0; rules.goods.len()];
    assert!(assign_leg(&rules, &fleet, 3, &live_cargo, &no_supplies, Mode::Land).is_none());
    assert!(
        trade_data::expedition::assign_after_losses(
            &rules,
            &fleet,
            3,
            &packed_cargo,
            &live_cargo,
            &no_supplies,
            &no_supplies,
            Mode::Land
        )
        .is_some()
    );
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..18 {
        tick(&rules, &mut state, at(10, hour));
    }
    validate_trade_state_at(&rules, &state, hours(at(10, 18))).unwrap();
    tick(&rules, &mut state, at(10, 18));
    assert_eq!(trip_expedition(&state).supplies[oats], 2);
    // The panel reads the original packing less consumed supplies, not a fresh packing of the smaller load (which fails above).
    let assignment = trip_expedition(&state)
        .assignment(&rules)
        .expect("the saved packing still fits");
    assert_eq!(assignment.loads.iter().map(|load| load.0).sum::<u128>(), 36);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    validate_trade_state_at(&rules, &decoded, hours(at(10, 19))).unwrap();
}

#[test]
fn a_noon_departure_cannot_erase_its_first_supper() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let mut plan = the_plan(&rules, 30, 5);
    plan.supplies.fill(0);
    plan.out[0] = road(45_000, (0, 1));
    let noon = hours(at(10, 12));
    state.order_trade(&rules, 0, PEASANT, plan, noon).unwrap();
    for hour in 12..=18 {
        tick(&rules, &mut state, at(10, hour));
    }
    let clock = noon + 7;
    validate_trade_state_at(&rules, &state, clock).unwrap();
    let trip = &mut state.places[0].trade.expeditions[0];
    assert!(trip.done > ratio(0, 1));
    assert_eq!(trip.fed, Some(noon + 6));
    assert!(trip.gone);
    let exhausted_pace = trip.pace_pm;
    trip.fed = None;
    trip.gone = false;
    trip.set_pace(&rules).unwrap();
    assert!(trip.pace_pm > exhausted_pace);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    assert!(validate_trade_state_at(&rules, &decoded, clock).is_err());
}

#[test]
fn a_residents_unspent_resident_share_does_not_block_a_visitor_share_when_neighbours_drop_out() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let (fish, oats) = (good(&rules, "white_fish"), good(&rules, "oats"));
    state.places[0].pops[PEASANT].stock[fish] += 1;
    let mut plan = the_plan(&rules, 6, 5);
    plan.cargo.fill(0);
    plan.wanted.fill(0);
    plan.cargo[fish] = 1;
    plan.wanted[oats] = 3;
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }

    let dest = &mut state.places[1];
    for (id, price) in [
        ("white_fish", 17),
        ("oats", 3),
        ("barley", 3),
        ("hides", 100_000),
    ] {
        set_price(&rules, dest, id, price);
    }
    // The wealthier local wins the first visitor share but has only one of the two oats needed.
    dest.pops[PEASANT].stock[good(&rules, "hides")] += 10;
    capacity(&mut rules, dest, THIRD, 1_000_000);
    want(&rules, dest, PEASANT, "white_fish", 1);
    spare(&rules, dest, PEASANT, "oats", 1);
    want(&rules, dest, THIRD, "white_fish", 2);
    spare(&rules, dest, THIRD, "oats", 3);
    spare(&rules, dest, CLERGY, "white_fish", 2);
    want(&rules, dest, CLERGY, "barley", 3);
    let before = dest.pops[THIRD].stock[fish];

    let mut neighbour = place(&rules, 1);
    neighbour.id = "neighbour".to_owned();
    settle_the_rest(&rules, &mut neighbour, &[]);
    set_price(&rules, &mut neighbour, "barley", 3);
    want(&rules, &mut neighbour, 0, "white_fish", 2);
    spare(&rules, &mut neighbour, 0, "barley", 1);
    state.places.push(neighbour);
    let adjacent = BTreeMap::from([(
        "dest".to_owned(),
        vec![NearbyPlace {
            id: "neighbour".to_owned(),
            distance_m: 3000,
        }],
    )]);
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|p| p.prices_milli.clone())
        .collect();
    let noon = hours(at(10, 12));

    // Control: with only the buyer who can pay, the visitor's share buys its one fish.
    let mut control = state.clone();
    control.places[1].pops[PEASANT].stock[fish] =
        target(&rules, &control.places[1], PEASANT, "white_fish");
    swap::run_noon_exchange(&rules, &mut control, &prices, &adjacent, noon).unwrap();
    assert_eq!(control.places[1].pops[THIRD].stock[fish], before + 1);
    assert_eq!(trip_expedition(&control).cargo[fish], 0);

    // The neighbour gets one resident share and cannot buy it. THIRD gets the other resident share
    // but offers oats, which the resident seller does not want. THIRD can buy the visitor's fish
    // once the unusable visitor share is redistributed, regardless of either resident share.
    swap::run_noon_exchange(&rules, &mut state, &prices, &adjacent, noon).unwrap();
    assert_eq!(state.places[1].pops[THIRD].stock[fish], before + 1);
    assert_eq!(trip_expedition(&state).cargo[fish], 0);
}
