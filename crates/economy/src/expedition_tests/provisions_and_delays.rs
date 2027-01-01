//! Three-carrier convoys, located delays, noon exchange conservation, and waiting receipts.

use super::*;

// ---- Review 6 (CK-432): the same cases through the other phases and across a transfer ----

/// The submission's own nonmonotone first-fit convoy: three carriers whose first-fit takes three oats but not two, all of which move
/// on land and on water alike, so a transfer packs the same carriers again.
fn three_carrier_convoy() -> (Rules, EconomyState, Plan) {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let fleet = vehicles(&rules, &["hand_cart", "ox_cart", "covered_wagon"]);
    state.places[0].trade.vehicles = fleet
        .iter()
        .map(|v| Vehicle {
            number: v.number,
            kind: v.kind,
            pop: u32::try_from(PEASANT).unwrap(),
            free: true,
            materials: None,
        })
        .collect();
    state.trade.vehicles = 3;
    state.places[0].pops[PEASANT].workers = 3;
    let boat = rules.vehicles.iter().find_map(|kind| kind.water.clone());
    for (vehicle, (space, weight)) in fleet.iter().zip([(3, 13), (10, 14), (2, 18)]) {
        let kind = &mut rules.vehicles[vehicle.kind as usize];
        kind.carries_ml = space;
        kind.carries_g = weight;
        kind.water.clone_from(&boat);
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
    (rules, state, plan)
}

#[test]
fn ck518_market_admission_reassigns_purchases_before_a_later_loss() {
    let mut rules = herd_rules();
    let fleet = vehicles(&rules, &["hand_cart", "ox_cart"]);
    for (vehicle, space) in fleet.iter().zip([6, 5]) {
        let kind = &mut rules.vehicles[vehicle.kind as usize];
        kind.carries_ml = space;
        kind.carries_g = 100;
    }
    let earlier = good(&rules, "oats");
    let later = good(&rules, "barley");
    let unsold = good(&rules, "white_fish");
    for (index, weight) in [(earlier, 1), (later, 2), (unsold, 1)] {
        rules.goods[index].volume_ml = 1;
        rules.goods[index].weight_g = weight;
    }
    let none = vec![0; rules.goods.len()];
    let mut first = none.clone();
    first[earlier] = 5;
    let first_assignment = assign_leg(&rules, &fleet, 2, &first, &none, Mode::Land).unwrap();
    assert_eq!(first_assignment.loads[0].1, 5);
    let mut admitted = first;
    admitted[later] = 6;
    let admitted_assignment = assign_leg(&rules, &fleet, 2, &admitted, &none, Mode::Land).unwrap();
    assert_eq!(
        admitted_assignment
            .loads
            .iter()
            .map(|load| load.1)
            .collect::<Vec<_>>(),
        vec![6, 5]
    );
    let mut after_loss = admitted.clone();
    after_loss[earlier] = 4;
    let mut extra = none.clone();
    extra[unsold] = 1;
    after_loss[unsold] = 1;
    let departure = expedition::assign_market_load(
        &rules,
        &fleet,
        2,
        &admitted,
        &extra,
        &after_loss,
        &none,
        &none,
        None,
        Mode::Land,
    )
    .unwrap();
    assert_eq!(
        departure
            .loads
            .iter()
            .map(|load| load.1)
            .collect::<Vec<_>>(),
        vec![6, 5]
    );
    let mut on_return = after_loss.clone();
    on_return[later] -= 1;
    let mut departure_bought = after_loss.clone();
    departure_bought[unsold] = 0;
    let after_return_loss = expedition::assign_market_load(
        &rules,
        &fleet,
        2,
        &admitted,
        &extra,
        &on_return,
        &none,
        &none,
        Some((&departure_bought, &none)),
        Mode::Land,
    )
    .unwrap();
    assert_eq!(
        after_return_loss
            .loads
            .iter()
            .map(|load| load.1)
            .collect::<Vec<_>>(),
        vec![5, 5]
    );
}

#[test]
fn ck518_spoiled_cargo_keeps_its_carrier_slots_and_saved_pace() {
    let (mut rules, mut state, mut plan) = three_carrier_convoy();
    let oats = good(&rules, "oats");
    rules.goods[oats].spoil_ppm = 333_334;
    plan.cargo[oats] = 3;
    plan.supplies[oats] = 0;
    let fleet = vehicles(&rules, &["hand_cart", "ox_cart", "covered_wagon"]);
    let mut lost_cargo = plan.cargo.clone();
    lost_cargo[oats] = 2;
    assert!(assign_leg(&rules, &fleet, 3, &lost_cargo, &plan.supplies, Mode::Land).is_none());
    let left = hours(at(10, 5));
    state.order_trade(&rules, 0, PEASANT, plan, left).unwrap();
    tick(&rules, &mut state, at(10, 5));
    let trip = &mut state.places[0].trade.expeditions[0];
    let saved_pace = trip.pace_pm;
    spoilage::spoil_expedition(&rules, trip).unwrap();
    assert_eq!(trip.cargo[oats], 2);
    assert_eq!(trip.reckoned_cargo[oats], 3);
    assert_eq!(trip.pace_pm, saved_pace);
    validate_trade_state_at(&rules, &state, left + 1).unwrap();
    fixtures::save_fixture_prices(&mut state);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut restored = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut restored).unwrap();
    validate_trade_state_at(&rules, &restored, left + 1).unwrap();
    restored.places[0].trade.expeditions[0]
        .set_pace(&rules)
        .unwrap();
    assert_eq!(
        restored.places[0].trade.expeditions[0].reckoned_cargo[oats],
        2
    );
    validate_trade_state_at(&rules, &restored, left + 1).unwrap();
}

#[test]
fn a_convoy_that_ate_a_provision_crosses_a_transfer_with_the_load_it_was_packed_with_and_every_saved_hour_reloads()
 {
    let (rules, mut state, mut plan) = three_carrier_convoy();
    let oats = good(&rules, "oats");
    let fleet = vehicles(&rules, &["hand_cart", "ox_cart", "covered_wagon"]);
    // A fresh packing of the two oats left after the first noon fails, which is what a transfer used to do with them.
    let smaller = goods(&rules, &[("oats", 2)]);
    assert!(assign_leg(&rules, &fleet, 3, &plan.cargo, &smaller, Mode::Water).is_none());
    // Ten hours on land (past the first noon, which is seven hours out), then the water.
    plan.out = vec![fixed_leg(Mode::Land, 10), fixed_leg(Mode::Water, 6)];
    let left = hours(at(10, 5));
    state.order_trade(&rules, 0, PEASANT, plan, left).unwrap();
    for step in 0..40 {
        tick(&rules, &mut state, date_of(left + step));
        let clock = left + step + 1;
        validate_trade_state_at(&rules, &state, clock).unwrap();
        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
        validate_trade_state_at(&rules, &decoded, clock).unwrap();
        if trip_expedition(&state).phase == Phase::Waiting {
            break;
        }
    }
    let expedition = trip_expedition(&state);
    assert_eq!(expedition.phase, Phase::Waiting, "it crossed the transfer");
    assert_eq!(expedition.supplies[oats], 2, "it ate one at the noon");
}

#[test]
fn a_noon_departure_has_no_meal_until_supper_and_both_departures_reload() {
    for (daily, fed, moved) in [(true, None, true), (false, None, false)] {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        let mut plan = the_plan(&rules, 30, 5);
        plan.out[0] = road(45_000, (0, 1));
        let noon = hours(at(10, 12));
        state.order_trade(&rules, 0, PEASANT, plan, noon).unwrap();
        if daily {
            tick(&rules, &mut state, at(10, 12));
        } else {
            // The hour's step alone: the job starts after the expeditions have moved, and nothing is eaten until supper.
            let place = &mut state.places[0];
            trade::start_ready(&rules, place, &mut state.trade, noon, false).unwrap();
        }
        let expedition = trip_expedition(&state);
        assert_eq!(expedition.daily, daily);
        assert_eq!(expedition.fed, fed);
        assert_eq!(expedition.leg != 0 || expedition.done != ratio(0, 1), moved);
        let clock = noon + 1;
        validate_trade_state_at(&rules, &state, clock).unwrap();
        let mut old_noon_fed = state.clone();
        old_noon_fed.places[0].trade.expeditions[0].fed = Some(noon);
        assert!(validate_trade_state_at(&rules, &old_noon_fed, clock).is_err());
        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
        validate_trade_state_at(&rules, &decoded, clock).unwrap();
        // The other phase's history is not this one's: claiming the other departure, is refused.
        let mut forged = state.clone();
        let trip = &mut forged.places[0].trade.expeditions[0];
        trip.daily = !daily;
        assert!(validate_trade_state_at(&rules, &forged, clock).is_err());
        for hour in 13..=18 {
            tick(&rules, &mut state, at(10, hour));
        }
        assert_eq!(trip_expedition(&state).fed, Some(noon + 6));
        validate_trade_state_at(&rules, &state, noon + 7).unwrap();
    }
}

#[test]
fn a_mixed_speed_leg_and_a_located_delay_put_the_expedition_where_its_movement_is_after_a_save() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let mut plan = the_plan(&rules, 30, 5);
    // On foot, at the walking pace of 1,000, so the hours are the stretches' own.
    plan.vehicles.clear();
    plan.cargo.fill(0);
    plan.wanted.fill(0);
    plan.supplies.fill(0);
    plan.supplies[good(&rules, "oats")] = 2;
    // Two equal stretches of 6,000 and 2,000 metres an hour (one hour and three), then a boarding delay of five hours at the shore.
    plan.out = vec![Leg {
        tide: None,
        mode: Mode::Land,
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
        fixed: ratio(5, 1),
        delays: Delays::AtEnd,
        key: [0; 4],
        along: Vec::new(),
        path: vec![[0, 0], [200, 0], [400, 0]],
    }];
    let left = hours(at(10, 5));
    state.order_trade(&rules, 0, PEASANT, plan, left).unwrap();
    let mut seen = Vec::new();
    for step in 0..12 {
        tick(&rules, &mut state, date_of(left + step));
        let clock = left + step + 1;
        validate_trade_state_at(&rules, &state, clock).unwrap();
        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
        validate_trade_state_at(&rules, &decoded, clock).unwrap();
        let (live, saved) = (
            trip_expedition(&state).position(),
            trip_expedition(&decoded).position(),
        );
        assert_eq!(live, saved, "a loaded game is where the unbroken one is");
        seen.push(live.map(|(x, _)| x));
        if trip_expedition(&state).phase == Phase::Waiting {
            break;
        }
    }
    // The hour's step starts the job at the end of the first tick, so it moves from the next: the first stretch takes one hour to the
    // middle, a third of the second takes it to two thirds of the way (not one sixth), and the five hours of boarding are waited out
    // at the end before it arrives.
    let at_x = |numer: u128, denom: u128| Some(ratio(numer, denom));
    assert_eq!(seen[0], at_x(0, 1));
    assert_eq!(seen[1], at_x(200, 1), "one hour is the whole first stretch");
    assert_eq!(seen[2], at_x(800, 3));
    assert_eq!(seen[3], at_x(1000, 3));
    assert!(
        seen[4..9].iter().all(|x| *x == at_x(400, 1)),
        "it waits at the shore: {seen:?}"
    );
    assert_eq!(
        seen[9],
        at_x(400, 1),
        "it arrived, so it waits at the end of the way"
    );
}

#[test]
fn a_delay_at_the_start_of_a_leg_is_waited_out_at_its_first_point_and_one_at_the_end_at_its_last() {
    let stretch = |delays, hours: u128| Leg {
        tide: None,
        mode: Mode::Land,
        terms: vec![Term {
            work: ratio(3000, 1),
            speed: Speed::Plain(3000),
        }],
        fixed: ratio(hours, 1),
        delays,
        key: [0; 4],
        along: Vec::new(),
        path: vec![[0, 0], [100, 0]],
    };
    let x = |leg: &Leg, fraction: (u128, u128)| {
        leg.position(&ratio(fraction.0, fraction.1)).map(|(x, _)| x)
    };
    // A landing: two hours at the shore, then the one hour of walking.
    let landing = stretch(Delays::AtStart, 2);
    assert_eq!(x(&landing, (1, 3)), Some(ratio(0, 1)), "still at the shore");
    assert_eq!(
        x(&landing, (2, 3)),
        Some(ratio(0, 1)),
        "its last moment there"
    );
    assert_eq!(x(&landing, (5, 6)), Some(ratio(50, 1)));
    assert_eq!(x(&landing, (1, 1)), Some(ratio(100, 1)));
    // A boarding: the walking first, then two hours at the shore.
    let boarding = stretch(Delays::AtEnd, 2);
    assert_eq!(x(&boarding, (1, 6)), Some(ratio(50, 1)));
    assert_eq!(x(&boarding, (1, 3)), Some(ratio(100, 1)));
    assert_eq!(
        x(&boarding, (2, 3)),
        Some(ratio(100, 1)),
        "waiting at the shore"
    );
    // A ford spread along the stretch moves it on all the time.
    let ford = stretch(Delays::Along, 2);
    assert_eq!(x(&ford, (1, 2)), Some(ratio(50, 1)));
    // At half the pace the walking takes twice as long: an hour of it is half the stretch, the same place whichever pace the progress
    // was made at, and the rest of the delay still takes its two hours.
    let walked = boarding.progress_after(&ratio(0, 1), &ratio(1, 1), 500);
    assert_eq!(walked, ratio(1, 6));
    assert_eq!(
        boarding.position(&walked).map(|(x, _)| x),
        Some(ratio(50, 1))
    );
    assert_eq!(boarding.hours_left(&walked, 500), ratio(3, 1));
    assert_eq!(boarding.hours_left(&walked, 2000), ratio(9, 4));
}

#[test]
fn every_hour_of_whole_trips_validates_live_and_after_a_save_whatever_the_departure_hour_and_phase()
{
    // Whole trips from every hour of a day (a noon departure in both its phases), over supplies from none to plenty and legs of a few
    // hours to some days: each hour's state, taken as the saved clock says, validates as it is and as it is after a save and load.
    let mut checked = 0;
    for hour in 0..24_u8 {
        for noon_in_hours_step in [false, true] {
            if noon_in_hours_step && hour != 12 {
                continue;
            }
            for (out, back, oats) in [(3_u64, 2_u64, 0_u64), (20, 5, 1), (30, 30, 3), (60, 20, 8)] {
                let mut rules = herd_rules();
                let mut state = two_places(&mut rules);
                let mut plan = the_plan(&rules, out, back);
                plan.supplies[good(&rules, "oats")] = oats;
                let departure = hours(at(10, hour));
                state
                    .order_trade(&rules, 0, PEASANT, plan, departure)
                    .unwrap();
                for step in 0..200 {
                    let now = departure + step;
                    if noon_in_hours_step && step == 0 {
                        // The hour's step alone starts the job, after the expeditions have moved, with no daily step before it.
                        let place = &mut state.places[0];
                        trade::start_ready(&rules, place, &mut state.trade, now, false).unwrap();
                    } else {
                        tick(&rules, &mut state, date_of(now));
                    }
                    let clock = now + 1;
                    validate_trade_state_at(&rules, &state, clock).unwrap_or_else(|error| {
                        panic!("hour {hour} legs {out}/{back} oats {oats} step {step}: {error:?}")
                    });
                    let mut bytes = Vec::new();
                    state.encode(&mut bytes).unwrap();
                    let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
                    validate_trade_state_at(&rules, &decoded, clock).unwrap();
                    assert_eq!(decoded.to_bytes().unwrap(), bytes);
                    checked += 1;
                    if state.places[0].trade.expeditions.is_empty() {
                        break;
                    }
                }
                assert!(
                    state.places[0].trade.expeditions.is_empty(),
                    "it came home: hour {hour} legs {out}/{back} oats {oats}"
                );
            }
        }
    }
    assert!(checked > 1000, "{checked} hours were checked");
}

/// Every good in the world, by good: the pops' stores, the buildings' stocks and what each expedition carries.
fn world_total(rules: &Rules, state: &EconomyState) -> Vec<u64> {
    let mut sum = vec![0_u64; rules.goods.len()];
    for place in &state.places {
        for pop in &place.pops {
            for (index, units) in pop.stock.iter().enumerate() {
                sum[index] += units;
            }
        }
        for building in &place.buildings {
            for (index, units) in building.stock.iter().enumerate() {
                sum[index] += units;
            }
        }
        for expedition in &place.trade.expeditions {
            for (index, total) in sum.iter_mut().enumerate() {
                *total += expedition.cargo[index]
                    + expedition.received_live[index]
                    + expedition.supplies[index];
            }
        }
    }
    sum
}

#[test]
fn ck474_each_noon_of_a_stay_conserves_market_stock() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let barley = good(&rules, "barley");
    let fish = good(&rules, "white_fish");
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    farm.market_capacity_ml_per_unit =
        5 * (rules.goods[barley].volume_ml + rules.goods[fish].volume_ml);
    farm.market_capacity_g_per_unit =
        5 * (rules.goods[barley].weight_g + rules.goods[fish].weight_g);
    let mut plan = the_plan(&rules, 6, 5);
    plan.wanted[fish] = 4;
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    for day in 10..=11 {
        let now = hours(at(day, 12));
        let prices: Vec<_> = state
            .places
            .iter()
            .map(|p| p.prices_milli.clone())
            .collect();
        let before = world_total(&rules, &state);
        swap::run_noon_exchange(&rules, &mut state, &prices, &BTreeMap::new(), now).unwrap();
        assert_eq!(world_total(&rules, &state), before, "exchange on day {day}");
        assert_eq!(
            trip_expedition(&state).phase,
            if day == 10 {
                Phase::Waiting
            } else {
                Phase::Homeward
            }
        );
        for place in &mut state.places {
            trade::count_days_away(place);
        }
        run_trade_hour(&rules, &mut state, at(day, 12)).unwrap();
        if day == 10 {
            for hour in 13..=23 {
                tick(&rules, &mut state, at(day, hour));
            }
            for hour in 0..=11 {
                tick(&rules, &mut state, at(day + 1, hour));
            }
        }
    }
}

/// A destination at noon with its pops, a waiting visitor carrying fish and wanting oats home, and a neighbouring place, the stocks,
/// wants, prices and wealth of each rolled, the neighbour adjacent or not. Returns the visitor's cargo of fish as well.
fn exchange_world(
    roll: &mut impl FnMut(u64) -> u64,
) -> (Rules, EconomyState, BTreeMap<String, Vec<NearbyPlace>>, u64) {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let (fish, oats) = (good(&rules, "white_fish"), good(&rules, "oats"));
    // The visitor takes fish and wants oats home.
    let carried = 1 + roll(4);
    state.places[0].pops[PEASANT].stock[fish] += carried;
    let mut plan = the_plan(&rules, 6, 5);
    plan.cargo.fill(0);
    plan.wanted.fill(0);
    plan.cargo[fish] = carried;
    plan.wanted[oats] = 1 + roll(4);
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let dest = &mut state.places[1];
    for (id, price) in [
        ("white_fish", 1 + roll(3)),
        ("oats", 1 + roll(3)),
        ("barley", 1 + roll(3)),
    ] {
        set_price(&rules, dest, id, price);
    }
    let hides = good(&rules, "hides");
    dest.pops[PEASANT].stock[hides] += roll(40);
    dest.pops[THIRD].stock[hides] += roll(40);
    capacity(&mut rules, dest, THIRD, 1_000_000);
    let clamp = |rules: &Rules, dest: &PlaceState, pop: usize, id: &str, units: u64| {
        units.min(target(rules, dest, pop, id))
    };
    for pop in [PEASANT, THIRD] {
        let units = clamp(&rules, dest, pop, "white_fish", roll(4));
        want(&rules, dest, pop, "white_fish", units);
        spare(&rules, dest, pop, "oats", roll(4));
    }
    spare(&rules, dest, CLERGY, "white_fish", roll(4));
    let units = clamp(&rules, dest, CLERGY, "barley", roll(4));
    want(&rules, dest, CLERGY, "barley", units);
    let mut neighbour = place(&rules, 1);
    neighbour.id = "neighbour".to_owned();
    settle_the_rest(&rules, &mut neighbour, &[]);
    capacity(&mut rules, &mut neighbour, 0, 1_000_000);
    // The neighbour's prices run wide, so it sometimes buys all it wants in the first pass (the last buyer gone) and sometimes cannot
    // pay at all.
    for (id, price) in [("white_fish", 1 + roll(4)), ("barley", 1 + roll(4))] {
        set_price(&rules, &mut neighbour, id, price);
    }
    let units = clamp(&rules, &neighbour, 0, "white_fish", roll(4));
    want(&rules, &mut neighbour, 0, "white_fish", units);
    spare(&rules, &mut neighbour, 0, "barley", roll(3));
    state.places.push(neighbour);
    let near = roll(3) != 0;
    let adjacent = if near {
        BTreeMap::from([(
            "dest".to_owned(),
            vec![NearbyPlace {
                id: "neighbour".to_owned(),
                distance_m: 3000,
            }],
        )])
    } else {
        BTreeMap::new()
    };
    (rules, state, adjacent, carried)
}

#[test]
fn one_noon_exchange_conserves_every_pool_across_both_passes_with_pops_a_visitor_and_neighbours() {
    // A scarce good claimed by the destination's pops, a waiting visitor and a neighbouring place, in many mixes of stock, wants,
    // prices and wealth, with and without the neighbour: nothing is made or lost between the pops, the visitor and the neighbour, no
    // store goes negative or past what it wanted, and whatever a share was kept for is spent or forfeited, never double spent.
    let mut state_seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut roll = move |below: u64| {
        state_seed = state_seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state_seed >> 33) % below
    };
    let (mut traded, mut visitor_traded, mut neighbour_traded) = (0, 0, 0);
    for case in 0..400 {
        let (rules, mut state, adjacent, carried) = exchange_world(&mut roll);
        let (fish, oats, barley) = (
            good(&rules, "white_fish"),
            good(&rules, "oats"),
            good(&rules, "barley"),
        );
        let prices: Vec<_> = state
            .places
            .iter()
            .map(|p| p.prices_milli.clone())
            .collect();
        let before = world_total(&rules, &state);
        let (barley_before, fish_before) = (
            state.places[2].pops[0].stock[barley],
            state.places[2].pops[0].stock[fish],
        );
        swap::run_noon_exchange(&rules, &mut state, &prices, &adjacent, hours(at(11, 12)))
            .unwrap_or_else(|error| panic!("case {case}: {error:?}"));
        let after = world_total(&rules, &state);
        assert_eq!(after, before, "case {case}: every good is conserved");
        let visitor = trip_expedition(&state);
        if visitor.cargo[fish] != carried || visitor.cargo[oats] != 0 {
            visitor_traded += 1;
        }
        if state.places[2].pops[0].stock[barley] != barley_before
            || state.places[2].pops[0].stock[fish] != fish_before
        {
            neighbour_traded += 1;
        }
        traded += 1;
    }
    assert!(
        visitor_traded > 50,
        "the visitor traded in {visitor_traded} of {traded}"
    );
    assert!(
        neighbour_traded > 20,
        "the neighbour traded in {neighbour_traded} of {traded}"
    );
}

// ---- Review 7 (CK-432): the reviewer's probes ----

#[test]
fn exhausting_provisions_during_a_located_delay_preserves_elapsed_wait_and_position() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let mut plan = the_plan(&rules, 30, 5);
    plan.supplies.fill(0);
    plan.out[0] = road(45_000, (4, 1));
    plan.out[0].delays = Delays::AtStart;
    plan.out[0].path = vec![[0, 0], [1000, 0]];

    let departure = hours(at(10, 5));
    state
        .order_trade(&rules, 0, PEASANT, plan, departure)
        .unwrap();
    for hour in 5..12 {
        tick(&rules, &mut state, at(10, hour));
    }
    let trip = trip_expedition(&state);
    let before = trip.position().unwrap();
    let before_pace = trip.pace_pm;
    assert!(before.0 > ratio(0, 1), "already passed the four-hour delay");
    assert!(!trip.gone);

    // Feeding is the daily step. No movement has run at this noon yet.
    expedition::feed(&rules, &mut state.places[0], hours(at(10, 18))).unwrap();
    let trip = trip_expedition(&state);
    assert!(trip.gone && trip.pace_pm < before_pace);
    assert_eq!(trip.position().unwrap(), before);
}

#[test]
fn a_waiting_expedition_has_the_same_arrival_position_after_a_save() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let mut plan = the_plan(&rules, 6, 5);
    plan.out[0] = road(1_000, (0, 1));
    plan.out[0].path = vec![[0, 0], [1000, 1500]];
    assert_eq!(
        plan.out[0].position(&ratio(1, 1)),
        Some((ratio(1000, 1), ratio(1500, 1)))
    );
    let departure = hours(at(10, 5));
    state
        .order_trade(&rules, 0, PEASANT, plan, departure)
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    assert_eq!(trip_expedition(&state).phase, Phase::Waiting);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let restored = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    validate_trade_state_at(&rules, &restored, hours(at(10, 12))).unwrap();
    assert_eq!(
        trip_expedition(&restored).position(),
        Some((ratio(1000, 1), ratio(1500, 1)))
    );
}

#[test]
fn ck474_waiting_receipts_round_trip_and_require_a_market_noon() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let departure = hours(at(10, 5));
    let plan = the_plan(&rules, 6, 5);
    state
        .order_trade(&rules, 0, PEASANT, plan, departure)
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let noon = hours(at(10, 12));
    let barley = good(&rules, "barley");
    let fish = good(&rules, "white_fish");
    let sheep = good(&rules, "sheep");
    let trip = &mut state.places[0].trade.expeditions[0];
    trip.cargo[barley] -= 1;
    trip.sold[barley] = 1;
    trip.received[fish] = 1;
    trip.received_live[fish] = 1;
    trip.plan.wanted[sheep] = 1;
    trip.received[sheep] = 1;
    trip.received_live[sheep] = 1;
    trip.received_fleece.insert("sheep".into(), 1_000);
    let species = species_of(&rules, sheep).unwrap();
    trip.received_conditions.begin(species);
    let purchased = trip.received_live.clone();
    trip.commit_market_packing(&purchased);
    expedition::feed_one(&rules, trip, noon + 6).unwrap();
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let restored = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    validate_trade_state_at(&rules, &restored, noon + 7).unwrap();
    assert_eq!(trip_expedition(&restored).received[fish], 1);
    assert_eq!(trip_expedition(&restored).received_fleece["sheep"], 1_000);
    assert!(validate_trade_state_at(&rules, &restored, noon + 6).is_err());
    let mut invalid = restored.clone();
    invalid.places[0].trade.expeditions[0].received.pop();
    assert!(validate_trade_state_at(&rules, &invalid, noon + 7).is_err());
    let mut invalid = restored.clone();
    let trip = &mut invalid.places[0].trade.expeditions[0];
    trip.received_fleece.insert("sheep".into(), 12_001);
    assert!(
        validate_trade_state_at(&rules, &invalid, noon + 7)
            .unwrap_err()
            .to_string()
            .contains("received fleece")
    );
    let mut invalid = restored.clone();
    let trip = &mut invalid.places[0].trade.expeditions[0];
    trip.cargo[barley] = trip.plan.cargo[barley] + 1;
    assert!(validate_trade_state_at(&rules, &invalid, noon + 7).is_err());
    let mut invalid = restored.clone();
    invalid.places[0].trade.expeditions[0].phase = Phase::Outbound;
    assert!(
        validate_trade_state_at(&rules, &invalid, noon + 7)
            .unwrap_err()
            .to_string()
            .contains("only a waiting")
    );
    assert_ck474_saved_plan_bounds(&rules, &restored, noon, fish);
}

fn assert_ck474_saved_plan_bounds(rules: &Rules, restored: &EconomyState, noon: u64, fish: usize) {
    for bad_days in [0, 367] {
        let mut invalid = (*restored).clone();
        invalid.places[0].trade.expeditions[0].plan.market_days = bad_days;
        assert!(
            validate_trade_state_at(rules, &invalid, noon + 7)
                .unwrap_err()
                .to_string()
                .contains("market_days")
        );
    }
    let mut invalid = (*restored).clone();
    invalid.places[0].trade.expeditions[0].plan.back_load = Some(vec![1]);
    assert!(
        validate_trade_state_at(rules, &invalid, noon + 7)
            .unwrap_err()
            .to_string()
            .contains("back_load")
    );
    let mut invalid = (*restored).clone();
    invalid.places[0].trade.expeditions[0]
        .plan
        .back_load
        .as_mut()
        .unwrap()[fish] += 1;
    assert!(
        validate_trade_state_at(rules, &invalid, noon + 7)
            .unwrap_err()
            .to_string()
            .contains("back_load")
    );
    let mut invalid = (*restored).clone();
    let plan = &mut invalid.places[0].trade.expeditions[0].plan;
    plan.back_load = Some(
        plan.cargo
            .iter()
            .zip(&plan.wanted)
            .map(|(out, want)| out + want)
            .collect(),
    );
    let mut narrow = (*rules).clone();
    let cart = kind(&narrow, "ox_cart") as usize;
    narrow.vehicles[cart].carries_g = 1;
    narrow.vehicles[cart].carries_ml = 1;
    assert!(
        validate_trade_state_at(&narrow, &invalid, noon + 7)
            .unwrap_err()
            .to_string()
            .contains("back_load")
    );
}

#[test]
fn ck622_actual_returns_before_at_and_after_supper() {
    for home in [17_u8, 18, 19] {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        let mut plan = the_plan(&rules, 6, 5);
        plan.out[0] = fixed_leg(Mode::Land, 6);
        plan.back[0] = fixed_leg(Mode::Land, u64::from(home - 11));
        let departed = at(10, 5);
        state
            .order_trade(&rules, 0, PEASANT, plan, hours(departed))
            .unwrap();
        for hour in 5..12 {
            run_trade_hour(&rules, &mut state, at(10, hour)).unwrap();
        }
        run_noon_economy(&rules, &mut state, at(10, 12)).unwrap();
        for hour in 12..18 {
            run_trade_hour(&rules, &mut state, at(10, hour)).unwrap();
        }
        assert_eq!(state.places[0].trade.expeditions.is_empty(), home < 18);
        let (meal, segments) =
            run_supper(&rules, &mut state, at(10, 18), &BTreeMap::new()).unwrap();
        assert_eq!(meal.expedition_meals.len(), usize::from(home >= 18));
        assert!(segments.iter().all(daily_ledger::Segment::reconciles));
        if home >= 18 {
            let trip = trip_expedition(&state);
            assert_eq!(trip.fed, Some(hours(at(10, 18))));
            assert!(
                meal.expedition_meals
                    .values()
                    .all(|account| account.total_kcal > 0)
            );
        }
        run_trade_hour(&rules, &mut state, at(10, 18)).unwrap();
        assert_eq!(state.places[0].trade.expeditions.is_empty(), home <= 18);
        if home == 19 {
            run_trade_hour(&rules, &mut state, at(10, 19)).unwrap();
            assert!(state.places[0].trade.expeditions.is_empty());
        }
    }
}

#[test]
fn ck622_returned_opened_food_reconciles_separately_from_whole_goods() {
    let mut rules = herd_rules();
    let oats = good(&rules, "oats");
    rules.goods[oats].spoil_ppm = 0;
    let mut state = two_places(&mut rules);
    let start = hours(at(9, 15));
    initialize_supper(&rules, &mut state, start).unwrap();
    let mut plan = the_plan(&rules, 6, 5);
    plan.out[0] = fixed_leg(Mode::Land, 6);
    plan.back[0] = fixed_leg(Mode::Land, 6);
    state.order_trade(&rules, 0, PEASANT, plan, start).unwrap();
    for hour in 15..=23 {
        if hour == 18 {
            run_supper(&rules, &mut state, at(9, hour), &BTreeMap::new()).unwrap();
        }
        run_trade_hour(&rules, &mut state, at(9, hour)).unwrap();
    }
    let packed = trip_expedition(&state).food.pantry_kcal[oats];
    assert!(packed > 0);
    for hour in 0..12 {
        run_trade_hour(&rules, &mut state, at(10, hour)).unwrap();
    }
    run_noon_economy(&rules, &mut state, at(10, 12)).unwrap();
    for hour in 12..18 {
        run_trade_hour(&rules, &mut state, at(10, hour)).unwrap();
    }
    assert!(state.places[0].trade.expeditions.is_empty());
    let (meal, segments) = run_supper(&rules, &mut state, at(10, 18), &BTreeMap::new()).unwrap();
    let interval = &meal.pantry_intervals[&state.places[0].id];
    assert_eq!(interval.returned_kcal[oats], u128::from(packed));
    assert_eq!(
        interval.opening_kcal[oats] + interval.returned_kcal[oats],
        interval.closing_kcal[oats]
    );
    assert!(segments.iter().all(daily_ledger::Segment::reconciles));
}

#[test]
fn ck894_a_crew_cannot_eat_grain_that_must_be_milled() {
    let eaten = |marked: bool| {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        let plan = the_plan(&rules, 30, 5);
        let departure = hours(at(10, 5));
        state
            .order_trade(&rules, 0, PEASANT, plan, departure)
            .unwrap();
        tick(&rules, &mut state, at(10, 5));
        let oats = good(&rules, "oats");
        let before = trip_expedition(&state).supplies[oats];
        assert!(before > 0);
        if marked {
            food_plan::tests::mark(&mut rules.goods[oats]);
        }
        expedition::feed(&rules, &mut state.places[0], hours(at(10, 18))).unwrap();
        before - trip_expedition(&state).supplies[oats]
    };
    assert!(eaten(false) > 0);
    assert_eq!(eaten(true), 0);
}
