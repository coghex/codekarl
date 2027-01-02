//! Keeping work makes only what finds room (CK-822).

use super::*;
use crate::daily_recipe::keeping::Keeper;
use crate::dated_alms::{ROOM_PAST_STORE_READS, room_past_store};
use crate::stock_receipts::storehouse_room;
use ck_economy::fixtures;
use ck_economy::fixtures::evening_keeping::{farm, method};
use ck_economy_production::internal::consumption_tests::stock_receipts::own_store_room;
use ck_economy_production::internal::market::stock_receipts::receipt_room;

pub(crate) use crate::fixtures::evening_keeping::room::{
    a_little_less_each_time, add_home, curer, full_of_fish, home_leaves, nearly_fed,
};
pub(crate) use ck_economy::fixtures::evening_keeping::room::{
    FIVE_PLANS, FULL_STORES, cured, rules,
};
pub(crate) use ck_economy_production::fixtures::evening_keeping::room::{
    add_store, building_leaves, indoor_rules,
};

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
        let keeper = Keeper::new(&rules, &place, 0, room_past_store);
        let opened = || Ok(vec![0; rules.goods.len()]);
        ck_economy_production::internal::consumption_tests::work_for_room(
            &keeper,
            recipe,
            &Fraction::integer(pounds),
            opened,
            &mut None,
        )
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

#[test]
fn an_owner_fed_by_its_share_of_the_lot_takes_no_alms_of_it() {
    let rules = rules("oats", 0);
    let good = cured(&rules);
    let mut place = nearly_fed(&rules, |place, home| {
        let order = ck_economy::internal::consumption::overflow_routes::alms_order(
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

#[test]
fn a_batch_is_planned_again_five_times_at_most() {
    let (rules, mut place) = a_little_less_each_time();
    let before = ck_economy_production::internal::replay_testing::keeping::planned_again();
    let reads = ROOM_PAST_STORE_READS.get();
    evening(&rules, &mut place, &[(0, day_of_work())]);
    let [made, fish, _, lost] = outcome(&rules, &place);
    assert_eq!(
        (
            [made, fish],
            ck_economy_production::internal::replay_testing::keeping::planned_again() - before
        ),
        FIVE_PLANS
    );
    assert_eq!(lost, 0);
    // Each of these plans makes more than the store holds, and the room past it is looked for once.
    assert_eq!(ROOM_PAST_STORE_READS.get() - reads, 1);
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
