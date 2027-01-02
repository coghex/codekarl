//! The herds that a household keeps for its standing, beside what markets and estates do with them.

use ck_economy::fractions::{Fraction, Fraction as F};
use ck_economy::internal::trade::trade_data;
use ck_economy::status::Snapshot;
use ck_economy::{EconomyState, Vehicle};
use ck_economy_consumption::fixtures::target;
use ck_economy_consumption::internal::market::building_market_sells_with_status;
use ck_economy_contracts::contracts::{
    PlaceEstateLocks, release_settled_estates, settle_held_contracts,
};
use ck_economy_herds_upkeep::herd_condition::{Condition, FULL};
use ck_economy_herds_upkeep::internal::contracts::status::herd_plan;
use ck_economy_herds_upkeep::internal::market_tests::status::sample;
use ck_economy_herds_upkeep::internal::status::sample_place;
use ck_economy_herds_upkeep::status::{Profile, ProfileComponent};
use ck_economy_market::fixtures::herd_swaps::{cattle_case, exchange};
use ck_economy_trade::{TradeOrders, run_trade_hour};
use ck_economy_world::fixtures::expeditions::{at, hours, kind, state_of, wood};
use ck_economy_world::fixtures::{
    CLERGY, PEASANT, THIRD, cattle_farm, flatten_pasture, good, head, held_job, herd_rules, place,
    prepare_test_people, world,
};
use ck_sim::GameTime;
use std::collections::BTreeMap;

const CATTLE: usize = 0;

fn in_harness_it_counts(points: u32) {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    let farm = cattle_farm(&rules, &mut place, 5, &[(THIRD, 1)]);
    let condition = Condition {
        points,
        ..Default::default()
    };
    let conditions = &mut place.buildings[farm].recipe_state.conditions;
    conditions.set(CATTLE, condition);
    place.pops[THIRD].kind = "noble".into();
    place.pops[THIRD].culture = "ulaid".into();
    place.pops[THIRD].stock[wood(&rules)] = 4;
    prepare_test_people(&mut place);
    let mut state = state_of(place);
    let held = |state: &EconomyState| {
        let mut place = state.places[0].clone();
        sample_place(&rules, &mut place, &state.contracts).unwrap();
        let status = place.pops[THIRD].consumption.status.take().unwrap();
        let cattle = status.components.iter().find(|part| part.kind == "cattle");
        cattle.unwrap().held.clone()
    };
    let five = Fraction::integer(5);
    assert_eq!(held(&state), five);
    let made = hours(at(2, 0));
    state
        .order_build(&rules, 0, THIRD, "ox_cart", made)
        .unwrap();
    assert_eq!(head(&state.places[0], farm), 4);
    assert_eq!(held(&state), five, "the order holds it");
    // Given up, the order lets it go back to the herd.
    let mut given_up = state.clone();
    given_up.places[0].trade.jobs[0].need_goods[wood(&rules)] = 5;
    let late = GameTime::from_hours(made + rules.job_giveup_hours);
    run_trade_hour(&rules, &mut given_up, late.date().unwrap()).unwrap();
    assert!(given_up.places[0].trade.jobs.is_empty());
    assert_eq!(head(&given_up.places[0], farm), 5);
    assert_eq!(held(&given_up), five, "back in the herd it counts once");
    let conditions = &given_up.places[0].buildings[farm].recipe_state.conditions;
    assert_eq!(conditions.points(CATTLE), points, "as it left");
    // Built, and away on a trip.
    for hour in made..=made + 72 {
        run_trade_hour(
            &rules,
            &mut state,
            GameTime::from_hours(hour).date().unwrap(),
        )
        .unwrap();
    }
    assert_eq!(state.places[0].trade.vehicles.len(), 1);
    assert_eq!(held(&state), five, "the cart was built with it");
    state.places[0].trade.vehicles[0].free = false;
    assert_eq!(held(&state), five, "the cart is away");
    // A cart that was given counts as well (CK-882), a dead ox no more, and one on offer until somebody takes it.
    let given = Vehicle::given(&rules, (2, kind(&rules, "ox_cart") as usize, THIRD), |_| {
        true
    });
    state.places[0].trade.vehicles.push(given.unwrap());
    let heads_held = Fraction::integer;
    assert_eq!(held(&state), heads_held(6));
    state.places[0].trade.vehicles[1].animals[CATTLE] = 0;
    assert_eq!(held(&state), five);
    let mut offer = held_job(&rules, 9, u32::try_from(THIRD).unwrap(), 2);
    offer.given_up = Some(made);
    state.places[0].trade.jobs.push(offer);
    assert_eq!(held(&state), heads_held(7));
    let in_harness = trade_data::in_harness(&state.places[0], CATTLE)[THIRD];
    assert_eq!(in_harness, 1, "an offer gives no right to take more");
}

#[test]
fn estate_settlement_rebuilds_the_reserve_after_full_or_partial_collection() {
    use ck_economy_contracts::contracts::{
        Contract, ContractBook, Direction, OrderedBundle, Period, Resource, Schedule,
    };
    let mut rules = herd_rules();
    flatten_pasture(&mut rules);
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].head_per_herder = 25;
    let farm_kind = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    rules.buildings[farm_kind]
        .herds
        .get_mut("cattle")
        .unwrap()
        .maximum = 25;
    let mut source = place(&rules, 2);
    source.id = "estate".into();
    source.pops[0].id = 1;
    source.pops[1].id = 2;
    let farm = cattle_farm(&rules, &mut source, 22, &[(0, 1), (1, 1)]);
    source.pops[0].consumption.status = Some(Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "ulaid".into(),
        components: Vec::new(),
        targets: [Some(F::integer(10)), None],
    });
    let mut book = ContractBook::default();
    book.capture_estate(&source, 1).unwrap();
    source.pops[1].workers = 0;
    source.pops[1].dependents = 0;
    source.buildings[farm].herds[cattle] = 20; // two live morning commitments
    let mut destination = place(&rules, 1);
    destination.id = "creditor".into();
    destination.pops[0].id = 3;
    let creditor = cattle_farm(&rules, &mut destination, 0, &[(0, 1)]);
    let world = world(vec![source, destination]);
    for paid in [11, 4] {
        let mut state = world.clone();
        let mut held = book.clone();
        let due = Resource::Herd(u32::try_from(cattle).unwrap());
        held.insert(Contract {
            kind: "loan".into(),
            parties: [2, 3],
            start: 0,
            number: 0,
            schedule: Schedule::new(
                ck_sim::Date {
                    year: 768,
                    month: 1,
                    day: 1,
                    hour: 0,
                },
                Period::Monthly,
                Some(12),
            )
            .unwrap(),
            directions: vec![Direction {
                given_value: 0,
                value_ahead: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                term: OrderedBundle::default(),
                final_payment: BTreeMap::from([(due, paid)]).into(),
                principal: OrderedBundle::default(),
                rate_pm: 0,
                term_due_once: false,
            }],
        })
        .unwrap();
        settle_held_contracts(&rules, &mut state, &mut held, 0).unwrap();
        release_settled_estates(&rules, &mut state, &mut held).unwrap();
        assert_eq!(state.places[0].buildings[farm].herds[cattle], 20 - paid);
        assert_eq!(state.places[1].buildings[creditor].herds[cattle], paid);
        let plan = herd_plan(&rules, &state.places[0], &held, None).unwrap();
        assert_eq!(plan.reserve[farm][cattle], if paid == 11 { 9 } else { 10 });
        let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
        let locks = PlaceEstateLocks::default();
        let supply = locks.supply_view(&state.places[0], &rules).unwrap();
        let cattle_good = rules.goods.iter().position(|g| g.id == "cattle").unwrap();
        let sells =
            building_market_sells_with_status(&rules, &state.places[0], &supply, &prices, &locks)
                .unwrap();
        assert_eq!(sells[farm][cattle_good], 0);
    }
}

#[test]
fn midmonth_herd_purchase_keeps_the_saved_status_sample_through_reload() {
    use ck_sim::Canonical;
    let (rules, mut place, seller) = cattle_case(10, &[(PEASANT, 2), (CLERGY, 1)]);
    let buyer = cattle_farm(&rules, &mut place, 4, &[(THIRD, 1)]);
    place.pops[CLERGY].stock[good(&rules, "oats")] = target(&rules, &place, CLERGY, "oats");
    let profile = Profile {
        components: [
            ("cattle", 400),
            ("horses", 300),
            ("land", 200),
            ("luxuries", 100),
        ]
        .into_iter()
        .map(|(kind, share)| ProfileComponent {
            kind: kind.into(),
            share,
        })
        .collect(),
        full: BTreeMap::from([(
            "noble".into(),
            BTreeMap::from([
                ("cattle".into(), [10, 1]),
                ("horses".into(), [0, 1]),
                ("land".into(), [0, 1]),
            ]),
        )]),
        sources: Vec::new(),
    };
    let holdings = BTreeMap::from([("cattle".into(), Fraction::integer(4))]);
    let snapshot = sample(&profile, "noble", "ulaid", 1, 900, &holdings, 500)
        .unwrap()
        .unwrap();
    assert_eq!(snapshot.status_pm, 710);
    place.pops[THIRD].consumption.status = Some(snapshot.clone());
    place.pops[THIRD].consumption.status_pm = snapshot.status_pm;
    exchange(&rules, &mut place);
    assert_eq!(head(&place, seller), 8);
    assert_eq!(head(&place, buyer), 6);
    assert_eq!(place.pops[THIRD].consumption.status, Some(snapshot.clone()));
    let state = world(vec![place]);
    let restored = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(restored.places[0].buildings[buyer].herds[0], 6);
    assert_eq!(
        restored.places[0].pops[THIRD].consumption.status,
        Some(snapshot)
    );
}

#[test]
fn an_ox_in_harness_counts_for_its_household_s_standing_as_it_did_in_the_herd() {
    // Standing goes by heads, whatever they would fetch (CK-881).
    for points in [FULL, 500_000] {
        in_harness_it_counts(points);
    }
}
