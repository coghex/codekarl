//! Value and cargo fitting, spoken-for stock and animal bounds.

use super::*;
use ck_economy_consumption::fixtures::{dest_place, home_place, spare, want};

#[test]
fn when_it_cannot_have_all_it_wants_the_worth_it_can_pay_is_divided_among_the_goods_in_the_ratio_of_their_deficits()
 {
    let mut rules = rules();
    // The 3:1 allocation witness uses fish as a keeping trade commodity.
    let fish = good(&rules, "white_fish");
    rules.goods[fish].spoil_ppm = 0;
    rules.goods[fish].kcal = 1320;
    rules.goods[fish].base_price = 30;
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 500;
        }
    }
    // The peasant lacks 30 fish and 10 honey and can pay 12 barley, at one a unit everywhere: not enough for both. Honey is the
    // smaller bulk and would be bought first and in full; the worth is divided 3 to 1 instead.
    let mut home = home_place(&rules, "home", 30, 12);
    want(&rules, &mut home, PEASANT, "honey", 10);
    set_price(&rules, &mut home, "honey", 4);
    let mut dest = dest_place(&rules, "dest", 100, 100);
    spare(&rules, &mut dest, CLERGY, "honey", 100);
    set_price(&rules, &mut dest, "honey", 1);
    let mut state = world(vec![home, dest]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    let plan = plan_of(&state);
    let (fish, honey) = (good(&rules, "white_fish"), good(&rules, "honey"));
    assert_eq!(
        (plan.wanted[fish], plan.wanted[honey]),
        (9, 3),
        "12 of worth in the ratio 30 to 10"
    );
}

/// A destination whose monks hold all their fish in a private account in a storehouse, `fish` of it above their target.
fn storehouse_dest(rules: &Rules, id: &str, fish: u64, barley: u64) -> PlaceState {
    let mut dest = dest_place(rules, id, 0, barley);
    let house = storehouse(rules, &mut dest);
    let index = good(rules, "white_fish");
    let goal = std::mem::take(&mut dest.pops[CLERGY].stock[index]);
    account(&mut dest, house, CLERGY, index, goal + fish);
    dest
}

#[test]
fn goods_spoken_for_leave_what_a_place_would_offer_and_the_storehouse_accounts_still_balance() {
    let rules = rules();
    let fish = good(&rules, "white_fish");
    let mut dest = storehouse_dest(&rules, "dest", 30, 100);
    // What the monks keep for themselves, which no offer touches.
    let kept = {
        let bare = storehouse_dest(&rules, "dest", 0, 100);
        bare.buildings.iter().find_map(|building| {
            building
                .storehouse_accounts
                .as_ref()
                .map(|accounts| accounts.pops[CLERGY][fish])
        })
    }
    .unwrap();
    let (_, offered) = swap::place_totals(&rules, &dest).unwrap();
    assert_eq!(offered[fish], 30, "the monks offer their account's fish");
    // Twenty are spoken for: the offer falls by twenty, the account with the physical stock, and the market still accepts the copy.
    let mut spoken = vec![0; rules.goods.len()];
    spoken[fish] = 20;
    swap::take_spoken(&rules, &mut dest, &spoken).unwrap();
    let (_, offered) = swap::place_totals(&rules, &dest).unwrap();
    assert_eq!(offered[fish], 10);
    let house = dest
        .buildings
        .iter()
        .position(|building| building.storehouse_accounts.is_some())
        .unwrap();
    assert_eq!(
        dest.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[CLERGY][fish],
        kept + 10
    );
    assert_eq!(dest.buildings[house].stock[fish], kept + 10);
    // More than is on offer is spoken for in vain: nothing the place keeps is taken, and the offer is gone, not negative.
    spoken[fish] = 500;
    swap::take_spoken(&rules, &mut dest, &spoken).unwrap();
    let (_, offered) = swap::place_totals(&rules, &dest).unwrap();
    assert_eq!(offered[fish], 0);
    assert_eq!(
        dest.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[CLERGY][fish],
        kept,
        "what the monks keep for themselves is not touched"
    );
    assert_eq!(dest.buildings[house].stock[fish], kept);
}

#[test]
fn two_successive_looks_at_a_destination_that_offers_account_backed_stock_both_succeed_and_the_second_finds_less()
 {
    let mut rules = rules();
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 500;
        }
    }
    let mut home = home_place(&rules, "home", 40, 40);
    want(&rules, &mut home, THIRD, "white_fish", 40);
    spare(&rules, &mut home, THIRD, "barley", 40);
    home.trade
        .vehicles
        .push(Vehicle::given(&rules, (2, 0, THIRD), |_| true).unwrap());
    let mut state = world(vec![home, storehouse_dest(&rules, "rich", 50, 100)]);
    let mut ways = Table::default().both("home", "rich", vec![fixed(6)], vec![fixed(6)]);
    // The second look used to fail with "storehouse physical stock differs from its accounts" on the first trip's staged copy.
    look(&rules, &mut state, &mut ways, at(10, 2));
    let fish = good(&rules, "white_fish");
    let wanted = |pop: usize| {
        state.places[0]
            .trade
            .jobs
            .iter()
            .find(|job| job.pop as usize == pop)
            .and_then(|job| match &job.kind {
                JobKind::Trade { plan } => Some(plan.wanted[fish]),
                _ => None,
            })
            .or_else(|| {
                state.places[0]
                    .trade
                    .expeditions
                    .iter()
                    .find(|expedition| expedition.trader as usize == pop)
                    .map(|expedition| expedition.plan.wanted[fish])
            })
    };
    let (first, second) = (wanted(PEASANT).unwrap(), wanted(THIRD).unwrap());
    assert!(first > 0 && second > 0, "{first} {second}");
    assert!(
        first + second <= 50,
        "the second plans only what the first left: {first} + {second}"
    );
}

#[test]
fn live_animals_spoken_for_leave_the_herd_offer_and_the_given_up_jobs_offer() {
    // A farm of nine cattle with a standard of seven offers two. One head spoken for leaves one on offer, and what is spoken for beyond
    // what is offered takes nothing from the herd's standard. (The staged copy is where the book is read; the real place is untouched.)
    let rules = rules();
    let cattle = good(&rules, "cattle");
    let mut dest = dest_place(&rules, "dest", 0, 100);
    cattle_farm(&rules, &mut dest, 9, &[(CLERGY, 1)]);
    let untouched = dest.clone();
    let (_, offered) = swap::place_totals(&rules, &dest).unwrap();
    assert_eq!(offered[cattle], 2, "nine head over a standard of seven");
    let mut spoken = vec![0; rules.goods.len()];
    spoken[cattle] = 1;
    swap::take_spoken(&rules, &mut dest, &spoken).unwrap();
    let (_, offered) = swap::place_totals(&rules, &dest).unwrap();
    assert_eq!(offered[cattle], 1);
    spoken[cattle] = 5;
    swap::take_spoken(&rules, &mut dest, &spoken).unwrap();
    let (_, offered) = swap::place_totals(&rules, &dest).unwrap();
    assert_eq!(offered[cattle], 0);
    let farm = dest
        .buildings
        .iter()
        .position(|building| !building.herds.is_empty())
        .unwrap();
    assert_eq!(
        dest.buildings[farm].herds[0], 7,
        "the standard herd is kept"
    );
    // The animals a given-up job offers go the same way.
    let mut dest = untouched;
    dest.trade.jobs.push(Job {
        number: 1,
        pop: u32::try_from(CLERGY).unwrap(),
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: vec![0; rules.goods.len()],
        need_animals: Vec::new(),
        stock: vec![0; rules.goods.len()],
        animals: {
            let mut held = vec![0; rules.herd_species.len()];
            held[0] = 3;
            held
        },
        fleece: BTreeMap::default(),
        conditions: herd_condition::Conditions::default(),
        hands: None,
        given_up: Some(0),
    });
    let (_, offered) = swap::place_totals(&rules, &dest).unwrap();
    assert_eq!(
        offered[cattle], 5,
        "two from the herd and three from the job"
    );
    spoken[cattle] = 4;
    swap::take_spoken(&rules, &mut dest, &spoken).unwrap();
    let (_, offered) = swap::place_totals(&rules, &dest).unwrap();
    assert_eq!(offered[cattle], 1);
}

#[test]
fn a_departing_trader_s_cargo_and_supplies_leave_its_holding_before_the_visit_counts_them_aboard() {
    // The trader's holding at home is 50 barley, 20 of which travel as cargo, and 10 more of its own oats are the supplies. The visit adds
    // what it carries to what the pop holds, so the pop must hold only what stays behind: 30 and 0 (never 70 and 10, which would count the
    // cargo twice and hand the visitor the wealth tie-break it does not have).
    let rules = rules();
    let (barley, oats) = (good(&rules, "barley"), good(&rules, "oats"));
    let mut home = home_place(&rules, "home", 40, 0);
    home.pops[PEASANT].stock[barley] = 50;
    home.pops[PEASANT].stock[oats] = 10;
    let (mut cargo, mut supplies) = (vec![0; rules.goods.len()], vec![0; rules.goods.len()]);
    cargo[barley] = 20;
    supplies[oats] = 10;
    swap::stage_departure(&rules, &mut home, PEASANT, &cargo, &supplies).unwrap();
    assert_eq!(home.pops[PEASANT].stock[barley], 30);
    assert_eq!(home.pops[PEASANT].stock[oats], 0);
    // What the pop does not hold is not taken (a job that did not gather it all), and a storehouse account gives up its part with the
    // physical stock.
    let mut home = home_place(&rules, "home", 40, 0);
    home.pops[PEASANT].stock[barley] = 0;
    let house = storehouse(&rules, &mut home);
    account(&mut home, house, PEASANT, barley, 15);
    cargo[barley] = 20;
    swap::stage_departure(
        &rules,
        &mut home,
        PEASANT,
        &cargo,
        &vec![0; rules.goods.len()],
    )
    .unwrap();
    assert_eq!(
        home.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[PEASANT][barley],
        0
    );
    assert_eq!(home.buildings[house].stock[barley], 0);
    swap::place_totals(&rules, &home).expect("the accounts still balance");
}

#[test]
fn when_the_pack_binds_the_return_load_is_shared_among_the_wanted_goods_in_the_ratio_of_their_deficits_not_filled_in_order()
 {
    // On foot, a person's pack takes ten units of fish or honey (alike in weight and room): the trader lacks 30 fish and 10 honey and the
    // destination has plenty of both. The load is shared three to one in the ratio of the deficits, not eight of the first and none of
    // the second.
    let mut rules = rules_with(&[]);
    // Keep the two goods stable while testing the load split itself.
    let fish = good(&rules, "white_fish");
    rules.goods[fish].spoil_ppm = 0;
    rules.goods[fish].kcal = 1320;
    rules.goods[fish].base_price = 30;
    for item in &mut rules.goods {
        match item.id.as_str() {
            "white_fish" | "honey" => {
                item.weight_g = 1000;
                item.volume_ml = 2000;
            }
            "barley" => {
                item.weight_g = 100;
                item.volume_ml = 100;
            }
            _ => {}
        }
    }
    rules.expedition.foot_people = 1;
    let mut home = home_place(&rules, "home", 30, 40);
    set_price(&rules, &mut home, "white_fish", 40);
    set_price(&rules, &mut home, "honey", 40);
    want(&rules, &mut home, PEASANT, "honey", 10);
    let mut dest = dest_place(&rules, "dest", 100, 100);
    set_price(&rules, &mut dest, "honey", 1);
    spare(&rules, &mut dest, CLERGY, "honey", 100);
    let mut state = world(vec![home, dest]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    let plan = plan_of(&state);
    let (fish, honey) = (
        plan.wanted[good(&rules, "white_fish")],
        plan.wanted[good(&rules, "honey")],
    );
    assert!(
        fish > 0 && honey > 0,
        "both are carried: {fish} fish, {honey} honey"
    );
    assert!(
        fish > honey && fish <= 3 * honey + 3,
        "in the ratio of 30 to 10 deficits, in whole units: {fish} fish, {honey} honey"
    );
}

/// No bound on the sizes the sweep tries.
fn any_room(_: &[u64], _: usize) -> u64 {
    u64::MAX
}

#[test]
fn a_fitting_load_is_not_skipped_when_whole_units_move_value_to_a_lighter_good() {
    // Two goods of equal weight in the split, prices 1,000 and 2,000, 14 and 13 to be had, masses 10 and 1, room for 21. Worth 2,000
    // gives (2, 0) and fits, 3,000 gives (3, 0) and does not, 4,000 gives (2, 1) and fits again: halving stops at (2, 0), and the lighter
    // good is left behind. The search must give the load that fits and has the most: (2, 1).
    let price = |good: usize| [1000_u128, 2000][good];
    let mass = |units: &[u64]| 10 * units[0] + units[1];
    let fits = |units: &[u64]| mass(units) <= 21;
    let fitted = fit_shares(
        &[(0, 1_000_000), (1, 1_000_000)],
        &[14, 13],
        price,
        &any_room,
        &fits,
    );
    assert_eq!(fitted, [2, 1]);
    // The second case of review 4: prices 1,000 and 3,000, 41 and 99 to be had, masses 3 and 1, room for 12. The budget of 6,000 splits to
    // (3, 1) at mass 10; a search that stepped over that interval returned (4, 0). The load that grows by the smaller share of its weight
    // keeps both goods, reaches that split and then uses the room that is left: (3, 3), to which nothing can be added.
    let price = |good: usize| [1000_u128, 3000][good];
    let fits = |units: &[u64]| 3 * units[0] + units[1] <= 12;
    let fitted = fit_shares(
        &[(0, 1_000_000), (1, 1_000_000)],
        &[41, 99],
        price,
        &any_room,
        &fits,
    );
    assert_eq!(fitted, [3, 3]);
    assert!(!fits(&[4, 3]) && !fits(&[3, 4]), "nothing can be added");
    // Review 5: four identical packs, first-fit. Goods 0 to 2 at their limits of 3, 3 and 7, good 3 at its limit of 1 (three more aboard as
    // supplies): [3, 3, 3, 1] fits, [3, 3, 4, 1] does not, [3, 3, 5, 1] does again (the packing is not monotone). A good dropped after
    // one refused unit stops at 3; the load nothing can be added to has 5.
    let price = |good: usize| [2000_u128, 4000, 4000, 5000][good];
    let packing = |units: &[u64]| {
        units[0] <= 3 && units[1] <= 3 && units[3] <= 1 && matches!(units[2], 0..=3 | 5)
    };
    let weights = [(0, 1_u128), (1, 1), (2, 1), (3, 3)];
    assert_eq!(
        fit_shares(&weights, &[3, 3, 7, 1], price, &any_room, &packing),
        [3, 3, 5, 1]
    );
    // A load that fits whole is taken whole, and the share of an unequal split is kept where it fits.
    let price = |good: usize| [1000_u128, 2000][good];
    let mass = |units: &[u64]| 10 * units[0] + units[1];
    let fits = |units: &[u64]| mass(units) <= 21;
    assert_eq!(
        fit_shares(&[(0, 1), (1, 1)], &[1, 1], price, &any_room, &fits),
        [1, 1]
    );
}

#[test]
fn the_split_is_by_the_share_of_each_target_not_by_the_units_short() {
    // Worked example G (r5 3.5 item 3): 40 short of a target of 100 fish is a 40 % share, 200 short of 1,000 barley is 20 %: the fish
    // weigh twice the barley, though the barley is five times the units.
    let (fish, barley) = (share_weight(40, 100), share_weight(200, 1000));
    assert_eq!(fish, 2 * barley);
    // After a trip already coming brings 20 of the fish the shares are alike, and nothing about the units has changed.
    assert_eq!(share_weight(20, 100), barley);
    assert_eq!(
        share_weight(5, 0),
        share_weight(9, 0),
        "a good with no target counts whole"
    );
}

#[test]
fn the_payment_out_is_fitted_to_the_modes_of_the_way_out_and_the_return_to_those_of_the_way_home() {
    // A wagon carrying a currach goes out wholly by land and comes home wholly by water. On land the wagon has room for nine of the
    // heavy barley it pays with; on water the currach (carrying the wagon) has room for two. The payment is fitted to the way out, so it
    // is more than the water would hold, and the return (fish) is fitted to the way home, so it is what the water holds.
    let mut rules = rules_with(&["covered_wagon", "currach"]);
    rules.vehicles[0].carried_ml = Some(2_000_000);
    rules.vehicles[0].carries_g = 3_000_000;
    rules.vehicles[1].carries_g = 1_000_000;
    for item in &mut rules.goods {
        match item.id.as_str() {
            "barley" => {
                item.weight_g = 120_000;
                item.volume_ml = 1000;
            }
            "white_fish" => {
                item.weight_g = 10_000;
                item.volume_ml = 1000;
            }
            _ => {}
        }
    }
    let mut home = home_place(&rules, "home", 40, 40);
    // The supplies are oats, which are light, not the heavy barley, and a fish is worth the trip.
    set_price(&rules, &mut home, "barley", 5);
    set_price(&rules, &mut home, "white_fish", 400);
    home.trade
        .vehicles
        .push(Vehicle::given(&rules, (2, 1, peasant() as usize), |_| true).unwrap());
    let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
    state.trade.vehicles = 2;
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![water(6)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    let plan = the_job(&state, 0).expect("the trip is made");
    assert_eq!(plan.vehicles.len(), 2, "the wagon and the currach");
    assert!(plan.out.iter().all(|leg| leg.mode == Mode::Land));
    assert!(plan.back.iter().all(|leg| leg.mode == Mode::Water));
    let barley = plan.cargo[good(&rules, "barley")];
    assert!(
        barley > 2,
        "{barley} barley out: more than the water would hold"
    );
}

#[test]
fn four_identical_foot_packs_with_the_real_packer_take_the_load_a_refused_unit_did_not_end() {
    // Review 5 through the real `assign_leg`: four people on foot, each pack 21 litres and 14 kg; four goods of (5 L, 1 kg), (6 L, 1 kg),
    // (7 L, 1 kg) and (1 L, 6 kg), and three units of the last aboard as supplies. First-fit takes [3, 3, 3, 1], refuses [3, 3, 4, 1] and
    // takes [3, 3, 5, 1]: the fill goes on past the refusal.
    let mut rules = rules_with(&[]);
    rules.expedition.pack_g = 14_000;
    rules.expedition.pack_ml = 21_000;
    let goods = ["oats", "barley", "white_fish", "honey"].map(|id| good(&rules, id));
    for (index, (volume, weight)) in [(5000, 1000), (6000, 1000), (7000, 1000), (1000, 6000)]
        .into_iter()
        .enumerate()
    {
        rules.goods[goods[index]].volume_ml = volume;
        rules.goods[goods[index]].weight_g = weight;
    }
    let load = |units: [u64; 4]| {
        let mut load = vec![0_u64; rules.goods.len()];
        for (index, count) in units.into_iter().enumerate() {
            load[goods[index]] = count;
        }
        load
    };
    let mut supplies = vec![0_u64; rules.goods.len()];
    supplies[goods[3]] = 3;
    let fits = |trial: &[u64]| {
        let mut four = [0_u64; 4];
        for (index, slot) in four.iter_mut().enumerate() {
            *slot = trial[goods[index]];
        }
        expedition::assign_leg(&rules, &[], 4, &load(four), &supplies, Mode::Land).is_some()
    };
    let fits4 = |units: [u64; 4]| fits(&load(units));
    assert!(fits4([3, 3, 3, 1]));
    assert!(
        !fits4([3, 3, 4, 1]),
        "first-fit refuses one more of the third good"
    );
    assert!(fits4([3, 3, 5, 1]), "and takes two more");
    let price = |good: usize| [2000_u128, 4000, 4000, 5000][good];
    // The chooser works over the four goods as indices 0 to 3.
    let packing = |units: &[u64]| fits4([units[0], units[1], units[2], units[3]]);
    let fitted = fit_shares(
        &[(0, 1), (1, 1), (2, 1), (3, 3)],
        &[3, 3, 7, 1],
        price,
        &any_room,
        &packing,
    );
    assert_eq!(fitted, [3, 3, 5, 1]);
}

#[test]
fn a_good_no_pack_can_hold_has_no_sizes_to_try_however_much_the_market_has() {
    // One shipped hardwood load on foot is heavier than a pack can hold: the bound is zero for any amount the market has to give, so the
    // fill never repacks 100,000 sizes of it; and the bound of a good that fits is what the carriers hold (a cart's room, the packs').
    let rules = rules();
    let hardwood = good(&rules, "hardwood");
    assert!(
        rules.goods[hardwood].weight_g > rules.expedition.pack_g,
        "the load is heavier than a pack"
    );
    assert_eq!(carrier_bound(&rules, &[], 4, hardwood, Mode::Land), 0);
    assert_eq!(carrier_bound(&rules, &[], 4, hardwood, Mode::Water), 0);
    let oats = good(&rules, "oats");
    let per_pack = (u128::from(rules.expedition.pack_g) / u128::from(rules.goods[oats].weight_g))
        .min(u128::from(rules.expedition.pack_ml) / u128::from(rules.goods[oats].volume_ml));
    assert_eq!(
        u128::from(carrier_bound(&rules, &[], 4, oats, Mode::Land)),
        4 * per_pack
    );
    // With a cart the carriers are the cart: its room, not the market's, is the most.
    let rules = rules_with(&["hand_cart"]);
    let cart = 0;
    let vehicles = [ExpeditionVehicle {
        number: 1,
        kind: u32::try_from(cart).unwrap(),
        worn_hours: ratio(0, 1),
    }];
    let bound = carrier_bound(&rules, &vehicles, 1, oats, Mode::Land);
    assert!(bound > 0 && bound < MOST_UNITS, "{bound}");
    assert_eq!(carrier_bound(&rules, &vehicles, 1, oats, Mode::Water), 0);
}

#[test]
fn a_look_plans_from_the_traders_own_shortfall_not_from_what_its_market_budget_funds() {
    // Review 6 (designer-7 on CK-445): the trader lacks 40 fish against its own target. What the market funds of that want (from the value
    // of what it has to spare) is another thing and does not limit the trip, nor does a waiting job's lack of the same fish take the
    // household's want away.
    let rules = rules();
    let fish = good(&rules, "white_fish");
    let mut home = home_place(&rules, "home", 40, 40);
    assert_eq!(
        swap::trader_view(&rules, &home, PEASANT).unwrap().deficit[fish],
        40
    );
    // Almost nothing to spare, so the market would fund little of the want.
    home.pops[PEASANT].stock[good(&rules, "barley")] -= 39;
    assert_eq!(
        swap::trader_view(&rules, &home, PEASANT).unwrap().deficit[fish],
        40
    );
    // A waiting job of the pop lacks five fish: the household's want of fish is still the 40, the job's five its own.
    let mut need = vec![0; rules.goods.len()];
    need[fish] = 5;
    home.trade.jobs.push(Job {
        number: 1,
        pop: peasant(),
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: need,
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        conditions: herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    });
    assert_eq!(
        swap::trader_view(&rules, &home, PEASANT).unwrap().deficit[fish],
        40
    );
}

#[test]
fn a_waiting_ox_carts_draught_cattle_are_the_jobs_want_not_the_traders_deficit_or_target() {
    // Review 7: a real ox-cart build order that lacks one head of cattle, for a pop that owns no herds. The cattle are the job's own want
    // (the exchange funds it), so the look's cattle deficit and share target stay what the pop's own herd position makes them, as the
    // fish case keeps the household's own.
    let rules = rules();
    let (cattle, fish) = (good(&rules, "cattle"), good(&rules, "white_fish"));
    let species = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    let mut home = home_place(&rules, "home", 40, 40);
    let before = swap::trader_view(&rules, &home, PEASANT).unwrap();
    assert_eq!((before.deficit[cattle], before.target[cattle]), (0, 0));
    let mut need_animals = vec![0; rules.herd_species.len()];
    need_animals[species] = 1;
    home.trade.jobs.push(Job {
        number: 1,
        pop: peasant(),
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: vec![0; rules.goods.len()],
        need_animals,
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        conditions: herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    });
    let (_, job_animals) = trade::lacks(&rules, &home);
    assert_eq!(job_animals[PEASANT][species], 1, "the order lacks the head");
    let after = swap::trader_view(&rules, &home, PEASANT).unwrap();
    assert_eq!(
        (after.deficit[cattle], after.target[cattle]),
        (0, 0),
        "the build's draught animal is no want of the trader's own herd"
    );
    assert_eq!(after.deficit[fish], 40, "the fish case is as it was");
    assert_eq!(after.deficit, before.deficit);
    assert_eq!(after.target, before.target);
}

#[test]
fn live_animals_are_bounded_by_the_drovers_on_land_and_the_room_aboard_on_water() {
    // Review 7: a high-stock market of cattle made the fill ask the packer about 100,001 sizes although 20 head fit. The bound of a live
    // good is what the real packer allows: one drover for every `animals_per_drover` of the people left after the moving vehicles' fewest
    // crews, and on water what the boats hold of the species' space aboard. It is the largest load the packer accepts, for every species.
    let rules = rules();
    let none = vec![0; rules.goods.len()];
    let packs = |rules: &Rules, vehicles: &[ExpeditionVehicle], people, good, units, mode| {
        let mut cargo = vec![0; rules.goods.len()];
        cargo[good] = units;
        expedition::assign_leg(rules, vehicles, people, &cargo, &none, mode).is_some()
    };
    let largest = |rules: &Rules, vehicles: &[ExpeditionVehicle], people, good, mode| {
        (0..=MOST_UNITS.min(400))
            .take_while(|units| packs(rules, vehicles, people, good, *units, mode))
            .last()
            .unwrap()
    };
    let cattle = good(&rules, "cattle");
    // One person on foot drives 20 head and no more.
    let per = rules.expedition.animals_per_drover;
    assert_eq!(carrier_bound(&rules, &[], 1, cattle, Mode::Land), per);
    assert!(packs(&rules, &[], 1, cattle, per, Mode::Land));
    assert!(!packs(&rules, &[], 1, cattle, per + 1, Mode::Land));
    assert_eq!(carrier_bound(&rules, &[], 3, cattle, Mode::Land), 3 * per);
    assert_eq!(carrier_bound(&rules, &[], 3, cattle, Mode::Water), 0);
    // Two people with an ox-cart: the cart takes its fewest crew first, one person drives.
    let cart = [ExpeditionVehicle {
        number: 1,
        kind: 0,
        worn_hours: ratio(0, 1),
    }];
    assert_eq!(carrier_bound(&rules, &cart, 2, cattle, Mode::Land), per);
    assert!(packs(&rules, &cart, 2, cattle, per, Mode::Land));
    assert!(!packs(&rules, &cart, 2, cattle, per + 1, Mode::Land));
    // Every species, on land with a few people and aboard a currach: the bound is exactly the most the packer accepts.
    let boats = rules_with(&["currach"]);
    let boat = [ExpeditionVehicle {
        number: 1,
        kind: 0,
        worn_hours: ratio(0, 1),
    }];
    for name in ["cattle", "sheep", "pigs"] {
        let animal = good(&boats, name);
        for people in [1, 2, 5] {
            assert_eq!(
                carrier_bound(&boats, &[], people, animal, Mode::Land),
                largest(&boats, &[], people, animal, Mode::Land).min(400),
                "{name} on foot, {people} people"
            );
        }
        let aboard = carrier_bound(&boats, &boat, 4, animal, Mode::Water);
        assert!(aboard < MOST_UNITS, "{name} aboard: {aboard}");
        assert_eq!(
            aboard,
            largest(&boats, &boat, 4, animal, Mode::Water),
            "{name} aboard a currach"
        );
    }
}

#[test]
fn a_trip_is_planned_whatever_the_base_price_that_funds_the_market_budget() {
    // The same stocks, quotes and shortfall of 40 fish, with the barley's base price (what the market values a pop's spare at when it
    // funds wants) changed: the look still plans the trip, paid in the barley it takes (a barter trip is not limited by the home budget).
    let planned = |base: u64| {
        let mut rules = rules();
        for item in &mut rules.goods {
            if item.id == "barley" {
                item.base_price = base;
            }
        }
        let mut state = world(vec![
            home_place(&rules, "home", 40, 40),
            dest_place(&rules, "dest", 100, 100),
        ]);
        let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
        look(&rules, &mut state, &mut ways, at(10, 2));
        the_job(&state, 0).is_some()
    };
    assert!(planned(1));
    assert!(planned(5));
    assert!(planned(100));
}
