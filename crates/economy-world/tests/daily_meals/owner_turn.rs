//! What two households take at noon and at supper from a farm they own together (CK-744): A nine tenths of it and B one tenth.

use ck_economy::contracts::ContractBook;
use ck_economy::{EconomyState, Rules, fixtures, fixtures as swap_tests};
use ck_economy_world::fixtures::meals::daily_consumption::run_noon_consumption;
use ck_economy_world::run_supper;
use ck_sim::Date;
use std::collections::BTreeMap;

/// The hands of A and of B on the farm.
const A: u64 = 9;

const B: u64 = 1;

/// The shipped rules, with room in every home.
fn roomy() -> Rules {
    let mut rules = fixtures::shipped();
    for good in &mut rules.goods {
        good.volume_ml = 1;
        good.pop_limit_milli = 1_000_000_000;
    }
    rules
}

/// Households of `people` grown men with nothing at home but a warm hearth and their clothes, who own one farm by `hands`.
fn farm(rules: &Rules, kind: &str, people: u64, hands: &[u64]) -> EconomyState {
    let mut place = fixtures::place(rules, hands.len());
    swap_tests::small(&mut place, people);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = ck_sim::pop_id(index as u64 + 1);
        pop.kind = kind.into();
        pop.consumption.hearth_milli = people * 1000;
    }
    let farm = swap_tests::add_building(rules, &mut place, "farm", 1);
    for (pop, &hands) in hands.iter().enumerate() {
        swap_tests::own(&mut place, farm, pop, hands);
    }
    let mut state = fixtures::world(vec![place]);
    // Not the first noon of a game, which forgets the meal before it.
    let yesterday = Date { hour: 18, ..at(8) };
    state.supper.last_completed = Some(ck_sim::GameTime::from_date(yesterday).unwrap().hours());
    state
}

fn at(day: u8) -> Date {
    Date {
        year: 768,
        month: 10,
        day,
        hour: 12,
    }
}

/// Gives the farm a level of `method` and returns what it then keeps back of a good it holds plenty of.
fn kept_back(rules: &Rules, state: &mut EconomyState, method: &str, good: usize) -> u64 {
    let place = &mut state.places[0];
    let method = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|item| item.id == method)
        .unwrap();
    place.buildings[0].method_levels[method] = 1;
    place.buildings[0].level_records.push(fixtures::level(
        0,
        u32::try_from(method).unwrap(),
        None,
        13,
    ));
    place.buildings[0].stock[good] = 1_000_000;
    let kept = ck_economy_consumption::internal::opening::building_supply_protection(
        rules,
        place,
        &place.prices_milli,
    )
    .unwrap()
    .1[0][good];
    place.buildings[0].stock[good] = 0;
    kept
}

fn noon(rules: &Rules, state: &mut EconomyState, day: u8) {
    let prices = vec![state.places[0].prices_milli.clone()];
    let none = BTreeMap::new();
    run_noon_consumption(
        rules,
        state,
        at(day),
        &prices,
        &BTreeMap::new(),
        &none,
        &BTreeMap::new(),
        None,
        None,
    )
    .unwrap();
    ck_economy_consumption::finish_noon(&mut state.supper, rules, &state.places).unwrap();
}

fn supper(rules: &Rules, state: &mut EconomyState, day: u8) {
    let evening = Date {
        hour: 18,
        ..at(day)
    };
    run_supper(rules, state, evening, &BTreeMap::new()).unwrap();
}

/// What a household whose home was empty brought home of the one food there is: what is left and what it has opened since.
fn drawn(rules: &Rules, state: &EconomyState, pop: usize, food: usize) -> u64 {
    let pop = &state.places[0].pops[pop];
    let opened = pop.consumption.last_food_eaten + pop.consumption.pantry_kcal[food];
    pop.stock[food] + opened / rules.goods[food].kcal
}

/// One day's supper from `stock` units, by household in the list's order, and what stays in the farm.
fn meal(rules: &Rules, state: &mut EconomyState, food: usize, stock: u64) -> (Vec<u64>, u64) {
    state.places[0].buildings[0].stock[food] = stock;
    noon(rules, state, 9);
    assert_eq!(state.places[0].buildings[0].stock[food], stock);
    supper(rules, state, 9);
    let place = &state.places[0];
    (
        (0..place.pops.len())
            .map(|pop| drawn(rules, state, pop, food))
            .collect(),
        place.buildings[0].stock[food],
    )
}

#[test]
fn ck744_supper_is_drawn_by_shares_in_either_order() {
    let rules = roomy();
    let oats = fixtures::good(&rules, "oats");
    for (stock, a, b) in [(1_000, 900, 100), (7, 6, 1), (1, 1, 0)] {
        let mut state = farm(&rules, "peasant", 10_000, &[A, B]);
        assert_eq!(meal(&rules, &mut state, oats, stock), (vec![a, b], 0));
        let mut state = farm(&rules, "peasant", 10_000, &[B, A]);
        assert_eq!(meal(&rules, &mut state, oats, stock), (vec![b, a], 0));
    }
    // What the farm keeps back for its ale is not there for its owners, but for a tenth of it, B's share. B is hungry beside its sixty
    // bushels and may eat of it (CK-795). Where A comes after B, the farm has made up from the free barley what B took of the ale's.
    let barley = fixtures::good(&rules, "barley");
    for hands in [[A, B], [B, A]] {
        let mut state = farm(&rules, "peasant", 10_000, &hands);
        let kept = kept_back(&rules, &mut state, "brewing", barley);
        assert!(kept > 0);
        let stock = kept + 600;
        let share = (kept * B + 5) / 10;
        let made_up = if hands[0] == A { 0 } else { share };
        let taken = hands.map(|hands| {
            if hands == A {
                540 - made_up
            } else {
                60 + share
            }
        });
        let (drawn, left) = meal(&rules, &mut state, barley, stock);
        assert_eq!((drawn, left), (taken.to_vec(), kept + made_up - share));
    }
}

#[test]
fn ck744_a_later_owner_takes_what_an_earlier_one_does_not_want() {
    let rules = roomy();
    let oats = fixtures::good(&rules, "oats");
    // Gives a home all but `units` of the food it seeks.
    let wants = |state: &mut EconomyState, pop: usize, units: u64| {
        let burn =
            ck_economy_consumption::food_energy::household_burn(&rules, &state.places[0], pop)
                .unwrap();
        let days = u128::from(rules.food_energy.target_min_days);
        let target = u128::from(burn.total) * days;
        let whole = target.div_ceil(u128::from(rules.goods[oats].kcal));
        state.places[0].pops[pop].stock[oats] = u64::try_from(whole).unwrap() - units;
    };
    let stock = |state: &EconomyState| state.places[0].buildings[0].stock[oats];

    // A stands first and wants 50, so it leaves 950, and B takes them.
    let mut state = farm(&rules, "peasant", 10_000, &[A, B]);
    wants(&mut state, 0, 50);
    let (taken, left) = meal(&rules, &mut state, oats, 1_000);
    assert_eq!((taken[1], left), (950, 0));

    // B stands first and gets its share today and of the rest tomorrow.
    let mut state = farm(&rules, "peasant", 10_000, &[B, A]);
    wants(&mut state, 1, 0);
    state.places[0].pops[1].stock[oats] *= 2;
    let (taken, left) = meal(&rules, &mut state, oats, 1_000);
    assert_eq!((taken[0], left), (100, 900));
    noon(&rules, &mut state, 10);
    supper(&rules, &mut state, 10);
    assert_eq!(stock(&state), 810);

    let mut state = farm(&rules, "peasant", 10_000, &[5, 3, 2]);
    wants(&mut state, 0, 0);
    let (taken, left) = meal(&rules, &mut state, oats, 1_000);
    assert_eq!((&taken[1..], left), (&[600, 400][..], 0));
}

#[test]
fn ck744_all_of_a_noon_counts_as_one_turn() {
    let rules = roomy();
    let good = |id| fixtures::good(&rules, id);
    // A hundred monks burn less than a pound a day for light, so none is opened on the first.
    let take = |state: &mut EconomyState, good: usize, stock: u64| {
        state.places[0].buildings[0].stock[good] = stock;
        noon(&rules, state, 9);
        let place = &state.places[0];
        (
            [place.pops[0].stock[good], place.pops[1].stock[good]],
            place.buildings[0].stock[good],
        )
    };
    let tallow = good("tallow");
    let store = |state: &EconomyState| {
        let place = &state.places[0];
        let pop = &place.pops[0];
        ck_economy::internal::consumption::ledger_ops::comfort::comfort_groups(
            &rules,
            pop,
            None,
            &place.prices_milli,
        )
        .unwrap()[0]
            .store
    };
    for (hands, taken) in [([A, B], [90, 10]), ([B, A], [10, 90])] {
        let mut state = farm(&rules, "clergy", 100, &hands);
        assert!(
            store(&state) > 100_000,
            "each lacks more light than there is"
        );
        assert_eq!(take(&mut state, tallow, 100), (taken, 0));
    }
    let hardwood = good("hardwood");
    for (hands, taken) in [([A, B], [900, 100]), ([B, A], [100, 900])] {
        let mut state = farm(&rules, "peasant", 1_000, &hands);
        assert_eq!(take(&mut state, hardwood, 1_000), (taken, 0));
    }
    // Ten loads free and ten set aside.
    let mut salting = roomy();
    set_aside_ten(&mut salting);
    for (hands, taken) in [([A, B], [18, 2]), ([B, A], [2, 18])] {
        let mut state = farm(&salting, "peasant", 1_000, &hands);
        assert_eq!(
            kept_back(&salting, &mut state, "salt_boiling", hardwood),
            10
        );
        state.places[0].buildings[0].stock[hardwood] = 20;
        noon(&salting, &mut state, 9);
        let place = &state.places[0];
        assert_eq!(
            [place.pops[0].stock[hardwood], place.pops[1].stock[hardwood]],
            taken
        );
    }
    let linen = good("linen");
    for (hands, taken) in [([A, B], [900, 100]), ([B, A], [100, 900])] {
        let mut state = farm(&rules, "peasant", 1_000, &hands);
        for pop in &mut state.places[0].pops {
            // Clothed for today, and a year's clothes to seek.
            pop.clothing_state.balance_tenths = 1_000 * 10;
        }
        assert_eq!(take(&mut state, linen, 1_000), (taken, 0));
    }
}

/// Makes a level of salt boiling need ten loads of hardwood in its year.
fn set_aside_ten(rules: &mut Rules) {
    let mut methods = rules
        .buildings
        .iter_mut()
        .flat_map(|building| &mut building.methods);
    let recipe = &mut methods
        .find(|method| method.id == "salt_boiling")
        .unwrap()
        .recipes[0];
    (recipe.input_units, recipe.input_denominator) = (3, 4);
}

#[test]
fn ck744_a_household_kills_no_more_than_its_share_of_the_herd() {
    let mut rules = roomy();
    let hides = fixtures::good(&rules, "hides");
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    // A cow feeds too few to end a household's hunger, and its hide tells who killed it.
    for item in &mut rules.herd_species[cattle].yields {
        item.units = 1;
    }
    let killed = |first: (u64, bool), second: (u64, bool), locked: bool| {
        let hands = [first.0, second.0, 0];
        let mut state = farm(&rules, "peasant", 10_000, &hands[..2 + usize::from(locked)]);
        kept_back(&rules, &mut state, "cattle_herding", hides);
        let place = &mut state.places[0];
        place.buildings[0].herds = vec![0; rules.herd_species.len()];
        place.buildings[0].herds[cattle] = 10;
        for (pop, starves) in [(0, first.1), (1, second.1)] {
            place.pops[pop].consumption.food_part_pm = if starves { 299 } else { 300 };
        }
        if locked {
            // The third household owned a tenth, died, and its estate still holds one head.
            swap_tests::own(place, 0, 0, 5);
            swap_tests::own(place, 0, 1, 4);
            swap_tests::own(place, 0, 2, 1);
            let mut book = ContractBook::default();
            book.capture_estate(place, 2).unwrap();
            for (pop, hands) in hands.into_iter().enumerate() {
                swap_tests::own(place, 0, pop, hands);
            }
            swap_tests::leave_nobody(place, 2);
            state.contracts = book;
        }
        noon(&rules, &mut state, 9);
        supper(&rules, &mut state, 9);
        let place = &state.places[0];
        let hides = [place.pops[0].stock[hides], place.pops[1].stock[hides]];
        assert_eq!(place.buildings[0].herds[cattle], 10 - hides[0] - hides[1]);
        hides
    };
    for (a_starves, b_starves, locked, a_first, b_first) in [
        (false, false, false, [7, 1], [1, 7]),
        (true, true, false, [9, 1], [1, 9]),
        (true, false, false, [9, 0], [1, 9]),
        (false, true, false, [7, 3], [1, 7]),
        (true, true, true, [8, 1], [1, 8]),
    ] {
        let (a, b) = ((A, a_starves), (B, b_starves));
        assert_eq!(killed(a, b, locked), a_first);
        assert_eq!(killed(b, a, locked), b_first);
    }
}

/// A home's lights are taken from each of its accounts, in building order (CK-661).
#[test]
fn a_home_takes_its_lights_from_every_account_it_has() {
    let rules = roomy();
    let tallow = fixtures::good(&rules, "tallow");
    let mut state = farm(&rules, "clergy", 100, &[A, B]);
    let place = &mut state.places[0];
    let houses = [20, 30].map(|units| {
        let house = swap_tests::storehouse(&rules, place);
        swap_tests::account(place, house, 0, tallow, units);
        house
    });
    fixtures::prepare_test_people(place);
    noon(&rules, &mut state, 9);
    let place = &state.places[0];
    assert_eq!(place.pops[0].stock[tallow], 50);
    for house in houses {
        let accounts = place.buildings[house].storehouse_accounts.as_ref();
        assert_eq!(accounts.unwrap().pops[0][tallow], 0);
    }
}

/// A cold and hungry home at two places burns the wood of its ox cart at noon and eats the ox at supper, and keeps its other cart (CK-882).
#[test]
fn ck882_one_cart_warms_a_home_at_noon_and_feeds_it_at_supper_with_both_ledgers_right() {
    let rules = roomy();
    let ox_cart = rules.vehicles.iter().position(|kind| kind.id == "ox_cart");
    let [wood, beef] = ["hardwood", "beef"].map(|id| fixtures::good(&rules, id));
    let mut state = farm(&rules, "peasant", 1, &[0, 1]);
    state.places.push(state.places[0].clone());
    state.places[1].id = "other".into();
    for (place, numbers) in state.places.iter_mut().zip([[1, 2], [3, 4]]) {
        place.pops[0].consumption.hearth_milli = 0;
        place.trade.vehicles = numbers
            .map(|number| {
                let of = (number, ox_cart.unwrap(), 0);
                ck_economy::Vehicle::given(&rules, of, |_| true).unwrap()
            })
            .into();
        for pop in &mut place.pops {
            pop.id += 10 * numbers[0];
        }
    }
    state.trade.vehicles = 4;
    let prices = state.places.iter().map(|place| place.prices_milli.clone());
    let prices = prices.collect::<Vec<_>>();
    let heat = BTreeMap::from(["fixture", "other"].map(|id| (id.to_owned(), 2400)));
    let none = BTreeMap::new();
    let mut rows = Vec::new();
    let (_, ledger) = run_noon_consumption(
        &rules,
        &mut state,
        at(9),
        &prices,
        &heat,
        &none,
        &BTreeMap::new(),
        Some(&mut rows),
        None,
    )
    .unwrap();
    assert_eq!(ledger.taken_apart[wood], 6, "three of four at each place");
    assert!(ledger.opened[wood] > 0);
    for row in &rows {
        assert!(row.reconciles());
        assert_eq!(row.entered["vehicles taken apart"][wood], 3);
    }
    assert_eq!(rows.len(), 2);
    for (place, (job, cart)) in state.places.iter().zip([(1, 2), (2, 4)]) {
        let [held] = &place.trade.jobs[..] else {
            panic!("one ox on offer");
        };
        assert_eq!((held.number, held.animals.iter().sum::<u64>()), (job, 1));
        let left = place.trade.vehicles.iter().map(|left| left.number);
        assert_eq!(left.collect::<Vec<_>>(), [cart]);
    }
    assert_eq!(state.trade.jobs, 2);
    ck_economy_consumption::finish_noon(&mut state.supper, &rules, &state.places).unwrap();
    let evening = Date { hour: 18, ..at(9) };
    let (ledger, rows) = run_supper(&rules, &mut state, evening, &BTreeMap::new()).unwrap();
    assert!(ledger.butchered[beef] > 0);
    assert_eq!(ledger.taken_apart.iter().sum::<u64>(), 0);
    assert!(
        rows.iter()
            .all(ck_economy::daily_ledger::Segment::reconciles)
    );
    for place in &state.places {
        assert!(place.trade.jobs.is_empty());
        assert_eq!(place.trade.vehicles.len(), 1);
        assert!(place.pops[0].consumption.last_food_eaten > 0);
    }
}

/// An estate holds all the beef that a home has room for. It still eats of the ox that it slaughters, a loose one before a cart's (CK-882).
#[test]
fn ck882_a_home_whose_store_an_estate_fills_eats_of_one_ox() {
    let rules = roomy();
    let ox_cart = rules.vehicles.iter().position(|kind| kind.id == "ox_cart");
    let beef = fixtures::good(&rules, "beef");
    for loose in [true, false] {
        let mut state = farm(&rules, "peasant", 1, &[0, 1]);
        let place = &mut state.places[0];
        let (room, _) =
            ck_economy::internal::consumption::pop_store_limits(&rules, 1, beef).unwrap();
        for stock in &mut place.pops[0].stock {
            *stock = 0;
        }
        place.pops[0].stock[beef] = room;
        let mut book = ContractBook::default();
        book.capture_estate(place, 0).unwrap();
        state.contracts = book;
        let place = &mut state.places[0];
        let given = |number| {
            let of = (number, ox_cart.unwrap(), 0);
            ck_economy::Vehicle::given(&rules, of, |_| true).unwrap()
        };
        place.trade.vehicles = [1, 2].map(given).into();
        state.trade.vehicles = 2;
        if loose {
            let team =
                ck_economy::internal::consumption_tests::take_team(&mut given(3), &rules).unwrap();
            ck_economy::internal::consumption::trade_data::let_go(&rules, place, 0, team, 0)
                .unwrap();
            ck_economy::internal::consumption::trade_data::number_held(
                &mut state.places,
                &mut state.trade,
            )
            .unwrap();
            assert_eq!(state.trade.jobs, 1);
        }
        noon(&rules, &mut state, 9);
        assert_eq!(state.places[0].trade.vehicles.len(), 2);
        let others = state.places[0].pops[1].stock[beef] + state.places[0].buildings[0].stock[beef];
        let evening = Date { hour: 18, ..at(9) };
        let (ledger, rows) = run_supper(&rules, &mut state, evening, &BTreeMap::new()).unwrap();
        assert!(
            !rows.is_empty()
                && rows
                    .iter()
                    .all(ck_economy::daily_ledger::Segment::reconciles)
        );
        let place = &state.places[0];
        assert!(place.trade.jobs.is_empty());
        assert_eq!(place.trade.vehicles.len(), if loose { 2 } else { 1 });
        let home = &place.pops[0];
        assert!(home.consumption.last_food_eaten > 0, "it has a meal");
        let locks =
            ck_economy::contracts::PlaceEstateLocks::snapshot(place, &state.contracts).unwrap();
        let free = locks.personal_available(0, beef, home.stock[beef]);
        assert_eq!(
            free,
            Some(home.stock[beef] - room),
            "the estate keeps its beef"
        );
        // One ox in all. What the meal did not need went on, or was lost.
        let ox = ck_economy::herd_condition::HerdTransfer::healthy(1, 0);
        let cattle = rules
            .herd_species
            .iter()
            .position(|item| item.animal == "cattle");
        let goods = ck_economy::herd_condition::carcasses(&rules, cattle.unwrap(), &ox).unwrap();
        let yielded = goods.iter().find(|(good, _)| *good == beef).unwrap().1;
        assert_eq!(ledger.butchered[beef], yielded);
        let opened = ledger.opened[beef];
        let elsewhere = place.pops[1].stock[beef] + place.buildings[0].stock[beef] - others;
        assert!(opened > 0 && ledger.lost[beef] + elsewhere > yielded / 2);
        assert_eq!(
            opened + ledger.lost[beef] + elsewhere + free.unwrap(),
            yielded
        );
    }
}
