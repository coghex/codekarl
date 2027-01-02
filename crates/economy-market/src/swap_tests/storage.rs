//! Receipt room, storehouse accounts and blocked exchanges.

use super::*;
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::{settle_the_rest, spare, target, want};

// ---------------------------------------------------------------- receipt and room

/// The peasants' store can take `room` more pounds of fish.
fn narrow_fish_room(rules: &mut Rules, place: &mut PlaceState, room: u64) {
    let fish = good(rules, "white_fish");
    let people = place.pops[PEASANT].workers + place.pops[PEASANT].dependents;
    let held = place.pops[PEASANT].stock[fish];
    rules.goods[fish].pop_limit_milli = (held + room) * 1000 / people;
    assert_eq!(
        u128::from(rules.goods[fish].pop_limit_milli) * u128::from(people) / 1000,
        u128::from(held + room)
    );
}

#[test]
fn goods_received_are_refused_room_for_a_good_the_storehouse_does_not_take() {
    // Honey is no storehouse kind: with the peasants' store full of it and no room, the trade is refused whole.
    let mut rules = rules();
    let mut place = place(&rules, 2);
    set_price(&rules, &mut place, "oats", 10);
    set_price(&rules, &mut place, "honey", 7);
    spare(&rules, &mut place, PEASANT, "oats", 4);
    want(&rules, &mut place, PEASANT, "honey", 4);
    spare(&rules, &mut place, CLERGY, "honey", 4);
    want(&rules, &mut place, CLERGY, "oats", 4);
    settle_the_rest(&rules, &mut place, &["oats", "honey"]);
    capacity(&mut rules, &mut place, PEASANT, 10_000_000);
    let honey = good(&rules, "honey");
    let people = place.pops[PEASANT].workers + place.pops[PEASANT].dependents;
    let held = place.pops[PEASANT].stock[honey];
    rules.goods[honey].pop_limit_milli = held * 1000 / people;
    let house = add_building(&rules, &mut place, "storehouse", 1);
    place.buildings[house].method_levels = vec![1, 1, 1];
    place.buildings[house].storehouse_accounts = Some(StorehouseAccounts {
        pops: vec![vec![0; rules.goods.len()]; 2],
        communal: vec![0; rules.goods.len()],
    });
    let before = goods_everywhere(&place);
    exchange(&rules, &mut place);
    assert_eq!(goods_everywhere(&place), before);
}

fn account_of(place: &PlaceState, house: usize, pop: usize, id_index: usize) -> u64 {
    place.buildings[house]
        .storehouse_accounts
        .as_ref()
        .unwrap()
        .pops[pop][id_index]
}

#[test]
fn goods_given_leave_the_store_before_the_account() {
    let mut rules = rules();
    // This stock-ordering fixture predates perishable target caps; its fish
    // quantities are fixed so that it can exercise store versus account draws.
    let fish = good(&rules, "white_fish");
    rules.goods[fish].spoil_ppm = 0;
    rules.goods[fish].kcal = 1320;
    rules.goods[fish].base_price = 30;
    let mut place = place(&rules, 2);
    small(&mut place, 10);
    set_price(&rules, &mut place, "oats", 101);
    set_price(&rules, &mut place, "white_fish", 30);
    let house = storehouse(&rules, &mut place);
    let oats = good(&rules, "oats");
    // The peasants hold their 20 spare bushels as 4 in the store and the rest in the account.
    let goal = target(&rules, &place, PEASANT, "oats");
    place.pops[PEASANT].stock[oats] = 4;
    account(&mut place, house, PEASANT, oats, goal + 16);
    want(&rules, &mut place, PEASANT, "white_fish", 40);
    spare(&rules, &mut place, CLERGY, "white_fish", 25);
    want(&rules, &mut place, CLERGY, "oats", 6);
    settle_the_rest(&rules, &mut place, &["oats", "white_fish"]);
    capacity(&mut rules, &mut place, PEASANT, 10_000_000);
    assert_eq!(position(&rules, &place, PEASANT, "oats"), (20, 0));
    exchange(&rules, &mut place);
    // 6 bushels left: the store's 4 first, then 2 from the account.
    assert_eq!(place.pops[PEASANT].stock[oats], 0);
    assert_eq!(account_of(&place, house, PEASANT, oats), goal + 14);
    assert_eq!(place.buildings[house].stock[oats], goal + 14);
    assert_eq!(
        place.pops[CLERGY].stock[oats],
        target(&rules, &place, CLERGY, "oats")
    );
}

// ---------------------------------------------------------------- impossible room is never searched pair by pair

/// An exchange that must not stall: the cases below took seconds when impossible receipts were staged one pair at a time, and take
/// a few hundredths when they are ruled out up front; the bound is a hundred times that, so load does not trip it.
fn exchange_promptly(rules: &Rules, place: &mut PlaceState) {
    let started = std::time::Instant::now();
    exchange(rules, place);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(3),
        "the exchange took {:?}",
        started.elapsed()
    );
}

/// Oats and fish take a millilitre a unit and are priced alike. The starter, 1,000 people, holds 51,000 oats above its target and wants
/// 59,000 lb of fish; the monks, 20,000 people on an oats-only diet, want 51,000 oats and have 51,000 lb of fish to spare. The
/// starter has 100,000 ml of allowance and no storehouse. The returned rules and place have the starter's fish store at its limit
/// (21 a person, 21,000) when `starter_full`, and the monks' oats store at theirs when not.
fn full_store(starter_full: bool) -> (Rules, PlaceState) {
    let mut rules = rules();
    let (oats, fish) = (good(&rules, "oats"), good(&rules, "white_fish"));
    // The fixed 59,000-unit deficit tests receipt capacity rather than expiry.
    rules.goods[fish].spoil_ppm = 0;
    rules.goods[fish].kcal = 1320;
    rules.goods[oats].volume_ml = 1;
    rules.goods[fish].volume_ml = 1;
    rules.diet_profiles.insert(
        "clergy".to_owned(),
        BTreeMap::from([("oats".to_owned(), 1000)]),
    );
    let mut place = place(&rules, 2);
    place.pops[CLERGY].workers = 20_000;
    place.pops[CLERGY].dependents = 0;
    place.pops[CLERGY].cells = population::Population::opening(20_000, 0, true);
    place.pops[PEASANT].workers = 1_000;
    place.pops[PEASANT].dependents = 0;
    place.pops[PEASANT].cells = population::Population::opening(1_000, 0, false);
    set_price(&rules, &mut place, "oats", 100);
    set_price(&rules, &mut place, "white_fish", 100);
    spare(&rules, &mut place, PEASANT, "oats", 51_000);
    want(&rules, &mut place, PEASANT, "white_fish", 59_000);
    want(&rules, &mut place, CLERGY, "oats", 51_000);
    spare(&rules, &mut place, CLERGY, "white_fish", 51_000);
    settle_the_rest(&rules, &mut place, &["oats", "white_fish"]);
    capacity(&mut rules, &mut place, PEASANT, 100_000);
    if starter_full {
        at_its_limit(&mut rules, &place, PEASANT, "white_fish");
    } else {
        // The mirror: the monks' oats store is at its limit, so the starter's payment cannot be taken at all.
        at_its_limit(&mut rules, &place, CLERGY, "oats");
    }
    (rules, place)
}

#[test]
fn a_full_store_that_can_take_no_receipt_makes_no_swap_without_staging_pair_by_pair() {
    let (rules, mut place) = full_store(true);
    // The starter's fish store is at its limit and it has no storehouse: nothing it pays with can make room for a receipt.
    assert_eq!(position(&rules, &place, PEASANT, "white_fish").1, 59_000);
    let before = goods_everywhere(&place);
    exchange_promptly(&rules, &mut place);
    assert_eq!(goods_everywhere(&place), before);
}

#[test]
fn a_partner_whose_store_is_full_of_what_it_would_receive_makes_no_swap_either() {
    let (rules, mut place) = full_store(false);
    let before = goods_everywhere(&place);
    exchange_promptly(&rules, &mut place);
    assert_eq!(goods_everywhere(&place), before);
}

#[test]
fn a_receipt_that_only_volume_rules_out_is_not_searched_pair_by_pair() {
    // Fish take a litre a pound and oats a millilitre; the starter's store is full to the millilitre. To take one pound it must free
    // 1,000 ml by paying, which takes 1,000 oats: a payment far beyond the tenth the loss limit allows at equal prices. No receipt
    // can be made room for, and none is staged.
    let (mut rules, mut place) = full_store(false);
    let (oats, fish, wool) = (
        good(&rules, "oats"),
        good(&rules, "white_fish"),
        good(&rules, "wool"),
    );
    rules.goods[fish].volume_ml = 1000;
    rules.goods[wool].volume_ml = 1;
    // The monks can take oats again; only the starter's volume is in the way.
    rules.goods[oats].pop_limit_milli = 1_000_000_000;
    let held = volume_used(&rules, &place.pops[PEASANT].stock, None).unwrap();
    assert!(held < 720_000_000);
    place.pops[PEASANT].stock[wool] = u64::try_from(720_000_000 - held).unwrap();
    rules.buildings.iter_mut().for_each(|item| {
        if item.id == "farm" {
            item.market_capacity_ml_per_unit = 200_000_000;
        }
    });
    let before = goods_everywhere(&place);
    exchange_promptly(&rules, &mut place);
    assert_eq!(goods_everywhere(&place), before);
}

// ---------------------------------------------------------------- rule 13: receipts go into the pop's own store, as it stands

#[test]
fn goods_received_go_into_the_store_and_never_into_an_account() {
    // As the room case, with a storehouse that has room to spare: the peasants' fish go into their store, whatever the storehouse
    // could take, and no account of theirs or stock of the storehouse's gains a fish.
    let (mut rules, mut place) = example_a(PEASANT, 10_000_000);
    narrow_fish_room(&mut rules, &mut place, 12);
    let house = storehouse(&rules, &mut place);
    let fish = good(&rules, "white_fish");
    let held = place.pops[PEASANT].stock[fish];
    exchange(&rules, &mut place);
    assert!(place.pops[PEASANT].stock[fish] > held);
    assert_eq!(account_of(&place, house, PEASANT, fish), 0);
    assert_eq!(place.buildings[house].stock[fish], 0);
}

#[test]
fn a_store_at_its_limit_receives_nothing_and_no_account_changes() {
    // Two pops would swap a bushel each, oats one way and barley the other, at one price. Each pop's store holds its limit of the
    // grain it would receive, and both have accounts in a storehouse with room to spare: no swap.
    let mut rules = rules();
    let mut place = place(&rules, 2);
    small(&mut place, 10);
    set_price(&rules, &mut place, "oats", 100);
    set_price(&rules, &mut place, "barley", 100);
    spare(&rules, &mut place, PEASANT, "oats", 1);
    want(&rules, &mut place, PEASANT, "barley", 1);
    spare(&rules, &mut place, CLERGY, "barley", 1);
    want(&rules, &mut place, CLERGY, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats", "barley"]);
    capacity(&mut rules, &mut place, PEASANT, 10_000_000);
    let house = storehouse(&rules, &mut place);
    fill_grain_room_to(&mut rules, &mut place, house, 1_000_000);
    at_its_limit(&mut rules, &place, PEASANT, "barley");
    at_its_limit(&mut rules, &place, CLERGY, "oats");
    let before = goods_everywhere(&place);
    exchange(&rules, &mut place);
    assert_eq!(goods_everywhere(&place), before);
}

#[test]
fn paying_from_the_account_and_a_storehouse_over_its_capacity_change_no_swap() {
    // The first pop holds its spare bushel of oats only in its storehouse account, and its store has room for barley. The second pop
    // gives a bushel of barley from its store, which has room for oats: one for one, with either pop starting, whether the storehouse
    // has room to spare or holds more than its capacity.
    for starter in [PEASANT, CLERGY] {
        for over_capacity in [false, true] {
            let mut rules = rules();
            let oats = good(&rules, "oats");
            let barley = good(&rules, "barley");
            rules.goods[barley].base_price = rules.goods[oats].base_price;
            let mut place = place(&rules, 2);
            small(&mut place, 10);
            set_price(&rules, &mut place, "oats", 100);
            set_price(&rules, &mut place, "barley", 100);
            let (oats, barley) = (good(&rules, "oats"), good(&rules, "barley"));
            want(&rules, &mut place, PEASANT, "barley", 1);
            want(&rules, &mut place, CLERGY, "oats", 1);
            spare(&rules, &mut place, CLERGY, "barley", 1);
            settle_the_rest(&rules, &mut place, &["oats", "barley"]);
            let house = storehouse(&rules, &mut place);
            let goal = target(&rules, &place, PEASANT, "oats");
            place.pops[PEASANT].stock[oats] = 0;
            account(&mut place, house, PEASANT, oats, goal + 1);
            capacity(&mut rules, &mut place, starter, 10_000_000);
            fill_grain_room_to(
                &mut rules,
                &mut place,
                house,
                if over_capacity { 0 } else { 1_000_000 },
            );
            if over_capacity {
                let peas = good(&rules, "peas_beans");
                place.buildings[house].stock[peas] += 5_000_000;
                place.buildings[house]
                    .storehouse_accounts
                    .as_mut()
                    .unwrap()
                    .communal[peas] += 5_000_000;
            }
            let everything = total(&rules, &place);
            let monk_oats = place.pops[CLERGY].stock[oats];
            let (peasant_barley, monk_barley) = (
                place.pops[PEASANT].stock[barley],
                place.pops[CLERGY].stock[barley],
            );
            exchange(&rules, &mut place);
            let label = format!("starter {starter}, over capacity {over_capacity}");
            assert_eq!(account_of(&place, house, PEASANT, oats), goal, "{label}");
            assert_eq!(
                place.pops[PEASANT].stock[barley],
                peasant_barley + 1,
                "{label}"
            );
            assert_eq!(place.pops[CLERGY].stock[barley], monk_barley - 1, "{label}");
            assert_eq!(place.pops[CLERGY].stock[oats], monk_oats + 1, "{label}");
            assert_eq!(account_of(&place, house, CLERGY, oats), 0, "{label}");
            // The storehouse's physical stock of oats is down by the bushel given, and the place's total is as it was.
            assert_eq!(place.buildings[house].stock[oats], goal, "{label}");
            assert_eq!(total(&rules, &place), everything, "{label}");
        }
    }
}
