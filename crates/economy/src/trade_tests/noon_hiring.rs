//! Priority for noon payments, freed hands, and household and job receipts.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Compare both orderings in one complete fixture."
)]
fn noon_contract_payment_precedes_waiting_build_wages() {
    let (mut rules, mut state) = competing_hands(2);
    for building in &mut rules.buildings {
        building.market_capacity_ml_per_unit = 0;
    }
    state.places[0]
        .trade
        .jobs
        .retain(|job| job.pop as usize == CLERGY);
    for (index, pop) in state.places[0].pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
    }
    let oats = good(&rules, "oats");
    state.places[0].pops[CLERGY].stock.fill(0);
    state.places[0].pops[CLERGY].stock[oats] = 10;
    let mut creditor = place(&rules, 1);
    creditor.id = "creditor".into();
    creditor.pops[0].id = 99;
    creditor.pops[0].stock.fill(0);
    state.places.push(creditor);
    let farm = state.places[0]
        .buildings
        .iter()
        .position(|building| building.kind == "farm")
        .unwrap();
    let mut prices = state.clone();
    update_daily_prices_at(&rules, &mut prices, hours(at(2, 12)), &BTreeMap::new()).unwrap();
    let wage_offer = prices.places[0].prices_milli[oats] * 270;
    state.places[0].buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), wage_offer);
    let receipt_before = state.places[1].pops[0]
        .consumption
        .food_history
        .expected_kcal();
    let mut baseline = state.clone();
    run_noon_economy(&rules, &mut baseline, at(2, 12)).unwrap();
    assert!(
        baseline.places[0].trade.jobs[0].hands.is_some(),
        "without a due payment the wage starts the build: oats {}, price {}, wage {}, job {:?}",
        baseline.places[0].pops[CLERGY].stock[oats],
        baseline.places[0].prices_milli[oats],
        trade::pop_wage(&rules, &baseline.places[0], PEASANT),
        baseline.places[0].trade.jobs[0]
    );
    assert_eq!(
        baseline.places[0].trade.jobs[0]
            .hands
            .as_ref()
            .unwrap()
            .paid,
        vec![(u32::try_from(oats).unwrap(), 10)],
        "hands {:?}, source wage {}, oats price {}",
        baseline.places[0].trade.jobs[0].hands,
        trade::pop_wage(&rules, &state.places[0], PEASANT),
        baseline.places[0].prices_milli[oats]
    );
    let payer = state.places[0].pops[CLERGY].id;
    let receiver = state.places[1].pops[0].id;
    state
        .contracts
        .credit
        .insert(payer, contracts::Credit::new(500).unwrap());
    state
        .contracts
        .credit
        .insert(receiver, contracts::Credit::new(500).unwrap());
    let resource = contracts::Resource::Good(u32::try_from(oats).unwrap());
    state
        .contracts
        .insert(contracts::Contract {
            kind: "loan".into(),
            parties: [payer, receiver],
            start: 0,
            number: 0,
            schedule: contracts::Schedule::new(at(1, 12), contracts::Period::Days(1), Some(2))
                .unwrap(),
            directions: vec![contracts::Direction {
                given_value: 0,
                value_ahead: 0,
                payer: 0,
                initial: contracts::OrderedBundle::default(),
                final_payment: contracts::OrderedBundle::default(),
                term: BTreeMap::from([(
                    resource,
                    contracts::TermItem {
                        base_millionths: 10_000_000,
                        arrears: 0,
                        carry: contracts::TermCarry::default(),
                    },
                )])
                .into(),
                principal: contracts::OrderedBundle::default(),
                rate_pm: 1000,
                term_due_once: false,
            }],
        })
        .unwrap();
    let mut reversed = state.clone();
    reversed.places[0].prices_milli[oats] = baseline.places[0].prices_milli[oats];
    run_trade_hour(&rules, &mut reversed, at(2, 11)).unwrap();
    run_noon_economy(&rules, &mut reversed, at(2, 12)).unwrap();
    assert_eq!(
        reversed.contracts.records[&1].directions[0].term[&resource].arrears,
        10
    );
    run_noon_economy(&rules, &mut state, at(2, 12)).unwrap();
    assert!(
        state.places[0].trade.jobs[0].hands.is_none(),
        "the contract takes the wage goods first: hands={:?}, payer={:?}, receiver={:?}, contract={:?}",
        state.places[0].trade.jobs[0].hands,
        state.places[0].pops[CLERGY].stock,
        state.places[0].pops[THIRD].stock,
        state.contracts.records[&1].directions[0]
    );
    assert_eq!(
        state.contracts.records[&1].directions[0].term[&resource].arrears,
        0
    );
    assert_eq!(
        state.places[1].pops[0]
            .consumption
            .food_history
            .expected_kcal(),
        receipt_before + 10 * u128::from(rules.goods[oats].kcal)
    );
}

#[test]
fn two_jobs_compete_for_the_hand_a_build_frees_at_noon_and_the_lower_number_starts() {
    let (rules, mut state) = competing_hands(1);
    // 08:00: the peasants' own build starts with the one hand at home; the other two jobs are ready and have none to hire.
    run_trade_hour(&rules, &mut state, at(1, 8)).unwrap();
    let place = &state.places[0];
    assert!(place.trade.jobs[0].hands.is_some());
    assert!(place.trade.jobs[1].hands.is_none() && place.trade.jobs[2].hands.is_none());
    // 12:00, the daily step first: the build is not done in the daily phase, so the hand is still held and nobody starts; the noon
    // counts a day away for it.
    run_noon_economy(&rules, &mut state, at(1, 12)).unwrap();
    let place = &state.places[0];
    assert_eq!(place.trade.jobs.len(), 3);
    assert!(place.trade.jobs[1].hands.is_none() && place.trade.jobs[2].hands.is_none());
    assert_eq!(place.trade.days_away.values().sum::<u64>(), 1);
    // Then the hourly phase: the build completes, and of the two ready jobs the lower number starts, paying its wage; the other keeps
    // gathering. A hand the build released was counted at this noon already; the start counts only hands beyond those (11c.1).
    // What the hired pop lacks most of, reckoned as the hourly phase begins: the biggest deficit against its target, the goods' order
    // between equals; the wage is paid in it.
    let lacks_most = {
        let place = &state.places[0];
        (0..rules.goods.len())
            .filter(|good| rules.goods[*good].tags.iter().all(|tag| tag != "herd"))
            .map(|good| {
                // CK-518 r27 §5.1 caps the live perishable target used by wages.
                let target = live_pop_target_units(&rules, place, PEASANT, good).unwrap();
                let held = pop_market_holding(place, PEASANT, good).unwrap();
                (target.saturating_sub(held), good)
            })
            .max_by(|(a, left), (b, right)| a.cmp(b).then(right.cmp(left)))
            .unwrap()
            .1
    };
    run_trade_hour(&rules, &mut state, at(1, 12)).unwrap();
    let place = &state.places[0];
    assert_eq!(place.trade.vehicles.len(), 1);
    assert_eq!(place.trade.jobs.len(), 2);
    let (winner, loser) = (&place.trade.jobs[0], &place.trade.jobs[1]);
    assert_eq!((winner.number, loser.number), (2, 3));
    let hands = winner.hands.clone().unwrap();
    assert_eq!(
        hands.pop as usize, PEASANT,
        "the peasants' hand is the one hired"
    );
    assert_eq!(hands.paid.len(), 1, "its wage, paid in goods");
    assert_eq!(hands.paid[0].1, 1, "the fewest whole units worth it");
    assert_eq!(
        hands.paid[0].0 as usize, lacks_most,
        "of the good the hired pop lacked most of when the job started"
    );
    assert!(loser.hands.is_none(), "the other is still gathering");
    assert_eq!(
        place.trade.days_away.values().sum::<u64>(),
        1,
        "the one hand freed and hired again that noon is away one day, not two"
    );
}

/// A buyer whose job lacks four hides, with a store that takes three of them, and a seller of four hides for oats at equal prices:
/// `starter` is the pop that has the day's capacity and so starts the swap.
fn hides_for_a_job(starter: usize) -> (Rules, EconomyState) {
    let mut rules = herd_rules();
    let hides = good(&rules, "hides");
    rules.goods[hides].pop_limit_milli = 1000;
    rules.validate("fixture").unwrap();
    let mut place = place(&rules, 3);
    // Three people each: a store of three hides at most, and room for little else.
    for pop in &mut place.pops {
        pop.workers = 3;
        pop.dependents = 0;
        pop.cells = population::Population::opening(3, 0, false);
    }
    set_price(&rules, &mut place, "hides", 1);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats", "hides", "hardwood"]);
    for pop in &mut place.pops {
        pop.stock[hides] = 0;
    }
    place.pops[THIRD].culture = "ulaid".to_owned();
    // The buyer (THIRD) has wood for the job and oats to spare; the seller (CLERGY) has four hides and wants oats.
    place.pops[THIRD].stock[wood(&rules)] = 4;
    spare(&rules, &mut place, THIRD, "oats", 100);
    want(&rules, &mut place, CLERGY, "oats", 4);
    place.pops[CLERGY].stock[hides] = 4;
    capacity(&mut rules, &mut place, starter, 100_000_000);
    let mut state = state_of(place);
    state.order_build(&rules, 0, THIRD, "currach", 0).unwrap();
    (rules, state)
}

#[test]
fn funded_household_oats_are_received_before_a_waiting_jobs_oats() {
    let mut rules = herd_rules();
    let honey = good(&rules, "honey");
    let oats = good(&rules, "oats");
    rules.goods[honey].base_price = rules.goods[oats].base_price;
    let mut place = place(&rules, 2);
    settle_the_rest(&rules, &mut place, &[]);
    // Four oats of household need are funded, but the job's four oats are not.
    let payment = (4 * rules.goods[oats].base_price).div_ceil(rules.goods[honey].base_price);
    assert!(payment * rules.goods[honey].base_price < 8 * rules.goods[oats].base_price);
    want(&rules, &mut place, PEASANT, "oats", 4);
    spare(&rules, &mut place, PEASANT, "honey", payment);
    spare(&rules, &mut place, CLERGY, "oats", 4);
    want(&rules, &mut place, CLERGY, "honey", payment);
    capacity(&mut rules, &mut place, PEASANT, 100_000_000);
    let mut needs = vec![0; rules.goods.len()];
    needs[oats] = 4;
    place.trade.jobs.push(Job {
        number: 1,
        pop: u32::try_from(PEASANT).unwrap(),
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: needs,
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        conditions: herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    });
    let target = swap_tests::target(&rules, &place, PEASANT, "oats");
    let mut state = state_of(place);
    swap::run_daily_swaps(&rules, &mut state).unwrap();
    assert_eq!(state.places[0].pops[PEASANT].stock[oats], target);
    assert_eq!(state.places[0].trade.jobs[0].stock[oats], 0);
}

#[test]
fn a_full_household_is_skipped_for_the_funded_part_of_a_job() {
    let mut rules = herd_rules();
    // The capacity-only farm has no competing structural material purchase.
    for cost in rules.building_costs.get_mut("farm").unwrap().values_mut() {
        *cost = BuildingCost {
            work_days: 1,
            ..BuildingCost::default()
        };
    }
    let oats = good(&rules, "oats");
    let honey = good(&rules, "honey");
    rules.goods[honey].base_price = rules.goods[oats].base_price;
    let mut place = place(&rules, 2);
    settle_the_rest(&rules, &mut place, &[]);
    want(&rules, &mut place, PEASANT, "oats", 4);
    spare(&rules, &mut place, PEASANT, "honey", 6);
    spare(&rules, &mut place, CLERGY, "oats", 4);
    want(&rules, &mut place, CLERGY, "honey", 4);
    let held = place.pops[PEASANT].stock[oats];
    rules.goods[oats].pop_limit_milli = held;
    capacity(&mut rules, &mut place, PEASANT, 100_000_000);
    place.buildings[0]
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 1000);
    let mut needs = vec![0; rules.goods.len()];
    needs[oats] = 4;
    place.trade.jobs.push(Job {
        number: 1,
        pop: u32::try_from(PEASANT).unwrap(),
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: needs,
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        conditions: herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    });
    let mut state = state_of(place);
    swap::run_daily_swaps(&rules, &mut state).unwrap();
    assert_eq!(state.places[0].pops[PEASANT].stock[oats], held);
    assert_eq!(state.places[0].trade.jobs[0].stock[oats], 2);
}

#[test]
fn a_jobs_swap_receipt_is_not_capped_by_its_traders_store_whichever_pop_starts_the_swap() {
    for starter in [THIRD, CLERGY] {
        let (rules, mut state) = hides_for_a_job(starter);
        let hides = good(&rules, "hides");
        state.places[0].prices_milli[hides] = 2_200; // one oat is a fair payment for one hide
        assert_eq!(state.places[0].trade.jobs[0].lack(hides), 4);
        swap::run_daily_swaps(&rules, &mut state).unwrap();
        let place = &state.places[0];
        assert_eq!(
            place.trade.jobs[0].stock[hides], 4,
            "all four hides reached the job when pop {starter} started"
        );
        assert_eq!(
            place.pops[THIRD].stock[hides], 0,
            "none went through the store"
        );
        assert_eq!(place.pops[CLERGY].stock[hides], 0);
    }
}
