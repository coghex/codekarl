//! A household's own animal for its own vehicle (CK-731 B). The fixture's farm keeps cattle and an ox cart takes one.

use super::*;
use ck_economy_consumption::fixtures::spare;

const CATTLE: usize = 0;

fn heads(place: &PlaceState, farm: usize) -> u64 {
    place.buildings[farm].herds[CATTLE]
}

/// The standing of a noble of Ulster that wants more cattle than any case here holds.
fn wants_cattle() -> status::Snapshot {
    status::Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "ulaid".into(),
        components: Vec::new(),
        targets: [Some(fractions::Fraction::integer(100)), None],
    }
}

/// What a household would take of `lack` cattle, for a vehicle or not, from the place as it is.
fn drawn(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    lack: u64,
    locks: &contracts::PlaceEstateLocks,
    for_vehicle: bool,
) -> u64 {
    let mut animals = vec![0; rules.herd_species.len()];
    animals[CATTLE] = lack;
    let nothing = vec![0; rules.goods.len()];
    let prices = place.prices_milli.clone();
    let mut store = food_lots::FoodStore::plain(rules, place, locks, &prices).unwrap();
    trade::take(
        rules,
        place,
        &prices,
        pop,
        &nothing,
        &animals,
        locks,
        &nothing,
        &mut spoilage::Ages::default(),
        for_vehicle,
        &mut store,
    )
    .unwrap()
    .animals()[CATTLE]
}

#[test]
fn an_order_takes_its_household_s_own_ox_from_under_the_reserve_and_nobody_else_gets_one() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "cattle", 24);
    // Five of a herd that normally keeps seven, all of them asked for by its owner's standing.
    let farm = cattle_farm(&rules, &mut place, 5, &[(THIRD, 1)]);
    place.pops[THIRD].consumption.status = Some(wants_cattle());
    spare(&rules, &mut place, PEASANT, "honey", 1000);
    let none = contracts::PlaceEstateLocks::default();
    assert_eq!(
        drawn(&rules, &mut place.clone(), THIRD, 1, &none, false),
        0,
        "none for a trip"
    );
    let mut state = state_of(place);
    state.order_build(&rules, 0, PEASANT, "ox_cart", 0).unwrap();
    swap::run_daily_swaps(&rules, &mut state).unwrap();
    assert_eq!(state.places[0].trade.jobs[0].animals[CATTLE], 0);
    assert_eq!(heads(&state.places[0], farm), 5, "none for the market");
    // Made while the herd is empty, the owner's order takes its ox at a later noon.
    let mut late = state.clone();
    late.places[0].buildings[farm].herds[CATTLE] = 0;
    late.order_build(&rules, 0, THIRD, "ox_cart", 0).unwrap();
    assert_eq!(late.places[0].trade.jobs[1].animals[CATTLE], 0);
    late.places[0].buildings[farm].herds[CATTLE] = 5;
    let prices = late.places[0].prices_milli.clone();
    trade::take_waiting(&rules, &mut late.places[0], &prices).unwrap();
    // Made now, it takes it at once.
    state.order_build(&rules, 0, THIRD, "ox_cart", 0).unwrap();
    for state in [state, late] {
        assert_eq!(state.places[0].trade.jobs[0].animals[CATTLE], 0);
        assert_eq!(state.places[0].trade.jobs[1].animals[CATTLE], 1);
        assert_eq!(heads(&state.places[0], farm), 4);
    }
}

#[test]
fn a_head_that_an_estate_holds_is_not_taken() {
    let rules = herd_rules();
    let mut place = place(&rules, 2);
    place.pops[0].id = 1;
    place.pops[1].id = 2;
    let farm = cattle_farm(&rules, &mut place, 2, &[(0, 1), (1, 1)]);
    let mut book = contracts::ContractBook::default();
    book.capture_estate(&place, 1).unwrap();
    place.pops[1].workers = 0;
    place.pops[1].dependents = 0;
    let locks = contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
    assert_eq!(drawn(&rules, &mut place, 0, 5, &locks, true), 1);
    assert_eq!(heads(&place, farm), 1);
}

#[test]
fn owners_of_one_herd_each_take_only_their_own_part_of_it() {
    let rules = herd_rules();
    let none = contracts::PlaceEstateLocks::default();
    let farm_of = |heads| {
        let mut place = place(&rules, 2);
        cattle_farm(&rules, &mut place, heads, &[(0, 1), (1, 1)]);
        place
    };
    let mut three = farm_of(3);
    assert_eq!(drawn(&rules, &mut three.clone(), 0, 9, &none, true), 2);
    assert_eq!(drawn(&rules, &mut three, 1, 9, &none, true), 1);
    // Of twelve the first has six in harness.
    let mut twelve = farm_of(6);
    let mut animals = vec![0; rules.herd_species.len()];
    animals[CATTLE] = 6;
    twelve.trade.vehicles.push(Vehicle {
        free: false,
        animals,
        ..Vehicle::given(&rules, (1, kind(&rules, "ox_cart") as usize, 0), |_| true).unwrap()
    });
    assert_eq!(drawn(&rules, &mut twelve.clone(), 0, 9, &none, true), 0);
    assert_eq!(drawn(&rules, &mut twelve, 1, 9, &none, true), 6);
}

#[test]
fn an_ox_in_harness_counts_for_its_household_s_standing_as_it_did_in_the_herd() {
    // Standing goes by heads, whatever they would fetch (CK-881).
    for points in [herd_condition::FULL, 500_000] {
        in_harness_it_counts(points);
    }
}

fn in_harness_it_counts(points: u32) {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    let farm = cattle_farm(&rules, &mut place, 5, &[(THIRD, 1)]);
    let condition = herd_condition::Condition {
        points,
        ..Default::default()
    };
    let conditions = &mut place.buildings[farm].recipe_state.conditions;
    conditions.set(CATTLE, condition);
    place.pops[THIRD].kind = "noble".into();
    place.pops[THIRD].culture = "ulaid".into();
    place.pops[THIRD].stock[wood(&rules)] = 4;
    fixtures::prepare_test_people(&mut place);
    let mut state = state_of(place);
    let held = |state: &EconomyState| {
        let mut place = state.places[0].clone();
        ck_economy::internal::status::sample_place(&rules, &mut place, &state.contracts).unwrap();
        let status = place.pops[THIRD].consumption.status.take().unwrap();
        let cattle = status.components.iter().find(|part| part.kind == "cattle");
        cattle.unwrap().held.clone()
    };
    let five = fractions::Fraction::integer(5);
    assert_eq!(held(&state), five);
    let made = hours(at(2, 0));
    state
        .order_build(&rules, 0, THIRD, "ox_cart", made)
        .unwrap();
    assert_eq!(heads(&state.places[0], farm), 4);
    assert_eq!(held(&state), five, "the order holds it");
    // Given up, the order lets it go back to the herd.
    let mut given_up = state.clone();
    given_up.places[0].trade.jobs[0].need_goods[wood(&rules)] = 5;
    let late = GameTime::from_hours(made + rules.job_giveup_hours);
    run_trade_hour(&rules, &mut given_up, late.date().unwrap()).unwrap();
    assert!(given_up.places[0].trade.jobs.is_empty());
    assert_eq!(heads(&given_up.places[0], farm), 5);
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
    let heads_held = fractions::Fraction::integer;
    assert_eq!(held(&state), heads_held(6));
    state.places[0].trade.vehicles[1].animals[CATTLE] = 0;
    assert_eq!(held(&state), five);
    let mut offer = fixtures::held_job(&rules, 9, u32::try_from(THIRD).unwrap(), 2);
    offer.given_up = Some(made);
    state.places[0].trade.jobs.push(offer);
    assert_eq!(held(&state), heads_held(7));
    let in_harness = trade::in_harness(&state.places[0], CATTLE)[THIRD];
    assert_eq!(in_harness, 1, "an offer gives no right to take more");
}
