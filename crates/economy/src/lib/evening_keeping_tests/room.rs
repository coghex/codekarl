//! Keeping work makes only what finds room (CK-822).

use super::*;
use crate::{
    Rooms,
    daily_recipe::keeping::{Keeper, PLANNED_AGAIN},
    overflow_routes::StandingRooms,
    population::Sex,
    room_past_store,
    stock_receipts::{own_store_room, receipt_room, storehouse_room},
};

pub(crate) const CURER: [(&str, u32); 1] = [("fish_curing", 1)];
pub(crate) const CATCH: [(&str, u64); 3] = [("white_fish", 91), ("sea_salt", 10), ("hardwood", 20)];

pub(crate) use super::farm;

/// The rules of the evening cases. What the recipes use up lies outside the store, so that no room comes free as it goes.
pub(crate) fn rules(raw: &str, a_year: u64) -> Rules {
    let mut rules = super::rules(raw, a_year);
    for id in ["white_fish", "cow_milk", "sea_salt", "hardwood"] {
        let good = fixtures::good(&rules, id);
        rules.goods[good].stacked_outside = true;
    }
    rules
}

/// The kept food whose room the cases count.
fn cured(rules: &Rules) -> usize {
    fixtures::good(rules, "cured_fish")
}

/// Leaves a home's own store room for `units` more cured fish. Iron, which is no food, fills the rest.
pub(crate) fn home_leaves(rules: &Rules, place: &mut PlaceState, pop: usize, units: u64) {
    let good = cured(rules);
    let iron = fixtures::good(rules, "wrought_iron");
    let [each, filler] = [good, iron].map(|good| rules.goods[good].volume_ml);
    let room = |place: &PlaceState| StandingRooms { rules, place, good }.home(pop).unwrap();
    place.pops[pop].stock[iron] += (room(place) - units) * each / filler;
    assert_eq!(room(place), units);
}

/// Leaves a building's store room for `units` more cured fish, its own make or from outside.
pub(crate) fn building_leaves(rules: &Rules, place: &mut PlaceState, index: usize, units: u64) {
    let good = cured(rules);
    let building = &place.buildings[index];
    let room = if building.kind == "barn" || building.kind == "granary" {
        receipt_room(rules, building, good).unwrap()
    } else {
        own_store_room(rules, building, good).unwrap()
    };
    place.buildings[index].stock[good] += room - units;
}

/// A farm with a curer, whose own store has room for `store` pounds of cured fish and whose owner's home has room for `home`.
pub(crate) fn curer(rules: &Rules, store: u64, home: u64) -> PlaceState {
    let mut place = farm(rules, &CURER, 1, &CATCH);
    building_leaves(rules, &mut place, 0, store);
    home_leaves(rules, &mut place, 0, home);
    place
}

/// Another home. It has oats for `days` or so, and room for `room` pounds of cured fish.
pub(crate) fn add_home(
    rules: &Rules,
    place: &mut PlaceState,
    kind: &str,
    oats: u64,
    room: u64,
) -> usize {
    let mut pop = place.pops[0].clone();
    pop.id += 100 * place.pops.len() as u64;
    pop.kind = kind.into();
    pop.stock.fill(0);
    pop.stock[fixtures::good(rules, "oats")] = oats;
    for job in &mut pop.employment {
        *job = crate::Employment::default();
    }
    place.pops.push(pop);
    for building in &mut place.buildings {
        building.employment.push(crate::Employment::default());
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.pops.push(vec![0; rules.goods.len()]);
        }
    }
    tests::prepare_test_people(place);
    let pop = place.pops.len() - 1;
    home_leaves(rules, place, pop, room);
    pop
}

/// A barn or granary of the first home's, with room for `room` pounds of cured fish if it has a keeper.
pub(crate) fn add_store(
    rules: &Rules,
    place: &mut PlaceState,
    kind: &str,
    staffed: bool,
    room: u64,
) -> usize {
    let index = swap_tests::add_building(rules, place, kind, 1);
    let building = &mut place.buildings[index];
    building.heir = Some(0);
    building.storage = Some(crate::StorageIdentity {
        owner_type: "peasant".into(),
    });
    if staffed {
        assert!(building.employment[0].add_sex_job("keepers", Sex::Man, 1));
    }
    if room > 0 {
        building_leaves(rules, place, index, room);
    }
    index
}

/// Works the keeping recipes of the first building for a day with these days of work by level.
fn evening(rules: &Rules, place: &mut PlaceState, days: &[(u32, Fraction)]) {
    let rows = work(rules, place, days, &vec![1000; days.len()]);
    keep(rules, place, &ContractBook::default(), &rows);
}

/// The first building's cured fish made so far, its fish and salt, and the pounds of all goods lost in the place.
fn outcome(rules: &Rules, place: &PlaceState) -> [u64; 4] {
    let farm = &place.buildings[0];
    let stock = |id| farm.stock[fixtures::good(rules, id)];
    let made = farm.current_made.get(cured(rules)).copied().unwrap_or(0);
    [
        made,
        stock("white_fish"),
        stock("sea_salt"),
        place.counters.current.losses,
    ]
}

#[test]
fn an_own_store_with_room_keeps_every_part_of_the_work() {
    let rules = rules("oats", 0);
    let mut place = curer(&rules, 4, 0);
    // A batch and a half: a pound and a half fits in four.
    let days = Fraction::ratio(3 * 30, 2 * 1000);
    evening(&rules, &mut place, &[(0, days)]);
    assert_eq!(outcome(&rules, &place), [1, 91 - 5, 9, 0]);
    assert_eq!(
        place.buildings[0].recipe_state.output_milli["cured_fish"],
        500
    );

    // No other store is read: this home's could not be.
    let mut place = curer(&rules, 4, 0);
    place.pops[0].stock.clear();
    let farm_type = rules.buildings.iter().find(|kind| kind.id == "farm");
    let recipe = &farm_type.unwrap().methods[method(&rules, "fish_curing")].recipes[0];
    let room_for = |pounds: u128| {
        let keeper = Keeper::new(&rules, &place, 0);
        let opened = || Ok(vec![0; rules.goods.len()]);
        keeper.work_for_room(recipe, &Fraction::integer(pounds), opened, &mut None)
    };
    assert_eq!(room_for(4).unwrap(), None);
    assert!(room_for(5).is_err());
}

#[test]
fn a_full_store_and_home_open_nothing() {
    let rules = rules("oats", 0);
    let mut place = curer(&rules, 4, 0);
    // A day's work would cure 33 pounds of the 91 fish, and open nine pounds of salt.
    evening(&rules, &mut place, &[(0, day_of_work())]);
    assert_eq!(outcome(&rules, &place), [4, 80, 9, 0]);
    let opened = place.buildings[0].recipe_state.pantry_milli.clone();
    for carry in [0, 999] {
        let state = &mut place.buildings[0].recipe_state;
        if carry > 0 {
            state.output_milli.insert("cured_fish".into(), carry);
        }
        evening(&rules, &mut place, &[(0, day_of_work())]);
        assert_eq!(outcome(&rules, &place), [4, 80, 9, 0]);
        assert_eq!(place.buildings[0].recipe_state.pantry_milli, opened);
    }
}

#[test]
fn a_carried_part_of_a_pound_counts_against_the_room() {
    let rules = rules("oats", 0);
    let mut place = curer(&rules, 4, 0);
    let state = &mut place.buildings[0].recipe_state;
    state.output_milli.insert("cured_fish".into(), 750);
    evening(&rules, &mut place, &[(0, day_of_work())]);
    // Three and a quarter pounds are made, from nine fish.
    assert_eq!(outcome(&rules, &place), [4, 91 - 9, 9, 0]);
    let carried = &place.buildings[0].recipe_state.output_milli;
    assert_eq!(carried.get("cured_fish").copied().unwrap_or(0), 0);
}

#[test]
fn homes_barns_and_storehouses_make_room_and_a_granary_none() {
    let rules = rules("oats", 0);
    let made = |change: &dyn Fn(&mut PlaceState)| {
        let mut place = curer(&rules, 4, 0);
        change(&mut place);
        evening(&rules, &mut place, &[(0, day_of_work())]);
        let [made, _, _, lost] = outcome(&rules, &place);
        assert_eq!(lost, 0);
        made
    };
    assert_eq!(made(&|_| ()), 4);
    let home = |place: &mut PlaceState| {
        place.pops[0].stock[fixtures::good(&rules, "wrought_iron")] = 0;
        home_leaves(&rules, place, 0, 5);
    };
    assert_eq!(made(&home), 9);
    let store = |kind: &'static str, staffed: bool, room: u64| {
        let rules = &rules;
        move |place: &mut PlaceState| {
            add_store(rules, place, kind, staffed, room);
        }
    };
    assert_eq!(made(&store("barn", true, 7)), 11);
    assert_eq!(made(&store("barn", false, 0)), 4);
    assert_eq!(made(&store("granary", true, 0)), 4);
    // A storehouse keeps grain, fresh food and drink on account, and none of the food that a keeper makes.
    assert_eq!(
        made(&|place| {
            let house = swap_tests::storehouse(&rules, place);
            place.buildings[house].heir = Some(0);
        }),
        4
    );
}

#[test]
fn a_second_maker_finds_the_barn_as_the_first_left_it() {
    let rules = rules("oats", 0);
    let mut place = curer(&rules, 0, 0);
    let second = swap_tests::add_building(&rules, &mut place, "farm", 1);
    swap_tests::own(&mut place, second, 0, 1);
    place.buildings[second] = place.buildings[0].clone();
    tests::prepare_test_people(&mut place);
    let barn = add_store(&rules, &mut place, "barn", true, 10);
    let before = place.buildings[barn].stock[cured(&rules)];
    // Each would make ten pounds.
    let days = Fraction::ratio(300, 1000);
    let mut rows = work(&rules, &place, &[(0, days)], &[1000]);
    rows.push(EveningWork {
        building: 1,
        ..rows[0].clone()
    });
    keep(&rules, &mut place, &ContractBook::default(), &rows);
    let made = |farm: usize| {
        let made = &place.buildings[farm].current_made;
        made.get(cured(&rules)).copied().unwrap_or(0)
    };
    assert_eq!([made(0), made(second)], [10, 0]);
    assert_eq!(place.buildings[barn].stock[cured(&rules)] - before, 10);
    assert_eq!(place.counters.current.losses, 0);
}

#[test]
fn each_owner_has_room_only_for_a_share() {
    let rules = rules("oats", 0);
    let mut place = curer(&rules, 4, 0);
    let other = add_home(&rules, &mut place, "peasant", 5000, 100);
    swap_tests::own(&mut place, 0, other, 1);
    tests::prepare_test_people(&mut place);
    let good = cured(&rules);
    building_leaves(&rules, &mut place, 0, 4);
    // Of the 26 pounds past the store each home is sent thirteen, and the first has no room for them.
    assert_eq!(room_past_store(&rules, &place, 0, good, 26).unwrap(), 13);
    let salt = fixtures::good(&rules, "sea_salt");
    place.buildings[0].stock[salt] = 100;
    // Thirty pounds of work.
    evening(&rules, &mut place, &[(0, Fraction::ratio(900, 1000))]);
    let [made, _, _, lost] = outcome(&rules, &place);
    // Seventeen pounds have room and are made. The first home's half of what leaves the store is still lost.
    assert_eq!(made, 17);
    assert!((6..=7).contains(&lost), "{lost}");
}

/// A curer without room that two homes own half and half: the first is full, and the second has room for thirty pounds and is so little
/// short of sixty days of food that it takes alms (`hungry`) only until it has a few pounds more.
pub(crate) fn nearly_fed(rules: &Rules, hungry: impl Fn(&PlaceState, usize) -> bool) -> PlaceState {
    let [oats, seaweed, iron] =
        ["oats", "seaweed", "wrought_iron"].map(|id| fixtures::good(rules, id));
    assert_eq!(
        [oats, seaweed].map(|good| rules.goods[good].kcal),
        [40_600, 1000]
    );
    let with = |pounds: u64| {
        let mut place = curer(rules, 0, 0);
        let other = add_home(rules, &mut place, "peasant", 0, 30);
        let stock = &mut place.pops[other].stock;
        (stock[oats], stock[seaweed], stock[iron]) = (pounds / 40, pounds % 40, 0);
        home_leaves(rules, &mut place, other, 30);
        swap_tests::own(&mut place, 0, other, 1);
        tests::prepare_test_people(&mut place);
        building_leaves(rules, &mut place, 0, 0);
        (place, other)
    };
    let (mut short, mut enough) = (0_u64, 40 * 5000);
    while enough - short > 1 {
        let pounds = short.midpoint(enough);
        let (place, other) = with(pounds);
        if hungry(&place, other) {
            short = pounds;
        } else {
            enough = pounds;
        }
    }
    let (mut place, other) = with(short);
    assert!(short > 0 && hungry(&place, other));
    place.buildings[0].stock[fixtures::good(rules, "sea_salt")] = 100;
    place
}

#[test]
fn an_owner_fed_by_its_share_of_the_lot_takes_no_alms_of_it() {
    let rules = rules("oats", 0);
    let good = cured(&rules);
    let mut place = nearly_fed(&rules, |place, home| {
        let order = crate::alms_order(
            &rules,
            &crate::food_plan::AlmsDay::default(),
            &place.pops,
            &[],
        )
        .unwrap();
        order.contains(&home)
    });
    // Fifteen pounds are the second home's, and then it is fed.
    assert_eq!(room_past_store(&rules, &place, 0, good, 30).unwrap(), 15);
    for units in 1..=60 {
        let lost = lost_on_the_route(&rules, &place, good, units);
        let room = room_past_store(&rules, &place, 0, good, units).unwrap();
        assert_eq!(units - room, lost, "{units}");
    }
    // Thirty pounds of work.
    evening(&rules, &mut place, &[(0, Fraction::ratio(900, 1000))]);
    let [made, _, _, lost] = outcome(&rules, &place);
    // Of the fifteen made, the full home's half is lost, as each owner's room is reckoned once.
    assert_eq!((made, lost), (15, 8));
}

/// Rules under which the fish and the salt lie in the store, a pound of fish in a litre, and the wood outside. The farm of
/// [`full_of_fish`] keeps no more than four pounds of cured fish.
pub(crate) fn indoor_rules() -> Rules {
    let mut rules = super::rules("oats", 0);
    let wood = fixtures::good(&rules, "hardwood");
    rules.goods[wood].stacked_outside = true;
    let volume = |id| rules.goods[fixtures::good(&rules, id)].volume_ml;
    assert_eq!(
        ["white_fish", "sea_salt", "cured_fish"].map(volume),
        [1000, 400, 600]
    );
    let good = cured(&rules);
    let empty = farm(&rules, &CURER, 1, &[]);
    let room = |rules: &Rules| own_store_room(rules, &empty.buildings[0], good).unwrap();
    let (mut low, mut high) = (0, rules.goods[good].pop_limit_milli);
    while high - low > 1 {
        let limit = low.midpoint(high);
        rules.goods[good].pop_limit_milli = limit;
        if room(&rules) < 4 {
            low = limit;
        } else {
            high = limit;
        }
    }
    rules.goods[good].pop_limit_milli = high;
    assert_eq!(room(&rules), 4);
    rules
}

/// A curer whose farm holds this much fish and salt, and whose owner's home is full.
pub(crate) fn full_of_fish(rules: &Rules, fish: u64, salt: u64) -> PlaceState {
    let stock = [("white_fish", fish), ("sea_salt", salt), ("hardwood", 20)];
    let mut place = farm(rules, &CURER, 1, &stock);
    let good = cured(rules);
    let rooms = StandingRooms {
        rules,
        place: &place,
        good,
    };
    let room = rooms.home(0).unwrap();
    place.pops[0].stock[good] += room;
    place
}

/// Farms whose stores hold a hundred litres: their fish and salt, and what a day of work leaves, as pounds cured, fish and salt.
pub(crate) const FULL_STORES: [([u64; 2], [u64; 3]); 3] = [
    // Four pounds are the most that the farm keeps. They take eleven fish and a pound of salt.
    ([96, 10], [4, 85, 9]),
    // The eleven litres of the fish make room for 2.4, past the 8.6 that the store has too many.
    ([103, 14], [4, 92, 13]),
    // With nine litres too many they do not, and those of the salt do not count.
    ([105, 10], [0, 105, 10]),
];

#[test]
fn the_fish_a_curer_opens_leaves_its_room_to_what_is_cured() {
    let rules = indoor_rules();
    for ([fish, salt], [made, fish_left, salt_left]) in FULL_STORES {
        let mut place = full_of_fish(&rules, fish, salt);
        let own = own_store_room(&rules, &place.buildings[0], cured(&rules)).unwrap();
        assert_eq!(own, 0);
        evening(&rules, &mut place, &[(0, day_of_work())]);
        assert_eq!(
            outcome(&rules, &place),
            [made, fish_left, salt_left, 0],
            "{fish} fish"
        );
    }
}

/// A curer who makes a pound out of a fish and nothing else, a thousand of them in a day. A fish takes 999 millilitres and a pound cured a
/// thousand. The farm's store holds a hundred litres and is full of a thousand fish. The owner's home has room for 899 pounds.
pub(crate) fn a_little_less_each_time() -> (Rules, PlaceState) {
    let mut rules = indoor_rules();
    let [fish, good] = [fixtures::good(&rules, "white_fish"), cured(&rules)];
    rules.goods[fish].volume_ml = 999;
    rules.goods[good].volume_ml = 1000;
    rules.goods[good].pop_limit_milli = 1_000_000_000;
    let curing = method(&rules, "fish_curing");
    let farm_type = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    let curing = &mut farm_type.unwrap().methods[curing];
    curing.containers_per_output.clear();
    let recipe = &mut curing.recipes[0];
    recipe.input = crate::RecipeInput::Good("white_fish".into());
    (recipe.input_units, recipe.input_denominator) = (1, 1);
    recipe.extra_inputs.clear();
    recipe.physical_byproducts.clear();
    recipe.outputs_milli = [("cured_fish".to_owned(), 1000)].into();
    recipe.work_milli = 1;
    let mut place = farm(&rules, &CURER, 1, &[("white_fish", 1000)]);
    home_leaves(&rules, &mut place, 0, 899);
    (rules, place)
}

/// What [`a_little_less_each_time`] comes to: the pounds cured, the fish left, and how often the batch was planned again. Each plan finds
/// room for one pound less than it makes. After four of them the fish that it opens no longer count.
pub(crate) const FIVE_PLANS: ([u64; 2], usize) = ([899, 101], 5);

#[test]
fn a_batch_is_planned_again_five_times_at_most() {
    let (rules, mut place) = a_little_less_each_time();
    let before = PLANNED_AGAIN.get();
    evening(&rules, &mut place, &[(0, day_of_work())]);
    let [made, fish, _, lost] = outcome(&rules, &place);
    assert_eq!(([made, fish], PLANNED_AGAIN.get() - before), FIVE_PLANS);
    assert_eq!(lost, 0);
}

#[test]
fn fish_opened_before_leaves_no_room() {
    let rules = indoor_rules();
    let mut place = full_of_fish(&rules, 96, 10);
    let state = &mut place.buildings[0].recipe_state;
    state.output_milli.insert("cured_fish".into(), 900);
    for id in ["white_fish", "sea_salt", "hardwood"] {
        state.pantry_milli.insert(id.into(), 999);
    }
    let before = place.buildings[0].recipe_state.clone();
    // A tenth of a pound would make the pound whole, out of what is opened already.
    let tenth = [(0, Fraction::ratio(3, 1000))];
    evening(&rules, &mut place, &tenth);
    assert_eq!(outcome(&rules, &place), [0, 96, 10, 0]);
    let state = &place.buildings[0].recipe_state;
    assert_eq!(state.output_milli, before.output_milli);
    assert_eq!(state.pantry_milli, before.pantry_milli);
    // Where one fish must be opened, it finds room.
    let state = &mut place.buildings[0].recipe_state;
    state.pantry_milli.remove("white_fish");
    evening(&rules, &mut place, &tenth);
    assert_eq!(outcome(&rules, &place), [1, 95, 10, 0]);
}

#[test]
fn a_storehouse_that_makes_the_goods_is_not_its_own_common_store() {
    let rules = rules("oats", 0);
    let mut place = curer(&rules, 0, 0);
    let house = swap_tests::storehouse(&rules, &mut place);
    let oats = fixtures::good(&rules, "oats");
    assert!(own_store_room(&rules, &place.buildings[house], oats).unwrap() > 0);
    assert_eq!(room_past_store(&rules, &place, house, oats, 9).unwrap(), 0);
}

#[test]
fn a_hungry_home_makes_room_and_a_fed_one_does_not() {
    let rules = rules("oats", 0);
    for (kind, oats, made) in [
        ("labourer", 5000, 9),
        ("labourer", 0, 9),
        ("peasant", 0, 9),
        ("peasant", 5000, 4),
    ] {
        let mut place = curer(&rules, 4, 0);
        add_home(&rules, &mut place, kind, oats, 5);
        evening(&rules, &mut place, &[(0, day_of_work())]);
        let [now, _, _, lost] = outcome(&rules, &place);
        assert_eq!((now, lost), (made, 0), "{kind} with {oats} of oats");
    }
}

#[test]
fn a_farm_without_an_owner_gives_alms_and_fills_the_common_store() {
    let rules = rules("oats", 0);
    let mut place = curer(&rules, 4, 0);
    let good = cured(&rules);
    let house = swap_tests::storehouse(&rules, &mut place);
    let common = storehouse_room(&rules, &place.buildings[house], None, good).unwrap();
    // Nobody works at the farm and it has no heir. The home with food is offered nothing.
    swap_tests::own(&mut place, 0, 0, 0);
    let room = |place: &PlaceState| room_past_store(&rules, place, 0, good, 1_000_000).unwrap();
    assert_eq!(room(&place), common);
    add_home(&rules, &mut place, "labourer", 0, 5);
    assert_eq!(room(&place), common + 5);
}

#[test]
fn butter_planned_this_evening_takes_the_room_of_the_fish() {
    let rules = rules("oats", 0);
    let levels = [("butter_making", 1), ("fish_curing", 1)];
    let stock = [
        ("cow_milk", 100),
        ("white_fish", 91),
        ("sea_salt", 10),
        ("hardwood", 20),
    ];
    let mut place = farm(&rules, &levels, 2, &stock);
    building_leaves(&rules, &mut place, 0, 4);
    home_leaves(&rules, &mut place, 0, 0);
    let butter = fixtures::good(&rules, "butter");
    let people = place.pops[0].workers + place.pops[0].dependents;
    let limit = u128::from(rules.goods[butter].pop_limit_milli) * u128::from(people) / 1000;
    place.pops[0].stock[butter] = u64::try_from(limit).unwrap();
    // One pound of butter, and as much fish as finds room. The buttermilk is not counted.
    evening(
        &rules,
        &mut place,
        &[(0, Fraction::ratio(80, 1000)), (1, day_of_work())],
    );
    let farm = &place.buildings[0];
    assert_eq!(farm.current_made[butter], 1);
    assert_eq!(farm.current_made[cured(&rules)], 3);
}

/// What is lost when the first building makes `units` more than its own store takes.
fn lost_on_the_route(rules: &Rules, place: &PlaceState, good: usize, units: u64) -> u64 {
    let mut routed = place.clone();
    let mut output = vec![0; rules.goods.len()];
    output[good] = units + own_store_room(rules, &place.buildings[0], good).unwrap();
    let mut ledger = crate::PlaceProductionLedger::new("fixture", rules.goods.len(), 0);
    crate::route_daily_raw(rules, &mut routed, 0, &output, at(6, 18), &mut ledger).unwrap();
    ledger.lost[good]
}

/// The reckoning goes the way of the goods: it finds room for exactly as much as the route then places.
#[test]
fn the_reckoned_room_is_what_the_route_places() {
    let rules = rules("oats", 0);
    let good = cured(&rules);
    let mut place = curer(&rules, 0, 3);
    let other = add_home(&rules, &mut place, "peasant", 5000, 4);
    swap_tests::own(&mut place, 0, other, 2);
    add_home(&rules, &mut place, "labourer", 5000, 2);
    add_home(&rules, &mut place, "clergy", 0, 1);
    add_store(&rules, &mut place, "barn", true, 5);
    for owner in [0, other] {
        let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
        swap_tests::own(&mut place, farm, owner, 1);
        place.buildings[farm].method_levels[0] = 1;
        let free = receipt_room(&rules, &place.buildings[farm], good).unwrap();
        place.buildings[farm].stock[good] += free.saturating_sub(2);
    }
    let house = swap_tests::storehouse(&rules, &mut place);
    place.buildings[house].heir = Some(u32::try_from(other).unwrap());
    tests::prepare_test_people(&mut place);
    building_leaves(&rules, &mut place, 0, 0);
    // Oats go on account at the storehouse too.
    let oats = fixtures::good(&rules, "oats");
    for (good, amounts) in [
        (good, [1, 2, 5, 9, 14, 20, 33, 60]),
        (
            oats,
            [1, 10, 100, 1000, 10_000, 100_000, 1_000_000, 10_000_000],
        ),
    ] {
        let mut some_left = false;
        for units in amounts {
            let room = room_past_store(&rules, &place, 0, good, units).unwrap();
            let lost = lost_on_the_route(&rules, &place, good, units);
            assert_eq!(units - room, lost, "{units}");
            some_left |= room < units;
        }
        assert!(some_left);
    }
}
