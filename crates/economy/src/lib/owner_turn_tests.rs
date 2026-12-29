//! What two households take at noon and at supper from a farm they own together (CK-744): A nine tenths of it and B one tenth.

use super::*;
use crate::{
    Date, EconomyState, Rules, contracts::ContractBook, daily_consumption::run_noon_consumption,
    fixtures, run_supper, swap_tests,
};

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
    place.buildings[0].level_records.push(crate::tests::level(
        0,
        u32::try_from(method).unwrap(),
        None,
        13,
    ));
    place.buildings[0].stock[good] = 1_000_000;
    let kept = crate::building_supply_protection(rules, place, &place.prices_milli)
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
    state.supper.finish_noon(rules, &state.places).unwrap();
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
        let burn = crate::food_energy::household_burn(&rules, &state.places[0], pop).unwrap();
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
        crate::comfort_groups::comfort_groups(&rules, pop, None, &place.prices_milli).unwrap()[0]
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

#[test]
fn ck744_only_a_pass_at_a_shared_building_is_limited() {
    let pool = TurnPool::Free(0);
    let mut turn = OwnerTurn::of(0, &[]);
    assert_eq!(turn.most(&[500, 500], 0, pool, 1), 1, "a half goes up");
    turn.took(0, pool, 1);
    assert_eq!(turn.most(&[500, 500], 0, pool, 1), 0);
    assert_eq!(turn.most(&[500, 500], 1, pool, 10), 5, "another building");
    assert_eq!(turn.most(&[1000, 0], 0, pool, 10), 10, "one owner");
    assert_eq!(OwnerTurn::outside().most(&[1, 999], 0, pool, 10), 10);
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
    crate::tests::prepare_test_people(place);
    noon(&rules, &mut state, 9);
    let place = &state.places[0];
    assert_eq!(place.pops[0].stock[tallow], 50);
    for house in houses {
        let accounts = place.buildings[house].storehouse_accounts.as_ref();
        assert_eq!(accounts.unwrap().pops[0][tallow], 0);
    }
}
