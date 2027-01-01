//! Keeping work after supper (CK-792): what noon leaves to it, what it works on, and that it stands or falls with the meal.

use super::*;
use crate::{
    EconomyState,
    contracts::ContractBook,
    contracts::EstateHold,
    contracts::Resource,
    daily_consumption::{ConsumptionPhase, run_consumption_phase},
    fixtures, rehydrate_market_prices, run_noon_economy, run_supper, run_supper_staged,
    run_trade_hour, swap_tests, tests, total_state_stored_goods, validate_supper_state_at,
};
use ck_sim::GameTime;
use std::collections::BTreeMap;

#[path = "evening_keeping_tests/room.rs"]
pub(crate) mod room;
#[path = "evening_keeping_tests/salted_orders.rs"]
mod salted_orders;

fn at(day: u8, hour: u8) -> Date {
    Date {
        year: 768,
        month: 6,
        day,
        hour,
    }
}

/// Everyone eats oats and lacks nothing by it, so that no home takes fresh food before the keeping work, and the first method of a farm yields a year of `raw`.
pub(crate) fn rules(raw: &str, a_year: u64) -> Rules {
    let mut rules = fixtures::rules();
    tests::flatten_pasture(&mut rules);
    for profile in rules.diet_profiles.values_mut() {
        *profile = BTreeMap::from([("oats".into(), 1000)]);
    }
    fixtures::enrich(&mut rules, "oats");
    let method = method(&rules, "mixed_farming");
    let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    let method = &mut farm.unwrap().methods[method];
    method.producer = Some("peasant_labour".into());
    method.annual_output = BTreeMap::from([(raw.into(), a_year)]);
    method.made_by.clear();
    method.byproducts.clear();
    method.weight_byproducts.clear();
    rules
}

fn method(rules: &Rules, id: &str) -> usize {
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = farm.unwrap().methods.iter();
    methods.position(|method| method.id == id).unwrap()
}

pub(crate) fn farm(
    rules: &Rules,
    levels: &[(&str, u32)],
    hands: u64,
    stock: &[(&str, u64)],
) -> PlaceState {
    let mut place = fixtures::place(rules, 1);
    // Enough for three months, so that the home does not draw the farm's fresh food for its store.
    place.pops[0].stock[fixtures::good(rules, "oats")] = 5000;
    let farm = swap_tests::add_building(rules, &mut place, "farm", 1);
    swap_tests::own(&mut place, farm, 0, hands);
    let building = &mut place.buildings[farm];
    building.method_levels.fill(0);
    for &(id, count) in levels {
        building.method_levels[method(rules, id)] = count;
    }
    tests::sync_levels(rules, building);
    for &(id, units) in stock {
        building.stock[fixtures::good(rules, id)] = units;
    }
    tests::prepare_test_people(&mut place);
    place
}

const DAIRY: [(&str, u32); 2] = [("mixed_farming", 1), ("butter_making", 1)];
const STORES: [(&str, u64); 2] = [("sea_salt", 50), ("hardwood", 20)];

fn held(rules: &Rules, state: &EconomyState, id: &str) -> u64 {
    total_state_stored_goods(rules, state).unwrap()[fixtures::good(rules, id)]
}

/// Noon and the hours up to supper.
fn until_supper(rules: &Rules, state: &mut EconomyState, day: u8) -> crate::ProductionLedger {
    let ledger = run_noon_economy(rules, state, at(day, 12)).unwrap();
    for hour in 12..18 {
        run_trade_hour(rules, state, at(day, hour)).unwrap();
    }
    ledger
}

fn supper(rules: &Rules, state: &mut EconomyState, day: u8) -> Vec<daily_ledger::Segment> {
    let (_, rows) = run_supper(rules, state, at(day, 18), &BTreeMap::new()).unwrap();
    rows
}

fn rows(state: &mut EconomyState, place: usize) -> &mut Vec<EveningWork> {
    let id = state.places[place].id.clone();
    let pending = state.supper.pending.as_mut().unwrap();
    &mut pending.places.get_mut(&id).unwrap().keeping
}

fn check(rules: &Rules, state: &EconomyState, day: u8) -> Result<(), DataError> {
    let now = GameTime::from_date(at(day, 17)).unwrap().hours();
    validate_supper_state_at(rules, state, now)
}

#[test]
fn butter_is_churned_after_supper_from_the_milk_of_the_same_day() {
    let rules = rules("cow_milk", 10_950);
    let mut state = fixtures::world(vec![farm(&rules, &DAIRY, 11, &STORES)]);
    let ledger = until_supper(&rules, &mut state, 6);
    let milk = held(&rules, &state, "cow_milk");
    assert!(milk > 0);
    assert_eq!(
        ledger.recipe_inputs_opened[fixtures::good(&rules, "cow_milk")],
        0
    );
    assert_eq!(
        held(&rules, &state, "butter") + held(&rules, &state, "buttermilk"),
        0
    );
    assert_eq!(rows(&mut state, 0).len(), 1);

    let evening = supper(&rules, &mut state, 6);
    let (butter, buttermilk) = (
        held(&rules, &state, "butter"),
        held(&rules, &state, "buttermilk"),
    );
    assert!(butter > 0 && buttermilk > 0);
    // Two and a half gallons to the pound, and what is opened and not churned stays in the pantry.
    assert!(milk - held(&rules, &state, "cow_milk") >= butter * 5 / 2);
    let made = &evening[2].entered["production"];
    assert_eq!(made[fixtures::good(&rules, "butter")], butter);
    let farm = &state.places[0].buildings[0];
    assert_eq!(farm.current_made[fixtures::good(&rules, "butter")], butter);
    assert!(state.supper.pending.is_none());

    // The hungry drank in the evening what would have spoiled of the buttermilk, so the next noon takes no more of it, and it churns
    // nothing.
    let early = &evening[3].left["eaten before spoilage"];
    assert!(early[fixtures::good(&rules, "buttermilk")] > 0);
    until_supper(&rules, &mut state, 7);
    assert_eq!(held(&rules, &state, "buttermilk"), buttermilk);
    assert!(held(&rules, &state, "butter") <= butter);
}

/// The butter of one evening from the milk that a dairy of two levels has left over from the day before, which leaves room for it.
fn churned(hands: u64) -> u64 {
    let rules = rules("oats", 0);
    let mut store = STORES.to_vec();
    store.push(("cow_milk", 132));
    let mut state = fixtures::world(vec![farm(&rules, &[("butter_making", 2)], hands, &store)]);
    until_supper(&rules, &mut state, 6);
    let evening = supper(&rules, &mut state, 6);
    let butter = held(&rules, &state, "butter");
    if butter == 0 {
        assert_eq!(evening[2].opening, evening[2].closing);
    }
    butter
}

#[test]
fn a_dairy_churns_with_the_hands_of_its_day() {
    let (all, half) = (churned(2), churned(1));
    assert!(half > 0);
    assert!(all.abs_diff(half * 2) <= 1, "{all} and {half}");
    assert_eq!(churned(0), 0);
}

fn day_of_work() -> Fraction {
    Fraction::integer(1)
}

fn work(
    rules: &Rules,
    place: &PlaceState,
    days: &[(u32, Fraction)],
    factors: &[u16],
) -> Vec<EveningWork> {
    let building = &place.buildings[0];
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut left = vec![Vec::new(); farm.unwrap().methods.len()];
    for (level, days) in days {
        let record = building
            .level_records
            .iter()
            .find(|record| record.number == *level)
            .unwrap();
        left[record.method as usize].push((*level, days.clone()));
    }
    let tools = vec![Fraction::integer(1); building.level_records.len()];
    work_left(rules, building, 0, &left, factors, &tools).unwrap()
}

/// Works the rows and returns the evening's row of the ledger.
fn keep(
    rules: &Rules,
    place: &mut PlaceState,
    book: &ContractBook,
    rows: &[EveningWork],
) -> daily_ledger::Segment {
    let prices = place.prices_milli.clone();
    let opening = total_stored_goods(rules, place).unwrap();
    let kept = work_place(rules, place, book, &prices, at(6, 18), rows, opening, 0);
    kept.unwrap().segment
}

#[test]
fn another_recipe_of_the_method_works_at_noon_and_leaves_the_rest() {
    let mut rules = rules("oats", 0);
    let dairy = method(&rules, "butter_making");
    let kind = rules.buildings.iter().position(|kind| kind.id == "farm");
    let kind = kind.unwrap();
    // Half a day turns a load of linen into cloth.
    rules.buildings[kind].methods[dairy]
        .recipes
        .push(crate::Recipe {
            input: crate::RecipeInput::Good("linen".into()),
            input_units: 1,
            input_denominator: 1,
            extra_inputs: Vec::new(),
            physical_byproducts: Vec::new(),
            work_milli: 500,
            outputs_milli: BTreeMap::from([("mead".into(), 1000)]),
            season: None,
        });
    let linen = fixtures::good(&rules, "linen");
    let mut store = STORES.to_vec();
    store.push(("cow_milk", 1000));
    let mut place = farm(&rules, &[("butter_making", 1)], 1, &store);
    let prices = place.prices_milli.clone();
    let definition = rules.buildings[kind].clone();
    let building = &place.buildings[0];
    let pools = crate::level_job_pools(&definition, &building.method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| ((0, 0, pool.job.id.clone()), pool.places * 1_000_000))
        .collect();
    let book = ContractBook::default();
    let rates = daily_recipe::recipe_credit_rates(&rules, &definition).unwrap();
    let morning = |place: &PlaceState| {
        daily_stage::plan_place_morning(&rules, place, &book, &prices, 6, &today).unwrap()
    };

    // In the morning the store has milk and no linen: nothing is bound.
    let mut plans = morning(&place);
    assert!(plans[0].recipes.recipes.is_empty());
    assert!(
        plans[0]
            .recipes
            .reservation
            .stock
            .iter()
            .all(|&units| units == 0)
    );
    let whole = plans[0].level_work[dairy][0].1.clone();
    // One load comes at the market, and the pass after it takes half a day.
    place.buildings[0].stock[linen] = 1;
    plans[0]
        .process_reserved(&rules, &mut place, 0, &prices, 6, &[1000], &rates)
        .unwrap();
    let left = whole.sub(&Fraction::ratio(1, 2)).unwrap();
    assert_eq!(plans[0].level_work[dairy][0].1, left);
    let one = [Fraction::integer(1)];
    let rows = work_left(
        &rules,
        &place.buildings[0],
        0,
        &plans[0].level_work,
        &[1000],
        &one,
    );
    let rows = rows.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].work.value().unwrap(), left);

    // Linen that lies there in the morning is bound as before, and the milk is not.
    place.buildings[0].stock[linen] = 1;
    let plans = morning(&place);
    let bound = &plans[0].recipes.reservation.stock;
    assert_eq!((bound[linen], bound.iter().sum::<u64>()), (1, 1));
}

#[test]
fn each_level_keeps_its_own_work_and_factor() {
    let rules = rules("oats", 0);
    let mut store = STORES.to_vec();
    store.push(("cow_milk", 1000));
    let place = farm(&rules, &[("butter_making", 2)], 2, &store);
    let butter = |days: [u128; 2], factors: [u16; 2]| {
        let mut place = place.clone();
        // A twenty-fifth of a day is half a pound of butter.
        let days = days.map(|parts| Fraction::ratio(parts * 2, 25));
        let [first, second] = days;
        let rows = work(&rules, &place, &[(0, first), (1, second)], &factors);
        keep(&rules, &mut place, &ContractBook::default(), &rows);
        place.buildings[0].current_made[fixtures::good(&rules, "butter")]
    };
    assert_eq!(butter([6, 4], [1000, 1000]), 10);
    assert_eq!(butter([6, 4], [1000, 500]), 8);
    assert_eq!(butter([6, 4], [500, 1000]), 7);
    assert_eq!(butter([6, 0], [1000, 1000]), 6);
}

#[test]
fn a_curer_and_a_salter_share_one_unit_of_salt() {
    let rules = rules("oats", 0);
    let made = |levels: &[(&str, u32)]| {
        let store = [
            ("sea_salt", 1),
            ("hardwood", 20),
            ("white_fish", 100),
            ("beef", 100),
        ];
        let mut place = farm(&rules, levels, 2, &store);
        place.salted_meat_orders = 1000;
        let days = place.buildings[0]
            .level_records
            .iter()
            .map(|record| (record.number, day_of_work()))
            .collect::<Vec<_>>();
        let rows = work(&rules, &place, &days, &vec![1000; days.len()]);
        keep(&rules, &mut place, &ContractBook::default(), &rows);
        let farm = &place.buildings[0];
        assert_eq!(farm.stock[fixtures::good(&rules, "sea_salt")], 0);
        ["cured_fish", "salted_meat"].map(|id| {
            farm.current_made
                .get(fixtures::good(&rules, id))
                .copied()
                .unwrap_or(0)
        })
    };
    assert_eq!(made(&[("fish_curing", 1)]), [4, 0]);
    assert_eq!(made(&[("meat_salting", 1)]), [0, 5]);
    let [cured, salted] = made(&[("fish_curing", 1), ("meat_salting", 1)]);
    assert!(cured * 250 + salted * 200 <= 1000, "{cured} and {salted}");
    assert!(cured + salted > 0);
}

#[test]
fn only_what_is_free_after_the_meal_is_worked() {
    let rules = rules("white_fish", 36_500);
    let salt = fixtures::good(&rules, "sea_salt");
    let curer = [("mixed_farming", 1), ("fish_curing", 1)];
    // A trader takes the one unit of salt between noon and supper. Without iron tools the hands make half of its four pounds.
    for taken in [false, true] {
        let store = [("sea_salt", 1), ("hardwood", 500)];
        let mut place = farm(&rules, &curer, 11, &store);
        // The home has salt for its table and its year of wood, so that it leaves the farm's.
        place.pops[0].stock[salt] = 50;
        place.pops[0].stock[fixtures::good(&rules, "hardwood")] = 100_000;
        let mut state = fixtures::world(vec![place]);
        until_supper(&rules, &mut state, 6);
        assert_eq!(state.places[0].buildings[0].stock[salt], 1);
        if taken {
            let mut row = vec![0; rules.goods.len()];
            row[salt] = 1;
            state.places[0].buildings[0].stock[salt] = 0;
            let id = state.places[0].id.clone();
            state
                .supper
                .interval_flow(&id, "new job goods collected", &row, false)
                .unwrap();
        }
        supper(&rules, &mut state, 6);
        assert_eq!(
            held(&rules, &state, "cured_fish"),
            if taken { 0 } else { 2 }
        );
    }
    // Three units of four are held.
    let store = [("sea_salt", 4), ("hardwood", 20), ("white_fish", 100)];
    let mut place = farm(&rules, &[("fish_curing", 1)], 1, &store);
    let lock = BTreeMap::from([(Resource::Good(u32::try_from(salt).unwrap()), 3)]);
    let heir = place.pops[0].id;
    let hold = EstateHold {
        pop: heir,
        place: place.id.clone(),
        buildings: BTreeMap::from([(0, lock)]),
        ..EstateHold::default()
    };
    let mut book = ContractBook::default();
    book.estates.insert(heir, hold);
    let rows = work(&rules, &place, &[(0, day_of_work())], &[1000]);
    keep(&rules, &mut place, &book, &rows);
    let made = place.buildings[0].current_made[fixtures::good(&rules, "cured_fish")];
    assert_eq!((made, place.buildings[0].stock[salt]), (4, 3));
}

/// A dairy, and a place whose only recipe keeps nothing.
fn two_places(rules: &Rules) -> EconomyState {
    let mut places = [DAIRY.as_slice(), &DAIRY[..1]].map(|levels| farm(rules, levels, 11, &STORES));
    for (index, place) in places.iter_mut().enumerate() {
        place.id = format!("place{index}");
        place.pops[0].id = ck_sim::pop_id(index as u64 + 1);
    }
    fixtures::world(places.into())
}

fn assert_chain(
    rules: &Rules,
    state: &EconomyState,
    noon: &[Vec<u64>],
    rows: &[daily_ledger::Segment],
) {
    use daily_ledger::Phase;
    assert_eq!(rows.len(), state.places.len() * 4);
    for ((place, noon), rows) in state.places.iter().zip(noon).zip(rows.chunks_exact(4)) {
        let phases = [
            Phase::Intervening,
            Phase::Supper,
            Phase::Keeping,
            Phase::Helpings,
        ];
        assert!(rows.iter().map(|row| row.phase).eq(phases));
        assert!(rows.iter().all(daily_ledger::Segment::reconciles));
        assert_eq!(&rows[0].opening, noon);
        assert_eq!(rows[0].closing, rows[1].opening);
        assert_eq!(rows[1].closing, rows[2].opening);
        assert_eq!(rows[2].closing, rows[3].opening);
        assert_eq!(rows[3].closing, total_stored_goods(rules, place).unwrap());
    }
}

fn noon_stock(rules: &Rules, state: &EconomyState) -> Vec<Vec<u64>> {
    let places = state.places.iter();
    places
        .map(|place| total_stored_goods(rules, place).unwrap())
        .collect()
}

#[test]
fn the_evening_has_four_joined_rows_for_every_place() {
    let rules = rules("cow_milk", 10_950);
    let mut state = two_places(&rules);
    let mut whole = state.clone();
    run_noon_economy(&rules, &mut state, at(6, 12)).unwrap();
    let noon = noon_stock(&rules, &state);
    for hour in 12..18 {
        run_trade_hour(&rules, &mut state, at(6, hour)).unwrap();
    }
    let rows = supper(&rules, &mut state, 6);
    assert_chain(&rules, &state, &noon, &rows);
    let moved = |row: &daily_ledger::Segment| row.opening != row.closing;
    assert_eq!((moved(&rows[2]), moved(&rows[6])), (true, false));
    // The day's wrapper hands the same rows on.
    let ledger = crate::run_daily_economy(&rules, &mut whole, at(6, 12)).unwrap();
    assert_eq!(ledger.supper_segments, rows);
}

#[test]
fn a_meal_eaten_side_by_side_keeps_the_same_food_as_one_eaten_in_order() {
    let rules = rules("cow_milk", 10_950);
    let mut state = two_places(&rules);
    until_supper(&rules, &mut state, 6);
    let ends = [1, 8].map(|threads| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let mut next = state.clone();
        let rows = pool.install(|| supper(&rules, &mut next, 6));
        (next.to_bytes().unwrap(), rows)
    });
    let mut staged = state.clone();
    let before = state.places.clone();
    let end = run_supper_staged(&rules, &mut staged, &before, at(6, 18), &BTreeMap::new());
    let (meal, rows) = end.unwrap();
    assert_eq!((staged.to_bytes().unwrap(), rows), ends[0]);
    assert_eq!(ends[0], ends[1]);
    // The places one after another.
    let saved = &state.supper.pending.as_ref().unwrap().places;
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|place| saved[&place.id].prices.clone())
        .collect();
    let mut again = state.clone();
    let mut rows = Vec::new();
    run_consumption_phase(
        &rules,
        &mut again,
        at(6, 18),
        &prices,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        Some(&mut rows),
        None,
        false,
        ConsumptionPhase::Supper,
    )
    .unwrap();
    assert_eq!((again.to_bytes().unwrap(), rows), ends[0]);
    // The second place cannot eat in the working copy, so the side-by-side meal fails when the first has eaten. The original places come
    // back and the meal is eaten again in order.
    let mut broken = state.clone();
    broken.places[1].counters.current.used_by_pops = vec![0];
    let alone = run_supper(&rules, &mut broken.clone(), at(6, 18), &BTreeMap::new());
    assert_eq!(alone.unwrap_err().entry, "counters.goods");
    let butter = fixtures::good(&rules, "butter");
    for threads in [1, 8] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let mut next = broken.clone();
        let end = pool
            .install(|| run_supper_staged(&rules, &mut next, &before, at(6, 18), &BTreeMap::new()));
        let (ledger, rows) = end.unwrap();
        assert_eq!(ledger, meal);
        let made = rows[2].entered["production"][butter];
        assert!(made > 0);
        assert_eq!(held(&rules, &next, "butter"), made);
        assert_eq!(next.places[0].buildings[0].current_made[butter], made);
        assert_eq!(next.places[0].counters.current.produced[butter], made);
        assert_eq!((next.to_bytes().unwrap(), rows), ends[0]);
    }
    assert!(
        ends[1].1[2].entered["production"]
            .iter()
            .any(|&units| units > 0)
    );
}

#[test]
fn keeping_work_that_fails_takes_the_meal_back() {
    let rules = rules("cow_milk", 10_950);
    let butter = fixtures::good(&rules, "butter");
    let mut state = two_places(&rules);
    let mut second = farm(&rules, &DAIRY, 11, &STORES);
    second.id = "place1".into();
    second.pops[0].id = ck_sim::pop_id(2);
    state.places[1] = second;
    fixtures::seed_planning_cells(&mut state);
    until_supper(&rules, &mut state, 6);
    let mut control = state.clone();
    let rows = supper(&rules, &mut control, 6);

    // The second place's count of butter made this month has no room for more.
    let count = std::mem::replace(
        &mut state.places[1].counters.current.produced[butter],
        u64::MAX,
    );
    let before = state.clone();
    let failed = run_supper(&rules, &mut state, at(6, 18), &BTreeMap::new());
    assert_eq!(failed.unwrap_err().entry, "counters.produced");
    assert_eq!(state, before);
    assert_eq!(state.to_bytes().unwrap(), before.to_bytes().unwrap());

    state.places[1].counters.current.produced[butter] = count;
    assert_eq!(supper(&rules, &mut state, 6), rows);
    assert_eq!(state.to_bytes().unwrap(), control.to_bytes().unwrap());
}

fn reloaded(rules: &Rules, state: &EconomyState) -> EconomyState {
    let mut next = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    rehydrate_market_prices(rules, &mut next).unwrap();
    next
}

#[test]
fn a_game_saved_before_supper_keeps_the_same_food() {
    let rules = rules("cow_milk", 10_950);
    let mut state = two_places(&rules);
    until_supper(&rules, &mut state, 6);
    check(&rules, &state, 6).unwrap();
    let mut saved = reloaded(&rules, &state);
    check(&rules, &saved, 6).unwrap();
    assert_eq!(rows(&mut saved, 0), rows(&mut state, 0));
    assert_eq!(supper(&rules, &mut saved, 6), supper(&rules, &mut state, 6));
    assert_eq!(saved.to_bytes().unwrap(), state.to_bytes().unwrap());
    assert!(held(&rules, &state, "butter") > 0);
}

#[test]
fn a_row_that_names_nothing_is_refused() {
    let rules = rules("cow_milk", 10_950);
    let mut state = two_places(&rules);
    until_supper(&rules, &mut state, 6);
    let spoil: [fn(&mut Vec<EveningWork>); 6] = [
        |rows| rows[0].building = 7,
        |rows| rows[0].level = 7,
        |rows| rows.push(rows[0].clone()),
        |rows| rows[0].factor_pm = 1001,
        |rows| rows[0].tools = SavedAmount::new(&Fraction::ratio(1, 3)).unwrap(),
        |rows| rows[0].tools = SavedAmount::new(&Fraction::ratio(3, 2)).unwrap(),
    ];
    for (case, spoil) in spoil.into_iter().enumerate() {
        let mut bad = state.clone();
        spoil(rows(&mut bad, 0));
        assert!(check(&rules, &bad, 6).is_err(), "case {case}");
        let loaded = reloaded(&rules, &bad);
        assert!(check(&rules, &loaded, 6).is_err(), "case {case}");
        let before = bad.clone();
        assert!(run_supper(&rules, &mut bad, at(6, 18), &BTreeMap::new()).is_err());
        assert_eq!(bad, before);
    }
}

#[test]
fn a_level_that_stops_before_supper_is_dropped_without_error() {
    let rules = rules("cow_milk", 10_950);
    let levels = [("mixed_farming", 1), ("butter_making", 2)];
    let mut place = farm(&rules, &levels, 12, &STORES);
    // A second dairy, with nothing in it.
    let other = swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[other].method_levels.fill(0);
    place.buildings[other].method_levels[method(&rules, "butter_making")] = 1;
    tests::sync_levels(&rules, &mut place.buildings[other]);
    swap_tests::own(&mut place, other, 0, 1);
    let mut state = fixtures::world(vec![place]);
    until_supper(&rules, &mut state, 6);
    assert_eq!(rows(&mut state, 0).len(), 3);
    let all = {
        let mut state = state.clone();
        supper(&rules, &mut state, 6);
        held(&rules, &state, "butter")
    };

    let paused = rows(&mut state, 0)[0].level;
    let farm = &mut state.places[0].buildings[0];
    let record = farm.level_records.iter_mut();
    record
        .filter(|record| record.number == paused)
        .for_each(|record| record.paused = true);
    state.places[0].buildings[other].abandoned = true;
    check(&rules, &state, 6).unwrap();
    let mut saved = reloaded(&rules, &state);
    check(&rules, &saved, 6).unwrap();
    assert_eq!(rows(&mut saved, 0).len(), 3);
    assert_eq!(rows(&mut saved, 0), rows(&mut state, 0));
    supper(&rules, &mut saved, 6);
    let made = held(&rules, &saved, "butter");
    assert!(made > 0 && made <= all, "{made} of {all}");
}

#[test]
fn an_amount_is_saved_exactly() {
    for value in [
        Fraction::integer(0),
        Fraction::integer(3),
        Fraction::ratio(22, 7),
    ] {
        let saved = SavedAmount::new(&value).unwrap();
        let read = SavedAmount::from_bytes(&saved.to_bytes().unwrap()).unwrap();
        assert_eq!(read.value().unwrap(), value);
    }
}

/// Noon makes no night soil. The supper makes it once of all that the home ate that day, the last helping included (CK-875).
#[test]
fn a_supper_makes_night_soil_of_all_that_the_day_gave_to_eat() {
    let rules = rules("cow_milk", 10_950);
    let soil = fixtures::good(&rules, "night_soil");
    let mut state = fixtures::world(vec![farm(&rules, &DAIRY, 11, &STORES)]);
    // The first meal fills a load, and the others go into the next.
    let mut part = 999_999;
    state.places[0].pops[0].consumption.night_soil_kcal = part;
    for day in 6..9 {
        let before = held(&rules, &state, "night_soil");
        until_supper(&rules, &mut state, day);
        assert_eq!(held(&rules, &state, "night_soil"), before);
        let home = &state.places[0].pops[0].consumption;
        assert_eq!(home.night_soil_kcal, part);
        let evening = supper(&rules, &mut state, day);
        let home = &state.places[0].pops[0].consumption;
        let whole = part + home.last_food_eaten;
        assert!(home.last_food_eaten > 0);
        part = whole % 1_000_000;
        assert_eq!(home.night_soil_kcal, part);
        let made: u64 = evening
            .iter()
            .filter_map(|row| row.entered.get("made from meals"))
            .map(|goods| goods[soil])
            .sum();
        assert_eq!(made, whole / 1_000_000);
        assert_eq!(held(&rules, &state, "night_soil"), before + made);
    }
}
