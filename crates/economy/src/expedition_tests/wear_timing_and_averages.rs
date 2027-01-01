//! Movement wear accounting, CK-494 timing precision, daily references, and home averages.

use super::*;

#[test]
fn a_legs_progress_time_and_position_come_from_one_account_whatever_the_pace_does() {
    // Legs of mixed speeds with a delay along them, at their start and at their end, and a leg that is only a delay.
    let stretch = |work: u128, speed: u64| Term {
        work: ratio(work, 1),
        speed: Speed::Plain(speed),
    };
    let make = |delays, terms: Vec<Term>, fixed: u128| Leg {
        tide: None,
        mode: Mode::Land,
        terms,
        fixed: ratio(fixed, 1),
        delays,
        key: [0; 4],
        along: Vec::new(),
        path: vec![[0, 0], [100, 0], [300, 0]],
    };
    let mut legs = Vec::new();
    for delays in [Delays::Along, Delays::AtStart, Delays::AtEnd] {
        legs.push(make(
            delays,
            vec![stretch(6000, 6000), stretch(6000, 2000)],
            4,
        ));
        legs.push(make(delays, vec![stretch(3000, 1500)], 3));
    }
    legs.push(make(Delays::Along, Vec::new(), 5));
    let paces = [1_u32, 300, 604, 1000, 1700, 5000];
    let mut checked = 0;
    for leg in &legs {
        for first in paces {
            for second in paces {
                // Travel some hours at one pace, then the rest at another: the places visited do not move with the change of pace,
                // and what is left takes what the time still to do at the new pace says.
                let total = leg.hours(first);
                for tenth in 0..10_u128 {
                    let budget = &total * ratio(tenth, 10);
                    if budget >= total {
                        continue;
                    }
                    let done = leg.progress_after(&ratio(0, 1), &budget, first);
                    assert_eq!(leg.hours_left(&done, first), &total - &budget);
                    let before = leg.position(&done);
                    // Whatever pace comes next, the position is the one the progress gave.
                    assert_eq!(leg.position(&done), before);
                    // Travelling on at the new pace, the hours left shrink hour for hour.
                    let left = leg.hours_left(&done, second);
                    if left > ratio(1, 2) {
                        let later = leg.progress_after(&done, &ratio(1, 2), second);
                        assert_eq!(leg.hours_left(&later, second), &left - ratio(1, 2));
                        assert!(later >= done, "progress never goes back");
                    }
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 500);
}

// ---- Review 8 (CK-432): the reviewer's wear probe ----

#[test]
fn a_transfer_charges_wear_for_each_vehicles_own_movement() {
    let mut rules = herd_rules();
    rules.expedition.wear_hours = 1;
    let currach = kind(&rules, "currach") as usize;
    rules.vehicles[currach].wear.hours = Some(1);
    rules.vehicles[currach].carried_g = Some(50_000);
    rules.vehicles[currach].carried_ml = Some(200_000);
    let mut state = two_places(&mut rules);
    let cart = add_vehicle(&mut state, &rules, "hand_cart");
    let boat = add_vehicle(&mut state, &rules, "currach");
    let hardwood = good(&rules, "hardwood");
    let hide = good(&rules, "hides");
    let mut plan = the_plan(&rules, 1, 1);
    plan.vehicles = vec![cart, boat];
    plan.people = vec![(u32::try_from(PEASANT).unwrap(), 4)];
    plan.cargo.fill(0);
    plan.wanted.fill(0);
    plan.supplies.fill(0);
    plan.supplies[hardwood] = 1;
    plan.supplies[hide] = 1;
    state.places[0].pops[PEASANT].stock[hardwood] += 1;
    state.places[0].pops[PEASANT].stock[hide] += 1;
    let mut water = road(35_000, (0, 1));
    water.mode = Mode::Water;
    plan.out = vec![road(100, (0, 1)), water.clone()];
    plan.back = vec![water, road(100, (0, 1))];
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    let departed = trip_expedition(&state);
    let land = departed.plan.out[0].hours(departed.pace_pm);
    assert!(land > ratio(0, 1) && land < ratio(1, 1));
    assert_eq!(
        (departed.supplies[hardwood], departed.supplies[hide]),
        (1, 1)
    );

    tick(&rules, &mut state, at(10, 6));
    let aboard = trip_expedition(&state);
    assert_eq!(aboard.leg, 1);
    assert!(aboard.done > ratio(0, 1));
    assert_eq!(
        (aboard.supplies[hardwood], aboard.supplies[hide]),
        (1, 1),
        "neither carrier has moved a whole hour"
    );

    // The part of an hour each has moved is kept, exactly, through a save.
    assert!(
        aboard
            .vehicles
            .iter()
            .any(|vehicle| vehicle.worn_hours > ratio(0, 1) && vehicle.worn_hours < ratio(1, 1))
    );
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    validate_trade_state_at(&rules, &decoded, hours(at(10, 7))).unwrap();
    assert_eq!(decoded.to_bytes().unwrap(), bytes);
    tick(&rules, &mut state, at(10, 7));
    let aboard = trip_expedition(&state);
    assert_eq!(
        (aboard.supplies[hardwood], aboard.supplies[hide]),
        (1, 0),
        "only the boat has now moved at least one hour"
    );
}

#[test]
fn a_path_with_bends_keeps_them_at_their_distances_and_a_disordered_one_is_refused() {
    let mut rules = herd_rules();
    let state = two_places(&mut rules);
    let mut bent = fixed_leg(Mode::Land, 11);
    bent.terms = vec![Term {
        work: ratio(11, 1),
        speed: Speed::Plain(1),
    }];
    bent.fixed = ratio(0, 1);
    // A road that goes ten along and then a hundred up: eleven hours, the corner at the first hour.
    bent.path = vec![[0, 0], [10, 0], [10, 100]];
    bent.along = vec![0, 10, 110];
    assert_eq!(
        bent.position(&ratio(10, 110)),
        Some((ratio(10, 1), ratio(0, 1))),
        "the corner is where it is, not a chord across it"
    );
    assert_eq!(
        bent.position(&ratio(60, 110)),
        Some((ratio(10, 1), ratio(50, 1)))
    );
    let mut bytes = Vec::new();
    bent.encode(&mut bytes).unwrap();
    assert_eq!(Leg::decode(&mut Reader::new(&bytes)).unwrap(), bent);
    for (name, along) in [
        ("out of order", vec![0, 110, 10]),
        ("not from the start", vec![5, 10, 110]),
        ("the wrong number", vec![0, 110]),
    ] {
        let mut plan = the_plan(&rules, 6, 5);
        plan.out = vec![bent.clone()];
        plan.out[0].along = along;
        assert!(
            state
                .clone()
                .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
                .is_err(),
            "{name}"
        );
    }
}

// ---- Review 9 (CK-432): the reviewer's probe ----

#[test]
fn a_transfer_reckons_the_boat_with_supplies_left_after_the_carts_wear() {
    let mut rules = herd_rules();
    rules.expedition.wear_hours = 1;
    let currach = kind(&rules, "currach") as usize;
    rules.vehicles[currach].wear.hours = Some(1);
    rules.vehicles[currach].carried_g = Some(50_000);
    rules.vehicles[currach].carried_ml = Some(200_000);
    let mut state = two_places(&mut rules);
    let cart = add_vehicle(&mut state, &rules, "hand_cart");
    let boat = add_vehicle(&mut state, &rules, "currach");
    let hardwood = good(&rules, "hardwood");
    let mut plan = the_plan(&rules, 1, 1);
    plan.vehicles = vec![cart, boat];
    plan.people = vec![(u32::try_from(PEASANT).unwrap(), 4)];
    plan.cargo.fill(0);
    plan.wanted.fill(0);
    plan.supplies.fill(0);
    plan.supplies[hardwood] = 1;
    state.places[0].pops[PEASANT].stock[hardwood] += 1;

    let fleet = vehicles(&rules, &["hand_cart", "currach"]);
    let make_leg = |mode, time: Hours| {
        let assigned = assign_leg(&rules, &fleet, 4, &plan.cargo, &plan.supplies, mode).unwrap();
        let (pace, _) = pace_of(&rules, &fleet, &assigned, mode, false, false);
        Leg {
            mode,
            terms: vec![Term {
                work: time * ratio(u128::from(pace), 1),
                speed: Speed::Plain(1000),
            }],
            ..fixed_leg(mode, 0)
        }
    };
    // The first movement tick spends a quarter hour on water and three quarters on land.
    // Next tick the cart crosses its one-hour wear threshold, then reaches the water.
    plan.out = vec![
        make_leg(Mode::Water, ratio(1, 4)),
        make_leg(Mode::Land, ratio(5, 4)),
        make_leg(Mode::Water, ratio(10, 1)),
    ];
    plan.back = vec![fixed_leg(Mode::Water, 2)];
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    tick(&rules, &mut state, at(10, 6));
    let trip = trip_expedition(&state);
    assert_eq!(trip.leg, 1);
    assert_eq!(trip.vehicles[0].worn_hours, ratio(3, 4));
    assert_eq!(trip.supplies[hardwood], 1);

    tick(&rules, &mut state, at(10, 7));
    let trip = trip_expedition(&state);
    assert_eq!(trip.leg, 2);
    assert_eq!(trip.vehicles[0].worn_hours, ratio(1, 4));
    assert_eq!(trip.supplies[hardwood], 0);
    let with_actual_load = expedition::assign_after_losses(
        &rules,
        &trip.vehicles,
        trip.people(),
        &trip.plan.cargo,
        &trip.cargo,
        &trip.loaded,
        &trip.supplies,
        Mode::Water,
    )
    .unwrap();
    let (expected, _) = pace_of(
        &rules,
        &trip.vehicles,
        &with_actual_load,
        Mode::Water,
        false,
        false,
    );
    assert_eq!(
        trip.pace_pm, expected,
        "hardwood was spent before the boat began moving"
    );
}

// ---- Review 10 (CK-432): the reviewer's probe ----
#[test]
fn wear_spends_the_quantity_in_vehicle_rules() {
    let mut rules = herd_rules();
    rules.expedition.wear_hours = 1;
    let ox_cart = kind(&rules, "ox_cart") as usize;
    rules.vehicles[ox_cart].wear.units = 2;
    rules.validate("review10 rules").unwrap();

    let mut state = two_places(&mut rules);
    let hardwood = good(&rules, "hardwood");
    let mut plan = the_plan(&rules, 30, 5);
    plan.cargo.fill(0);
    plan.wanted.fill(0);
    plan.supplies.fill(0);
    plan.supplies[hardwood] = 3;
    state.places[0].pops[PEASANT].stock[hardwood] += 3;
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    let departed = trip_expedition(&state);
    assert_eq!(departed.vehicles[0].kind as usize, ox_cart);
    assert_eq!(departed.supplies[hardwood], 3);

    tick(&rules, &mut state, at(10, 6));
    let trip = trip_expedition(&state);
    assert_eq!(trip.vehicles[0].worn_hours, ratio(0, 1));
    assert_eq!(trip.supplies[hardwood], 1);
}

// ---- CK-494 rule 5: a leg timed in machine whole numbers ----

fn leg_of(terms: Vec<Term>, fixed: Hours) -> Leg {
    Leg {
        tide: None,
        mode: Mode::Land,
        terms,
        fixed,
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    }
}

/// A leg whose work and delay are whole millionths is timed in machine whole numbers, and the value is the fraction arithmetic's exactly: for
/// legs of every kind of speed (a plain one and a road's, at every condition) at paces from the least to the fastest.
#[test]
fn legs_of_whole_millionths_are_timed_in_machine_numbers_to_exactly_the_fraction_arithmetics_value()
{
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move |most: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % most
    };
    let paces = [1, 250, 560, 600, 750, 800, 1000, 1300, 2000, 3000];
    let (mut whole_numbers, mut total) = (0_u32, 0_u32);
    for _ in 0..400 {
        let count = usize::try_from(next(5)).unwrap() + 1;
        let terms = (0..count)
            .map(|_| Term {
                work: ratio(u128::from(next(40_000_000_000)), 1_000_000),
                speed: if next(2) == 0 {
                    Speed::Plain(next(3000) + 1)
                } else {
                    Speed::Road {
                        path: next(3000) + 1,
                        road: next(3000) + 1,
                        condition: u16::try_from(next(1001)).unwrap(),
                    }
                },
            })
            .collect();
        let leg = leg_of(terms, ratio(u128::from(next(100_000_000)), 1_000_000));
        for pace in paces {
            total += 1;
            let exact = leg.hours_exact(pace);
            if let Some(held) = leg.hours_whole(pace) {
                whole_numbers += 1;
                assert_eq!(held, exact, "pace {pace}: {leg:?}");
            }
            assert_eq!(leg.hours(pace), exact, "pace {pace}: {leg:?}");
        }
    }
    assert!(
        whole_numbers * 10 >= total * 9,
        "most legs are held in machine numbers: {whole_numbers} of {total}"
    );
}

/// A leg whose values are not whole millionths (one saved before this change, say) is timed as it was.
#[test]
fn a_leg_that_is_not_whole_millionths_is_timed_as_before() {
    let thirds = leg_of(
        vec![Term {
            work: ratio(1, 3),
            speed: Speed::Plain(1500),
        }],
        ratio(1, 7),
    );
    for pace in [250, 1000, 3000] {
        assert_eq!(thirds.hours_whole(pace), None);
        assert_eq!(thirds.hours(pace), thirds.hours_exact(pace));
    }
    // A delay alone, whole millionths: the delay itself.
    let delay = leg_of(Vec::new(), ratio(2_500_000, 1_000_000));
    assert_eq!(delay.hours_whole(1000), Some(ratio(5, 2)));
}

/// Values that each fit the machine's whole numbers can give a fraction that does not: five terms of one millionth each at the plain speeds
/// below (distinct primes near a billion) sum to a fraction whose denominator is over `u128`. The value is the exact one, by the fallback.
#[test]
fn a_leg_whose_hours_do_not_fit_machine_numbers_gives_the_exact_value_by_the_fallback() {
    let speeds = [
        1_000_000_007_u64,
        1_000_000_009,
        998_244_353,
        1_000_000_033,
        1_000_000_087,
    ];
    let terms: Vec<Term> = speeds
        .iter()
        .map(|speed| Term {
            work: ratio(1, 1_000_000),
            speed: Speed::Plain(*speed),
        })
        .collect();
    let leg = leg_of(terms, ratio(0, 1));
    assert_eq!(leg.hours_whole(1000), None, "the sum cannot be held");
    let expected = speeds.iter().fold(ratio(0, 1), |sum, speed| {
        sum + ratio(1, 1_000_000 * u128::from(*speed))
    });
    assert_eq!(leg.hours(1000), expected);
    assert_eq!(leg.hours(1000), leg.hours_exact(1000));
}

/// CK-494 rule 5, the sums a plan makes: every leg of a way is held by machine whole numbers and the way's total is not (five legs of one
/// millionth each at plain speeds that are distinct primes near a billion: each leg's hours have a denominator near 10^15, and their sum a
/// denominator over `u128`). The way's hours, and a plan's running total over its legs, are the exact value by the fallback.
#[test]
fn a_way_whose_legs_each_fit_machine_numbers_and_whose_total_does_not_is_summed_exactly() {
    let speeds = [
        1_000_000_007_u64,
        1_000_000_009,
        998_244_353,
        1_000_000_033,
        1_000_000_087,
    ];
    let legs: Vec<Leg> = speeds
        .iter()
        .map(|speed| {
            leg_of(
                vec![Term {
                    work: ratio(1, 1_000_000),
                    speed: Speed::Plain(*speed),
                }],
                ratio(0, 1),
            )
        })
        .collect();
    for leg in &legs {
        assert!(leg.hours_whole(1000).is_some(), "each leg is held");
    }
    let expected = speeds.iter().fold(ratio(0, 1), |sum, speed| {
        sum + ratio(1, 1_000_000 * u128::from(*speed))
    });
    let way = Journey {
        legs: legs.clone(),
        arrival: [0, 0],
    };
    assert_eq!(way.hours(Paces::uniform(1000)), expected);
    let mut total = expedition::HoursTotal::new();
    for leg in &legs {
        total.add(leg, 1000);
    }
    assert_eq!(total.total(), expected);
    // Fewer legs, held throughout, are the same value by machine numbers.
    let mut held = expedition::HoursTotal::new();
    for leg in &legs[..2] {
        held.add(leg, 1000);
    }
    assert_eq!(
        held.total(),
        legs[..2]
            .iter()
            .fold(ratio(0, 1), |sum, leg| sum + leg.hours_exact(1000))
    );
}

#[test]
fn ck480_waiting_and_away_daily_reference() {
    let mut rules = herd_rules();
    let oats = good(&rules, "oats");
    rules.goods[oats].kcal = 1_000;
    rules.food_energy.basal_pm = 1_000;
    rules.food_energy.basal[1][0] = [0, 2_000];
    rules.food_energy.basal[1][1] = [0, 3_000];
    rules.food_energy.expedition_met = 1;
    let mut state = two_places(&mut rules);
    let pop = &mut state.places[0].pops[PEASANT];
    pop.workers = 2;
    pop.dependents = 0;
    pop.cells = population::Population::default();
    pop.cells.men.adults = 1;
    pop.cells.women.adults = 1;
    pop.stock[oats] = 0;
    pop.disease_state = disease::DiseaseStates::default();
    fixtures::seed_planning_cells(&mut state);
    let mut waiting = the_plan(&rules, 100, 100);
    waiting.people = vec![(u32::try_from(PEASANT).unwrap(), 1)];
    waiting.cargo.fill(0);
    waiting.wanted.fill(0);
    waiting.supplies.fill(0);
    waiting.supplies[oats] = 6;
    waiting.planning_food =
        food_expedition::planning_roster(&rules, &state.places[0], &waiting.people).unwrap();
    waiting.planned_food_kcal =
        u128::from(waiting.planning_food.burn(&rules.food_energy).unwrap()) * 3;
    let mut away = waiting.clone();
    away.vehicles = vec![add_vehicle(&mut state, &rules, "ox_cart")];
    away.supplies.fill(0);
    let made = hours(at(10, 5));
    state
        .order_trade(&rules, 0, PEASANT, waiting, made)
        .unwrap();
    state.order_trade(&rules, 0, PEASANT, away, made).unwrap();
    trade::start_ready(&rules, &mut state.places[0], &mut state.trade, made, true).unwrap();
    state.places[0].pops[PEASANT].stock[oats] = 2;
    let prices = state.places[0].prices_milli.clone();
    trade::take_waiting(&rules, &mut state.places[0], &prices).unwrap();
    assert_eq!(state.places[0].trade.jobs[0].stock[oats], 2);
    state.places[0].pops[PEASANT].stock[oats] = 2;
    assert_eq!(state.places[0].trade.expeditions.len(), 1);
    let pop = &state.places[0].pops[PEASANT];
    let home = state.places[0]
        .trade
        .anonymous_at_home(PEASANT, &pop.cells, &population::Population::default())
        .unwrap();
    assert_eq!(
        home.workers(),
        1,
        "the other worker is away and cannot eat at home"
    );
    let hash = |text: &str| {
        text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
    };
    for threads in [1, 8] {
        let mut candidate = state.clone();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let ledger =
            pool.install(|| run_daily_economy(&rules, &mut candidate, at(10, 12)).unwrap());
        assert_eq!(
            candidate.places[0].trade.jobs[0].stock[oats], 4,
            "the waiting job took two more units"
        );
        assert_eq!(candidate.places[0].trade.expeditions.len(), 1);
        // CK-474 adds return estimates and receipts; CK-499 adds condition and ruin accounting.
        // CK-518 r27 §§4.1–4.2 change the fresh-food prices and add two goods.
        // CK-538: the food system in whole numbers on one body a pop changes the state's last digits.
        // CK-696: the fixture's households, settled at their wishes, hold and order table salt.
        // CK-680 adds two saved fields for digging.
        // CK-724 adds a good, tallow, to every list kept by good.
        // CK-802 adds two more, bone and sheepskins.
        // CK-809 gives farms and three other kinds one more method, boiled bones.
        // CK-812 adds three, flax, woollen cloth and leather.
        // CK-741 adds a boat's wear to each level's record and to the ledger. Nothing else moves.
        // CK-793: the homes eat more of the fish, which spoils, and so much less honey. Nothing else moves.
        // CK-786 keeps each month's first day apart in the two food records and gives a place its hour, here that of supper. The food
        // figure is now over the 387 days to the end of next March instead of 365; what anybody ate is the same.
        // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
        // CK-797: what the plates lack is made up with fish, which has nutrients, before honey. The homes eat as many calories.
        // CK-792 adds the evening's keeping row to the ledger. CK-793 adds the row of the helpings, and the fish and honey.
        // CK-797 has more of the one and less of the other.
        // CK-778 adds `local_tools` to each building's state. Nothing else moves.
        // CK-820 adds a good, soap.
        // CK-877 adds three, oatmeal, barley flour and husks.
        // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
        // CK-886 adds `conditions` to each trip and job, empty here. Nothing else moves.
        // CK-886 adds `herd_starved` and `held_starved` to the ledger. Nothing else moves.
        // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
        // CK-887 adds a good, hay, `open_feed` to each home and `feed_opened` to the ledger, all empty. Nothing else moves.
        // CK-882 replaces the one `materials` of a vehicle by its `parts` and `gift`, and adds its `animals`, `fleece` and `conditions`.
        // Nothing else moves.
        assert_eq!(hash(&format!("{candidate:?}")), 2_275_077_259_313_492_488);
        // CK-882 adds `taken_apart` to the ledger, here nothing. Nothing else moves.
        assert_eq!(hash(&format!("{ledger:?}")), 14_298_064_871_012_552_268);
    }
}

/// CK-538 rules 11 and 21 through the live caller: the party's weight is averaged in over the people at home, not the
/// people away, with a save and a load while it is away, and the party's carry is added once.
#[test]
fn a_returning_party_is_averaged_over_the_people_at_home_and_adds_its_carry_once() {
    for (adults, nobody_home) in [(6_u64, false), (2, true)] {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        let pop = &mut state.places[0].pops[PEASANT];
        pop.workers = adults;
        pop.dependents = 0;
        pop.cells = population::Population::default();
        pop.cells.men.adults = adults;
        pop.disease_state = disease::DiseaseStates::default();
        fixtures::seed_planning_cells(&mut state);
        let made = hours(at(10, 5));
        state
            .order_trade(&rules, 0, PEASANT, first_noon_plan(&rules, 6, 5), made)
            .unwrap();
        tick(&rules, &mut state, at(10, 5));
        assert_eq!(trip_expedition(&state).food.cells.len(), 1);
        assert_eq!(trip_expedition(&state).food.cells[0].men, 2);
        // The home man is lighter than the party, and each carries something different.
        let normal = body::normal_g(
            &rules,
            &state.places[0].pops[PEASANT].genetics,
            &state.places[0].pops[PEASANT].cell_weights,
            4,
        )
        .unwrap();
        let pop = &mut state.places[0].pops[PEASANT];
        pop.cell_weights.grams = normal * 8 / 10;
        pop.cell_weights.carry_kcal = -600;
        pop.consumption.nutrients.units[0] = 400_000;
        let party = &mut state.places[0].trade.expeditions[0].food.cells[0];
        party.grams = party.men_normal_g * 12 / 10;
        party.carry_kcal = -100;
        // A save and a load while the party is away.
        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        let mut state = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
        let mut last = None;
        let mut home_before = None;
        for hour in 6..=16 {
            if let Some(trip) = state.places[0].trade.expeditions.first() {
                last = Some(trip.food.cells[0].clone());
                home_before = Some(state.places[0].pops[PEASANT].cell_weights.clone());
            }
            tick(&rules, &mut state, at(10, hour));
        }
        assert!(state.places[0].trade.expeditions.is_empty());
        let (party, before) = (last.unwrap(), home_before.unwrap());
        let pop = &state.places[0].pops[PEASANT];
        // The pop's store, fallen to 400,000 while the party was away, is not touched by its return.
        assert_eq!(pop.consumption.nutrients.units[0], 400_000);
        // The party's carry is added once.
        assert_eq!(
            pop.cell_weights.carry_kcal,
            before.carry_kcal + party.carry_kcal
        );
        let at_home = if nobody_home { 0 } else { adults - 2 };
        let expected = body::joined_grams(
            normal,
            (at_home, before.grams, normal),
            (2, party.grams, party.men_normal_g),
        )
        .unwrap();
        assert_eq!(
            pop.cell_weights.grams, expected,
            "{adults} adults, {at_home} at home"
        );
    }
}

#[test]
fn saved_ratio_accepts_the_canonical_parts_and_refuses_an_unreduced_encoding() {
    let mut canonical = Vec::new();
    vec![1_u8].encode(&mut canonical).unwrap();
    vec![2_u8].encode(&mut canonical).unwrap();

    let half = ratio(2, 4);
    let mut encoded = Vec::new();
    expedition::encode_ratio(&half, &mut encoded).unwrap();
    assert_eq!(encoded, canonical);
    assert_eq!(
        expedition::decode_ratio(&mut Reader::new(&canonical)).unwrap(),
        half
    );

    let mut unreduced = Vec::new();
    vec![2_u8].encode(&mut unreduced).unwrap();
    vec![4_u8].encode(&mut unreduced).unwrap();
    assert!(matches!(
        expedition::decode_ratio(&mut Reader::new(&unreduced)),
        Err(CanonicalError::BadTag {
            ty: "ratio",
            tag: 2
        })
    ));
}

// ---- CK-741: each kind's own interval ----

#[test]
fn a_kind_of_vehicle_wears_by_its_own_hours() {
    for (id, good_id, interval) in [
        ("currach", "hides", 2_880),
        ("simple_barge", "hardwood", 720),
    ] {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        let boat = add_vehicle(&mut state, &rules, id);
        let worn = good(&rules, good_id);
        let mut plan = the_plan(&rules, 1, 1);
        plan.vehicles = vec![boat];
        plan.people = vec![(u32::try_from(PEASANT).unwrap(), 4)];
        plan.cargo.fill(0);
        plan.wanted.fill(0);
        plan.supplies.fill(0);
        plan.supplies[worn] = 2;
        state.places[0].pops[PEASANT].stock[worn] += 2;
        plan.out = vec![fixed_leg(Mode::Water, 60)];
        plan.back = vec![fixed_leg(Mode::Water, 60)];
        state
            .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
            .unwrap();
        tick(&rules, &mut state, at(10, 5));
        let hours_worn = |state: &mut EconomyState, worn_hours: u128| {
            state.places[0].trade.expeditions[0].vehicles[0].worn_hours = ratio(worn_hours, 1);
        };
        let load = |state: &EconomyState, hour| {
            let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
            validate_trade_state_at(&rules, &loaded, hours(at(10, hour))).map(|()| loaded)
        };
        if id == "currach" {
            hours_worn(&mut state, 1_000);
            state = load(&state, 6).unwrap();
            tick(&rules, &mut state, at(10, 6));
            let trip = trip_expedition(&state);
            assert_eq!(trip.vehicles[0].worn_hours, ratio(1_001, 1));
            assert_eq!(trip.supplies[worn], 2);
        } else {
            tick(&rules, &mut state, at(10, 6));
        }
        hours_worn(&mut state, interval);
        assert!(load(&state, 7).is_err());
        hours_worn(&mut state, interval - 1);
        state = load(&state, 7).unwrap();
        for (hour, left_over) in [(7, 0), (8, 1)] {
            tick(&rules, &mut state, at(10, hour));
            let trip = trip_expedition(&state);
            assert_eq!(trip.vehicles[0].worn_hours, ratio(left_over, 1));
            assert_eq!(trip.supplies[worn], 1);
        }
    }

    let mut rules = herd_rules();
    let currach = kind(&rules, "currach") as usize;
    assert_eq!(rules.vehicles[currach].wear.hours, Some(2_880));
    rules.vehicles[currach].wear.hours = Some(0);
    assert!(rules.validate("no hours").is_err());
}
