//! Mixed-vehicle convoys, transfers, animal swaps, hand-cart food, and expired-job return.

use super::*;
use ck_economy_consumption::fixtures::target;

#[test]
fn a_convoy_travels_at_its_slowest_members_pace_and_carries_the_fractions_of_an_hour_to_the_next_leg()
 {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let wagon = add_vehicle(&mut state, &rules, "covered_wagon");
    let mut plan = the_plan(&rules, 6, 5);
    plan.vehicles = vec![1, wagon];
    plan.people = vec![(u32::try_from(PEASANT).unwrap(), 4)];
    plan.cargo[good(&rules, "barley")] = 18;
    // Two legs of 3,000 work each over 1,500 metres an hour.
    plan.out = vec![road(3000, (0, 1)), road(3000, (0, 1))];
    plan.back = vec![road(3000, (0, 1))];
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    // First fit in carrier order fills the ox-cart first: 18 barley and 7 of the 8 oats weigh 493.9 kg of its 500, so its load factor is
    // 1000 - floor(250 x 493,900 / 500,000) = 754 and its pace floor(800 x 754 / 1000) = 603, below the wagon's, which carries one oat.
    let expedition = trip_expedition(&state);
    assert_eq!(expedition.pace_pm, 603);
    assert_eq!(
        expedition.limiter,
        Limiter::Vehicle(kind(&rules, "ox_cart"))
    );
    // At 603 the speed is floor(1,500 x 603 / 1000) = 904, so a leg takes 3000 / 904 hours. After three hours 2,712 of its 3,000 are done.
    for hour in 6..9 {
        tick(&rules, &mut state, at(10, hour));
    }
    let expedition = trip_expedition(&state);
    assert_eq!(
        (expedition.leg, expedition.done.clone()),
        (0, ratio(113, 125))
    );
    // The fourth hour finishes the leg and the 0.18 hour left over is carried: 616 of the second leg's 3,000.
    tick(&rules, &mut state, at(10, 9));
    let expedition = trip_expedition(&state);
    assert_eq!(
        (expedition.leg, expedition.done.clone()),
        (1, ratio(77, 375))
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The test follows both route legs and the market handoff."
)]
fn a_cart_and_a_boat_change_what_moves_at_a_transfer_and_the_return_load_sets_the_pace_back() {
    let mut rules = herd_rules();
    // The shipped numbers let no cart carry a boat that can carry it back (a currach takes 2 m3 aboard a cart that holds 1.5, a wagon 5 m3
    // aboard a currach that holds 3), so the case gives the currach the room of a hand cart's load and the cart the room of a currach's.
    let currach = kind(&rules, "currach") as usize;
    rules.vehicles[currach].carried_g = Some(100_000);
    rules.vehicles[currach].carried_ml = Some(400_000);
    let mut state = two_places(&mut rules);
    // The market's ask and willing price exchange the barley for two fish.
    for place in &mut state.places {
        set_price(&rules, place, "barley", 6);
    }
    let boat = add_vehicle(&mut state, &rules, "currach");
    let (barley, oats, fish) = (
        good(&rules, "barley"),
        good(&rules, "oats"),
        good(&rules, "white_fish"),
    );
    let mut plan = the_plan(&rules, 1, 1);
    plan.vehicles = vec![1, boat];
    plan.vehicles[0] = add_vehicle(&mut state, &rules, "hand_cart");
    plan.people = vec![(u32::try_from(PEASANT).unwrap(), 4)];
    plan.cargo = vec![0; rules.goods.len()];
    plan.cargo[barley] = 1;
    plan.supplies = vec![0; rules.goods.len()];
    plan.supplies[oats] = 1;
    plan.wanted = vec![0; rules.goods.len()];
    plan.wanted[fish] = 2;
    let water = |hours: u128| Leg {
        tide: None,
        mode: Mode::Water,
        terms: vec![Term {
            work: ratio(hours * 1700, 1),
            speed: Speed::Plain(1700),
        }],
        fixed: ratio(0, 1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    };
    let transfer = || Leg {
        tide: None,
        mode: Mode::Land,
        terms: Vec::new(),
        fixed: ratio(2, 1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    };
    // The way out crosses a ford (three quarters of an hour of delay) on land, then boards; the way back lands and crosses the ford.
    plan.out = vec![road(1500, (3, 4)), transfer(), water(3)];
    plan.back = vec![water(3), transfer(), road(1500, (3, 4))];
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    // On land the hand cart moves with the currach in it: 100 + 21.8 + 14.5 = 136.3 kg of its 150 kg, so floor(1000 x (1000 - 227) / 1000).
    assert_eq!(trip_expedition(&state).pace_pm, 773);
    assert_eq!(
        trip_expedition(&state).limiter,
        Limiter::Vehicle(kind(&rules, "hand_cart"))
    );
    let mut seen = Vec::new();
    let mut last = hours(at(10, 5));
    for step in 6..40 {
        last = hours(at(10, 5)) + step - 5;
        tick(&rules, &mut state, date_of(last));
        let Some(expedition) = state.places[0].trade.expeditions.first() else {
            break;
        };
        if expedition.phase != Phase::Outbound {
            break;
        }
        if seen.last() != Some(&(expedition.leg, expedition.pace_pm)) {
            seen.push((expedition.leg, expedition.pace_pm));
        }
    }
    // The pace is reckoned again on the water leg, where the currach moves with the hand cart aboard: 50 + 21.8 + 14.5 = 86.3 kg of its
    // 800 kg and its full crew of four: 1000 - floor(250 x 86,300 / 800,000) = 974.
    let water_pace = seen
        .iter()
        .find(|(leg, _)| *leg == 2)
        .map(|(_, pace)| *pace);
    assert_eq!(water_pace, Some(974));
    assert_eq!(trip_expedition(&state).phase, Phase::Waiting);
    // The noon market brings 2 fish (1 barley at ask 3_000, two fish at 1_500), and the way
    // back is lighter (2 fish and the oat, with no barley): its water leg is reckoned faster than the way out.
    for hour in last + 1..=hours(at(11, 12)) {
        tick(&rules, &mut state, date_of(hour));
    }
    let expedition = trip_expedition(&state);
    assert_eq!(expedition.phase, Phase::Homeward);
    assert_eq!(expedition.cargo[fish], 2);
    let mut back = Vec::new();
    for step in 0..40 {
        tick(&rules, &mut state, date_of(hours(at(11, 12)) + 1 + step));
        let Some(expedition) = state.places[0].trade.expeditions.first() else {
            break;
        };
        if back.last() != Some(&(expedition.leg, expedition.pace_pm)) {
            back.push((expedition.leg, expedition.pace_pm));
        }
    }
    assert!(state.places[0].trade.expeditions.is_empty(), "it came home");
    let back_water = back
        .iter()
        .find(|(leg, _)| *leg == 0)
        .map(|(_, pace)| *pace)
        .unwrap();
    // The oat was opened at the first noon, so the return carries only the 2 fish (0.9 kg) with the hand cart aboard: 50 + 0.9 = 50.9 kg
    // of the currach's 800: 1000 - floor(250 x 50,900 / 800,000) = 985.
    assert_eq!(back_water, 985);
    assert!(back_water > 974, "the lighter return load is faster");
    validate_trade_state(&rules, &state).unwrap();
}

/// Sets the job's animals as a swap would have, since the fixture has no seller of sheep.
pub(super) fn give_the_job_its_sheep(rules: &Rules, state: &mut EconomyState, head: u64) {
    let species = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "sheep")
        .unwrap();
    state.places[0].trade.jobs[0].animals[species] = head;
}

#[test]
fn twenty_sheep_start_with_one_crew_and_one_drover_and_twenty_one_never_start_and_the_job_is_given_up()
 {
    for (sheep, starts) in [(20_u64, true), (21, false)] {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        let mut plan = the_plan(&rules, 6, 5);
        plan.cargo = vec![0; rules.goods.len()];
        plan.cargo[good(&rules, "sheep")] = sheep;
        let made = hours(at(10, 5));
        state.order_trade(&rules, 0, PEASANT, plan, made).unwrap();
        give_the_job_its_sheep(&rules, &mut state, sheep);
        tick(&rules, &mut state, at(10, 5));
        if starts {
            // One person crews the cart at its fewest and the other drives the sheep, who go at 800. The cart carries the 8 oats of
            // supplies (116 kg of its 500): floor(800 x 942 / 1000) = 753, and at its fewest crew floor(753 x 700 / 1000) = 527.
            let expedition = trip_expedition(&state);
            assert_eq!(expedition.pace_pm, 527);
            assert_eq!(
                expedition.limiter,
                Limiter::Vehicle(kind(&rules, "ox_cart"))
            );
            continue;
        }
        // 21 sheep need two drovers and the cart its one crew: three people, and the plan sends two. It keeps gathering, ready, and
        // is given up in time, which lets its vehicle go and sends the animals back to a herd or on offer.
        assert!(state.places[0].trade.expeditions.is_empty());
        assert_eq!(state.places[0].trade.jobs.len(), 1);
        tick(&rules, &mut state, at(10, 6));
        assert!(state.places[0].trade.expeditions.is_empty());
        assert!(!state.places[0].trade.vehicles[0].free);
        run_trade_hour(&rules, &mut state, date_of(made + rules.job_giveup_hours)).unwrap();
        assert!(
            state.places[0].trade.vehicles[0].free,
            "the given-up job lets its vehicle go"
        );
        assert_eq!(
            state.places[0].trade.held(PEASANT),
            0,
            "and no hands were ever held"
        );
        let after = made + rules.job_giveup_hours + 1;
        validate_trade_state_at(&rules, &state, after).unwrap();
    }
}

#[test]
fn a_swap_is_made_only_up_to_what_still_assigns_on_every_leg_home_and_what_does_not_fit_is_given_away()
 {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let (oats, barley) = (good(&rules, "oats"), good(&rules, "barley"));
    // A barley is worth six oats (ask 3_000 -> 5 barley worth 15_000, enough for 10 oats at caravan's 1_500 willing price).
    // The destination's monks have 40 oats to spare and the visitor wants them all, but a hand cart holds 150 kg and an oat
    // weighs 14.5: ten oats fit the cart, but eleven do not. No provisions remain, so it leaves after this market.
    for place in &mut state.places {
        set_price(&rules, place, "barley", 6);
    }
    state.places[1].pops[CLERGY].stock[oats] += 40;
    let mut plan = the_plan(&rules, 6, 5);
    plan.vehicles = vec![add_vehicle(&mut state, &rules, "hand_cart")];
    plan.people = vec![(u32::try_from(PEASANT).unwrap(), 1)];
    plan.cargo = vec![0; rules.goods.len()];
    plan.cargo[barley] = 5;
    plan.wanted = vec![0; rules.goods.len()];
    plan.wanted[oats] = 10;
    plan.supplies = vec![0; rules.goods.len()];
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    // The plan's return load fits (it is checked when the job starts); the case then has the trip want all 40, as if the place offered
    // more than the forecast, so the check at the swap is what keeps the way home possible.
    state.places[0].trade.expeditions[0].plan.wanted[oats] = 40;
    // The noon's exchange comes before the expedition eats and leaves.
    for hour in 6..=12 {
        tick(&rules, &mut state, at(10, hour));
    }
    let expedition = trip_expedition(&state);
    assert_eq!(expedition.phase, Phase::Homeward);
    // Ten oats fit; an eleventh would make 159.5 kg.
    assert_eq!((expedition.cargo[oats], expedition.supplies[oats]), (10, 0));
    assert!(expedition.food.pantry_kcal.is_empty());
    assert!(
        expedition.fed.is_none(),
        "no supper has run before this market noon"
    );
    assert!(expedition.assigns_home(&rules, &expedition.cargo));
    let mut one_more = expedition.cargo.clone();
    one_more[oats] += 1;
    assert!(
        !expedition.assigns_home(&rules, &one_more),
        "an eleventh would not assign"
    );
    // The two barley left do not fit beside them, so they are given to the monks, who want barley and have room: nothing is thrown away.
    assert_eq!(expedition.cargo[barley], 0);
    let monks = &state.places[1];
    assert_eq!(
        monks.pops[CLERGY].stock[barley],
        target(&rules, monks, CLERGY, "barley") - 10 + 5
    );
    assert_eq!(monks.counters.current.losses, 0);
    assert_eq!(
        monks.pops[CLERGY].stock[oats],
        target(&rules, monks, CLERGY, "oats") + 40 - 10
    );
}

#[test]
fn ck474_hand_cart_counts_the_food_aboard_when_packing_after_a_stay() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let (oats, barley) = (good(&rules, "oats"), good(&rules, "barley"));
    state.places[0].pops[PEASANT].stock[oats] += 100;
    for place in &mut state.places {
        // At this ask one oat stays a fair payment for one barley as the merchant's want shrinks.
        place.prices_milli[barley] = 2_750;
    }
    state.places[1].pops[CLERGY].stock[oats] += 40;
    let mut plan = the_plan(&rules, 6, 5);
    plan.vehicles = vec![add_vehicle(&mut state, &rules, "hand_cart")];
    plan.people = vec![(u32::try_from(PEASANT).unwrap(), 1)];
    plan.cargo.fill(0);
    plan.cargo[barley] = 5;
    plan.wanted.fill(0);
    plan.wanted[oats] = 7;
    plan.supplies.fill(0);
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    state.places[0].pops[PEASANT].stock[oats] -= 3;
    state.places[0].pops[PEASANT].stock[barley] -= 3;
    let trip = &mut state.places[0].trade.expeditions[0];
    trip.supplies[oats] = 3;
    trip.cargo[barley] += 3;
    trip.plan.wanted[oats] = 40;
    for hour in 6..=12 {
        tick(&rules, &mut state, at(10, hour));
    }
    assert_eq!(
        trip_expedition(&state).phase,
        Phase::Waiting,
        "{:?}",
        trip_expedition(&state)
    );
    for hour in 13..=23 {
        tick(&rules, &mut state, at(10, hour));
    }
    for hour in 0..=12 {
        tick(&rules, &mut state, at(11, hour));
    }
    assert_eq!(trip_expedition(&state).phase, Phase::Waiting);
    for hour in 13..=23 {
        tick(&rules, &mut state, at(11, hour));
    }
    for hour in 0..=11 {
        tick(&rules, &mut state, at(12, hour));
    }
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|p| p.prices_milli.clone())
        .collect();
    swap::run_noon_exchange(
        &rules,
        &mut state,
        &prices,
        &BTreeMap::new(),
        hours(at(12, 12)),
    )
    .unwrap();
    let trip = trip_expedition(&state);
    assert_eq!(trip.phase, Phase::Homeward);
    assert!(trip.supplies[oats] > 0);
    let mut extra = trip.cargo.clone();
    extra[oats] += 1;
    assert!(
        !trip.assigns_home(&rules, &extra),
        "one more oat cannot fit beside provisions"
    );
    let mut without_food = trip.clone();
    without_food.supplies[oats] = 0;
    assert!(
        without_food.assigns_home(&rules, &extra),
        "the provisions occupy the space"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The full trip witnesses departure, census, wages and daily away accounting."
)]
fn hired_hands_are_paid_when_the_trip_starts_held_while_away_and_counted_as_days_away_at_each_noon()
{
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    // The monks work a farm at a posted wage of 6,000: one head for one day is worth 201.
    let farm = add_building(&rules, &mut state.places[0], "farm", 1);
    state.places[0].buildings[farm].method_levels[0] = 1;
    state.places[0].buildings[farm].employment[CLERGY].workers = 600;
    state.places[0].pops[CLERGY].employment[farm].workers = 600;
    state.places[0].buildings[farm].employment[CLERGY]
        .jobs
        .insert("peasant_labour".into(), 600);
    state.places[0].pops[CLERGY].employment[farm]
        .jobs
        .insert("peasant_labour".into(), 600);
    let split = SexCounts { men: 600, women: 0 };
    state.places[0].buildings[farm].employment[CLERGY]
        .sex_jobs
        .insert("peasant_labour".into(), split.clone());
    state.places[0].pops[CLERGY].employment[farm]
        .sex_jobs
        .insert("peasant_labour".into(), split);
    state.places[0].buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 6000);
    let mut plan = first_noon_plan(&rules, 6, 5);
    plan.people = vec![
        (u32::try_from(PEASANT).unwrap(), 1),
        (u32::try_from(CLERGY).unwrap(), 1),
    ];
    // A way out of 30 hours, so it is away at two noons: the first on the way, the second at the destination as it starts back.
    plan.out = vec![fixed_leg(Mode::Land, 30)];
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    let before_out = state.places[0].pops[PEASANT]
        .consumption
        .food_out_history
        .expected_kcal();
    let before_in = state.places[0].pops[CLERGY]
        .consumption
        .food_history
        .expected_kcal();
    tick(&rules, &mut state, at(10, 5));
    let expedition = trip_expedition(&state);
    assert_eq!(expedition.groups.len(), 2);
    // This older fixture has no disease states and therefore uses the legacy empty-row departure path.
    // Give a clone the sex rows that the new roster-aware departure saves, then verify expedition accounting.
    let mut with_rows = state.places[0].clone();
    for trip in &mut with_rows.trade.expeditions {
        for group in &mut trip.groups {
            group.rows = vec![away::AwayRow {
                building: None,
                job: None,
                sex: population::Sex::Man,
                count: group.count,
                flagged: 0,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [group.count, 0, 0, 0],
            }];
        }
    }
    for group in &with_rows.trade.expeditions[0].groups {
        let slot = group.pop as usize;
        let home = with_rows
            .trade
            .anonymous_at_home(
                slot,
                &with_rows.pops[slot].cells,
                &population::Population::default(),
            )
            .unwrap();
        assert_eq!(
            home.men.adults + group.count,
            with_rows.pops[slot].cells.men.adults
        );
    }
    assert!(
        expedition.groups[0].paid.is_empty(),
        "the trader's own people are not paid"
    );
    let paid = &expedition.groups[1].paid;
    assert_eq!(
        paid.len(),
        1,
        "the wage is paid in one good, once, at the start"
    );
    let paid_kcal = u128::from(paid[0].1) * u128::from(rules.goods[paid[0].0 as usize].kcal);
    assert_eq!(
        state.places[0].pops[PEASANT]
            .consumption
            .food_out_history
            .expected_kcal()
            - before_out,
        paid_kcal
    );
    assert_eq!(
        state.places[0].pops[CLERGY]
            .consumption
            .food_history
            .expected_kcal()
            - before_in,
        paid_kcal
    );
    assert!(
        state.places[0].pops[CLERGY].stock[paid[0].0 as usize] >= paid[0].1,
        "into the hired pop's store"
    );
    assert_eq!(
        state.places[0].trade.held(CLERGY),
        1,
        "the hired hand cannot be hired again"
    );
    assert_eq!(
        expedition.groups[1].by_building,
        vec![(u32::try_from(farm).unwrap(), 1)]
    );
    // Each noon the trip is under way counts a day away from the farm for that hand.
    for hour in 6..=23 {
        tick(&rules, &mut state, at(10, hour));
    }
    let away = state.places[0]
        .trade
        .days_away
        .get(&(u32::try_from(farm).unwrap(), u32::try_from(CLERGY).unwrap()));
    assert_eq!(away, Some(&1), "one noon so far");
    for hour in 0..=16 {
        tick(&rules, &mut state, at(11, hour));
    }
    assert!(state.places[0].trade.expeditions.is_empty());
    let away = state.places[0]
        .trade
        .days_away
        .get(&(u32::try_from(farm).unwrap(), u32::try_from(CLERGY).unwrap()));
    assert_eq!(
        away,
        Some(&2),
        "and one more at the second noon, which it spent at the destination"
    );
    assert_eq!(state.places[0].trade.held(CLERGY), 0);
}

#[test]
fn an_animal_it_brings_home_goes_to_a_herd_when_the_job_that_wanted_it_has_expired_and_otherwise_stays_on_offer()
 {
    // With a herd below its standard level and an expired job that lacked the animal, the head goes to the herd, not to the dead job.
    let mut rules = herd_rules();
    let mut state = cattle_trip(&mut rules, true);
    let made = hours(at(10, 5));
    state
        .order_build(&rules, 0, PEASANT, "ox_cart", made)
        .unwrap();
    let expired = state.places[0].trade.jobs.len() - 1;
    state.places[0].trade.jobs[expired].given_up = Some(made);
    run_trip(&rules, &mut state);
    assert!(
        state.places[0].trade.expeditions.is_empty(),
        "home and unloaded"
    );
    let herd = state.places[0]
        .buildings
        .iter()
        .position(|b| b.herds[0] > 0)
        .unwrap();
    assert_eq!(
        head(&state.places[0], herd),
        4,
        "the head joined the herd below its standard level"
    );
    assert!(
        state.places[0]
            .trade
            .jobs
            .iter()
            .all(|job| job.animals[0] == 0),
        "and no job, expired or not, holds it"
    );
    assert_eq!(state.places[0].trade.offered(PEASANT, 0), 0);
    validate_trade_state(&rules, &state).unwrap();
    // With no herd to take it and no job that lacks it, it stays with the trader on offer at the place, never lost, and is slaughtered
    // after the set time.
    let mut rules = herd_rules();
    let mut state = cattle_trip(&mut rules, false);
    run_trip(&rules, &mut state);
    assert!(state.places[0].trade.expeditions.is_empty());
    assert_eq!(
        state.places[0].trade.offered(PEASANT, 0),
        1,
        "a head is never lost"
    );
    let cattle = good(&rules, "cattle");
    assert_eq!(
        state.places[0].market.price(u32::try_from(cattle).unwrap()),
        Some(rules.goods[cattle].base_price * 1000)
    );
    let on_offer = state.places[0]
        .trade
        .jobs
        .iter()
        .find(|job| matches!(job.kind, JobKind::Held { .. }))
        .unwrap();
    assert_eq!(on_offer.given_up, Some(hours(at(10, 16))));
    validate_trade_state_at(&rules, &state, hours(at(10, 16))).unwrap();
    let slaughter = hours(at(10, 16)) + rules.held_animal_hours;
    run_trade_hour(&rules, &mut state, date_of(slaughter)).unwrap();
    assert_eq!(state.places[0].trade.offered(PEASANT, 0), 0);
    assert_eq!(
        state.places[0].pops[PEASANT].stock[good(&rules, "beef")],
        220
    );
}

#[test]
fn what_comes_home_for_a_pop_with_nobody_left_is_slaughtered_or_passed_on_at_once() {
    let mut rules = herd_rules();
    // More meat than the place can take.
    rules.herd_species[0].yields[0].units = 100_000_000;
    fixtures::shear_cattle(&mut rules);
    let mut state = cattle_trip(&mut rules, false);
    let clergy = u32::try_from(CLERGY).unwrap();
    let JobKind::Trade { plan } = &mut state.places[0].trade.jobs[0].kind else {
        panic!("a trade job");
    };
    plan.people = vec![(clergy, 2)];
    let church = add_building(&rules, &mut state.places[0], "monastery", 1);
    own(&mut state.places[0], church, CLERGY, 1);
    let house = storehouse(&rules, &mut state.places[0]);
    tick(&rules, &mut state, at(10, 5));
    assert_eq!(trip_expedition(&state).groups.len(), 1);
    let trip = &mut state.places[0].trade.expeditions[0];
    trip.fleece.insert("cattle".into(), 12_000);
    leave_nobody(&mut state.places[0], PEASANT);
    state.places[0].pops[PEASANT].stock.fill(0);
    for hour in 6..15 {
        tick(&rules, &mut state, at(10, hour));
    }
    let beef = good(&rules, "beef");
    let others = |place: &PlaceState| {
        let pops = [CLERGY, THIRD].map(|pop| place.pops[pop].stock[beef]);
        pops.iter().sum::<u64>() + place.buildings[church].stock[beef]
    };
    let before = others(&state.places[0]);
    initialize_supper(&rules, &mut state, hours(at(10, 15))).unwrap();
    for hour in 15..=16 {
        tick(&rules, &mut state, at(10, hour));
    }
    let trade = &state.places[0].trade;
    assert!(trade.expeditions.is_empty(), "home and unloaded");
    assert!(trade.jobs.is_empty(), "no head is held for the slot");
    assert!(trade.looks.is_empty());
    assert_eq!(
        (trade.vehicles[0].pop, trade.vehicles[0].free),
        (clergy, true)
    );
    // The storehouse has room, yet nothing stays with the slot: the others there take what they can and the rest is lost.
    let place = &state.places[0];
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    for held in [&place.pops[PEASANT].stock, &accounts.pops[PEASANT]] {
        assert!(held.iter().all(|units| *units == 0), "{held:?}");
    }
    let taken = others(place) - before;
    assert!(taken > 0);
    assert_eq!(taken + place.counters.current.lost[beef], 100_000_000);
    // The count to supper checks the place's stock against these flows.
    let received = fixtures::expeditions::entered_since_noon(
        &state,
        "home",
        "expedition supplies and cargo returned",
    )
    .unwrap();
    for yielded in &rules.herd_species[0].yields {
        assert_eq!(received[good(&rules, &yielded.good)], yielded.units);
    }
    // The wool that has grown on the animal comes too (CK-886).
    assert_eq!(received[good(&rules, "wool")], 1);
    assert_eq!(
        fixtures::expeditions::left_since_noon(&state, "home", "return overflow lost").unwrap(),
        state.places[0].counters.current.lost
    );
    validate_supper_state_at(&rules, &state, hours(at(10, 17))).unwrap();
    validate_trade_state_at(&rules, &state, hours(at(10, 17))).unwrap();
}

#[test]
fn an_expedition_out_of_food_goes_at_half_pace_and_a_vehicle_uses_up_a_unit_of_wear_for_each_30_days_of_travel()
 {
    let mut rules = herd_rules();
    // A wear of one unit for every three hours of travel makes the 30 days of the data short enough to watch.
    rules.expedition.wear_hours = 3;
    let mut state = two_places(&mut rules);
    let hardwood = good(&rules, "hardwood");
    let mut plan = the_plan(&rules, 30, 5);
    plan.supplies = vec![0; rules.goods.len()];
    plan.supplies[hardwood] = 2;
    plan.cargo = vec![0; rules.goods.len()];
    state.places[0].pops[PEASANT].stock[hardwood] += 2;
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    let full_pace = trip_expedition(&state).pace_pm;
    assert_eq!(trip_expedition(&state).supplies[hardwood], 2);
    for (hour, left) in [(6, 2), (7, 2), (8, 1), (9, 1), (10, 1), (11, 0), (12, 0)] {
        tick(&rules, &mut state, at(10, hour));
        assert_eq!(
            trip_expedition(&state).supplies[hardwood],
            left,
            "hour {hour}"
        );
    }
    for hour in 13..=18 {
        tick(&rules, &mut state, at(10, hour));
    }
    // No food was taken, so at the first supper the supplies are gone, and its pace is reckoned again with what is aboard then: the
    // wear is used up, so the empty cart at full crew goes at 800, and half of that is 400. With the 100 kg of hardwood it started at 760.
    assert_eq!(full_pace, 760);
    let expedition = trip_expedition(&state);
    assert!(expedition.gone);
    assert_eq!(expedition.pace_pm, 400);
    // Both reachable states validate: the exhausted one, and the start before any supper, with no food aboard and not yet gone.
    validate_trade_state_at(&rules, &state, hours(at(10, 18)) + 1).unwrap();
    let mut fresh = two_places(&mut rules);
    let mut bare = the_plan(&rules, 30, 5);
    bare.supplies = vec![0; rules.goods.len()];
    bare.cargo = vec![0; rules.goods.len()];
    fresh
        .order_trade(&rules, 0, PEASANT, bare, hours(at(10, 5)))
        .unwrap();
    tick(&rules, &mut fresh, at(10, 5));
    assert!(!fresh.places[0].trade.expeditions[0].gone);
    validate_trade_state_at(&rules, &fresh, hours(at(10, 5)) + 1).unwrap();
}
