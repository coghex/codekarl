//! What a trader takes out and what it eats on the way (CK-683, CK-702).

use super::*;
use crate::expedition::Delays;
use crate::fixtures::{CLERGY, PEASANT, good, rules_with, seed_planning_cells, set_price, world};
use ck_economy_consumption::fixtures::{dest_place, home_place, settle_the_rest, spare, want};

pub(super) const ON_FOOT: Shape = Shape {
    land: None,
    boat: None,
    crew: Crew::Foot(1),
    boat_only: false,
    out_only: None,
    back_only: None,
};
pub(super) const WITH_CART: Shape = Shape {
    land: Some(Held {
        kind: 0,
        number: Some(1),
    }),
    crew: Crew::Full,
    ..ON_FOOT
};

/// Hands `run` the peasant's look from the first place to the second. Each way asked for takes the hours that `hours` gives next.
pub(super) fn look<R>(
    rules: &Rules,
    state: &EconomyState,
    wants: &[Want],
    hours: &mut dyn FnMut() -> u64,
    run: impl FnOnce(&mut Evaluation<'_, '_, '_>) -> R,
) -> R {
    let (dest_want, _) = swap::place_totals(rules, &state.places[1]).unwrap();
    let view = swap::trader_view(rules, &state.places[0], PEASANT).unwrap();
    look_with(rules, state, &view, wants, &dest_want, hours, run)
}

/// The same with the trader seeing itself as `view` and the destination wanting `dest_want`.
pub(super) fn look_with<R>(
    rules: &Rules,
    state: &EconomyState,
    view: &swap::TraderView,
    wants: &[Want],
    dest_want: &[u128],
    hours: &mut dyn FnMut() -> u64,
    run: impl FnOnce(&mut Evaluation<'_, '_, '_>) -> R,
) -> R {
    let (_, dest_spare) = swap::place_totals(rules, &state.places[1]).unwrap();
    let home = CachedPlace::build(rules, state, 0).unwrap();
    let destination = CachedPlace::build(rules, state, 1).unwrap();
    let mut journey = |_: &str, _: &str, _: &Party, _: Modes, _: Way| {
        Ok(Some(Journey {
            legs: vec![Leg {
                tide: None,
                mode: Mode::Land,
                terms: Vec::new(),
                fixed: whole(hours()),
                delays: Delays::Along,
                key: [0; 4],
                along: Vec::new(),
                path: Vec::new(),
            }],
            arrival: [0, 0],
        }))
    };
    let market = swap::HouseholdMarket {
        want: dest_want.to_vec(),
        surplus: dest_spare,
    };
    let mut evaluation = Evaluation {
        input: LookInputs {
            rules,
            state,
            now: 0,
            opening: false,
            home: 0,
            pop: PEASANT,
            limit: 100,
            view,
            wants,
            cargo_goods: &cargo_goods(rules, view),
            available: None,
            makeable: None,
            home_snapshot: &home.snapshot,
            home_entry: &home,
            own_food_parties: &BTreeMap::new(),
        },
        journey: &mut journey,
        observer: &mut (),
        destination: 1,
        sellers: &[&market],
        offer: &market.surplus,
        spoken: &vec![0; rules.goods.len()],
        orders: destination.snapshot.funded_orders(),
        food_parties: BTreeMap::new(),
        outbound_ages: BTreeMap::new(),
    };
    run(&mut evaluation)
}

/// A cart that carries 30, barley that weighs 1 and casks of fish that weigh 10: three casks come home.
pub(super) fn cask_trade(casks: u64) -> (Rules, EconomyState, Vec<Want>) {
    let mut rules = rules_with(&["hand_cart"]);
    for item in &mut rules.goods {
        item.weight_g = 1;
        item.volume_ml = 1;
        item.spoil_ppm = 0;
    }
    rules.vehicles[0].carries_g = 30;
    rules.vehicles[0].carries_ml = 30;
    let bulky = good(&rules, "white_fish");
    rules.goods[bulky].weight_g = 10;
    rules.goods[bulky].volume_ml = 10;
    let mut home = home_place(&rules, "home", 20, 60);
    let mut dest = dest_place(&rules, "dest", 40_000, 60);
    for (place, casks) in [(&mut home, 40), (&mut dest, 2)] {
        place.prices_milli.fill(1000);
        set_price(&rules, place, "white_fish", casks);
        settle_the_rest(&rules, place, &[]);
    }
    want(&rules, &mut home, PEASANT, "white_fish", 20);
    spare(&rules, &mut home, PEASANT, "barley", 60);
    // The monks may order barley only up to what their spare fish is worth.
    spare(&rules, &mut dest, CLERGY, "white_fish", 40_000);
    want(&rules, &mut dest, CLERGY, "barley", 60);
    let state = world(vec![home, dest]);
    let wants = vec![Want {
        good: bulky,
        deficit: casks.into(),
        tier: 0,
        share_pm: 1000,
    }];
    (rules, state, wants)
}

/// What `casks` at 2 take out in barley at 1: their worth, the allowance for the loss in the swap and the unit that rounds up.
pub(super) fn barley_for(rules: &Rules, casks: u64) -> u64 {
    let loss = i128::from(rules.swap_loss_limit_pm);
    let cap = i128::from(casks) * 2000 * 1000 / (1000 - loss);
    u64::try_from(cap / 1000 + 1).unwrap()
}

/// The best plan of the cart for its wants: the casks it goes for, the barley it takes out, and what it gains.
fn plan_for(casks: u64) -> (u64, u64, i128) {
    best_plan(&cask_trade(casks))
}

pub(super) fn best_plan(
    (rules, state, wants): &(Rules, EconomyState, Vec<Want>),
) -> (u64, u64, i128) {
    let parties = BTreeMap::from([(WITH_CART.party(rules), vec!["dest".to_owned()])]);
    let worked = look(rules, state, wants, &mut || 2, |evaluation| {
        evaluation.cheapest(&[WITH_CART], &parties)
    });
    let Worked { plan, gain, .. } = worked.unwrap().unwrap();
    let barley = plan.cargo[good(rules, "barley")];
    (plan.wanted[wants[0].good], barley, gain)
}

#[test]
fn ck683_the_cargo_covers_only_what_comes_home() {
    let (rules, _, _) = cask_trade(20);
    let some = plan_for(2);
    assert_eq!((some.0, some.1), (2, barley_for(&rules, 2)));
    let full = plan_for(3);
    assert_eq!((full.0, full.1), (3, barley_for(&rules, 3)));
    // Seventeen more that do not fit change nothing in the load, though each cask is worth more to a trader who lacks more.
    let more = plan_for(20);
    assert_eq!((more.0, more.1), (full.0, full.1));
}

#[test]
fn ck702_a_dear_good_does_not_raise_the_cargo() {
    let mut trade = cask_trade(20);
    set_price(&trade.0, &mut trade.1.places[1], "hides", 6000);
    let (casks, barley, _) = best_plan(&trade);
    assert_eq!((casks, barley), (3, barley_for(&trade.0, 3)));
    // The cart holds much more of the barley that the trader has to spare.
    assert!(barley < trade.0.vehicles[0].carries_g);
}

#[test]
fn ck683_a_wanted_good_without_room_does_not_go_out() {
    let (mut rules, mut state, mut wants) = cask_trade(20);
    let (bulky, hides) = (wants[0].good, good(&rules, "hides"));
    // A hide fits the empty cart and not beside a cask, and the casks are wanted more.
    rules.goods[hides].weight_g = 25;
    set_price(&rules, &mut state.places[0], "hides", 50);
    spare(&rules, &mut state.places[0], PEASANT, "hides", 2);
    wants[0].deficit = 1_000_000_000_000;
    wants.push(Want {
        good: hides,
        deficit: 1,
        tier: 0,
        share_pm: 1,
    });
    let nothing = vec![0; rules.goods.len()];
    let mut dest_want = swap::place_totals(&rules, &state.places[1]).unwrap().0;
    dest_want[hides] = 2;
    let view = swap::trader_view(&rules, &state.places[0], PEASANT).unwrap();
    let out = |wanted: &[u64]| {
        look_with(
            &rules,
            &state,
            &view,
            &wants,
            &dest_want,
            &mut || 2,
            |evaluation| {
                let vehicles = WITH_CART.vehicles();
                let settled = evaluation.settle(&WITH_CART, &vehicles, 1, wanted, &nothing, 1);
                settled.unwrap().unwrap().cargo
            },
        )
    };
    let mut wanted = nothing.clone();
    wanted[bulky] = 20;
    assert_eq!(out(&wanted)[hides], 1);
    wanted[hides] = 1;
    let cargo = out(&wanted);
    assert_eq!(cargo[hides], 0);
    assert_eq!(cargo[good(&rules, "barley")], barley_for(&rules, 3));
}

/// What the walker eats at a supper.
const SUPPER: u64 = 3411;

/// A walker who eats one unit of any food at a supper. Peas cost least, then the fish that spoils, then oats, where a case allows them.
fn walker(peas_weigh: u32, fish: bool, pack: u32) -> (Rules, EconomyState) {
    let mut rules = rules_with(&["hand_cart"]);
    rules.food_energy.basal_pm = 1000;
    rules.food_energy.basal[1] = [[0, 3411]; 2];
    rules.food_energy.expedition_met = 1;
    rules.expedition.pack_g = pack.into();
    rules.expedition.pack_ml = pack.into();
    let home = home_place(&rules, "home", 8, 8);
    let dest = dest_place(&rules, "dest", 30, 50);
    let mut state = world(vec![home, dest]);
    seed_planning_cells(&mut state);
    for item in &mut rules.goods {
        item.kcal = 0;
        item.spoil_ppm = 0;
        item.weight_g = 1;
        item.volume_ml = 1;
    }
    for (id, cost) in [("peas_beans", 1), ("white_fish", 2), ("oats", 3)] {
        if id != "white_fish" || fish {
            let food = good(&rules, id);
            rules.goods[food].kcal = SUPPER;
        }
        set_price(&rules, &mut state.places[0], id, cost);
    }
    let (peas, fresh) = (good(&rules, "peas_beans"), good(&rules, "white_fish"));
    rules.goods[peas].weight_g = peas_weigh.into();
    rules.goods[fresh].spoil_ppm = 300_000;
    (rules, state)
}

/// The supplies of a trip of the walker with `suppers` suppers, by the goods it takes.
fn food_for(rules: &Rules, state: &EconomyState, suppers: u64) -> Option<Vec<(String, u64)>> {
    let nothing = vec![0; rules.goods.len()];
    look(rules, state, &[], &mut || 2, |evaluation| {
        let timing = evaluation
            .timing(
                &ON_FOOT,
                &[],
                1,
                &nothing,
                (&nothing, suppers + 1),
                &nothing,
            )
            .unwrap()
            .unwrap();
        assert_eq!(evaluation.meal_suppers(&timing), suppers);
        evaluation.supplies_for(&timing, &ON_FOOT, &[], 1)
    })
    .map(|supplies| {
        let taken = supplies.units.iter().zip(&rules.goods);
        taken
            .filter(|(units, _)| **units > 0)
            .map(|(units, item)| (item.id.clone(), *units))
            .collect()
    })
}

#[test]
fn ck683_the_walker_takes_the_cheapest_food_that_the_pack_holds() {
    // Peas that are too heavy, and oats that fit.
    let (rules, state) = walker(81, false, 80);
    assert_eq!(food_for(&rules, &state, 1), Some(vec![("oats".into(), 1)]));
    // Peas that fit are taken as before.
    let (rules, state) = walker(40, false, 80);
    let peas = ("peas_beans".to_owned(), 2);
    assert_eq!(food_for(&rules, &state, 2), Some(vec![peas]));
    // Nothing fits.
    let (rules, state) = walker(81, false, 4);
    assert_eq!(food_for(&rules, &state, 5), None);
}

#[test]
fn ck683_fish_is_taken_only_if_enough_of_it_lasts_and_fits() {
    let fed = |rules: &Rules, units| {
        let fish = &rules.goods[good(rules, "white_fish")];
        crate::food_expedition::fresh_supplies_feed(fish, units, 0, 5 * 24 + 13, SUPPER).unwrap()
    };
    let (rules, state) = walker(81, true, 80);
    let needed = (5..80).find(|&units| fed(&rules, units)).unwrap();
    assert!(needed > 5);
    // More than the plain count, and the pack holds it.
    let fish = ("white_fish".to_owned(), needed);
    assert_eq!(food_for(&rules, &state, 5), Some(vec![fish]));
    // The plain count of five fits, but it spoils before the last supper, and enough to last does not fit.
    let (rules, state) = walker(81, true, u32::try_from(needed - 1).unwrap());
    assert_eq!(food_for(&rules, &state, 5), Some(vec![("oats".into(), 5)]));
}

#[test]
fn ck683_a_trip_without_a_supper_takes_only_what_the_cart_wears() {
    let (mut rules, state) = walker(1, false, 80);
    rules.expedition.wear_hours = 1;
    let nothing = vec![0; rules.goods.len()];
    let supplies = look(&rules, &state, &[], &mut || 2, |evaluation| {
        let vehicles = WITH_CART.vehicles();
        let timing = evaluation
            .timing(&WITH_CART, &vehicles, 1, &nothing, (&nothing, 1), &nothing)
            .unwrap()
            .unwrap();
        assert_eq!(evaluation.meal_suppers(&timing), 0);
        evaluation.supplies_for(&timing, &WITH_CART, &vehicles, 1)
    });
    let supplies = supplies.map(|supplies| (supplies.units, supplies.food));
    let mut worn = nothing;
    worn[good(&rules, "hardwood")] = 4;
    assert_eq!(supplies, Some((worn, None)));
}

#[test]
fn ck683_the_food_is_chosen_again_when_the_trip_gets_longer() {
    // Two days of peas fit the pack and three do not. The first timing has two suppers, the later ones three.
    let (rules, state) = walker(40, false, 80);
    let nothing = vec![0; rules.goods.len()];
    let mut asked = 0;
    let mut hours = || {
        asked += 1;
        if asked <= 2 { 2 } else { 20 }
    };
    let (supplies, suppers) = look(&rules, &state, &[], &mut hours, |evaluation| {
        let settled = evaluation
            .settle(&ON_FOOT, &[], 1, &nothing, &nothing, 2)
            .unwrap()
            .unwrap();
        (
            settled.supplies.units,
            evaluation.meal_suppers(&settled.timing),
        )
    });
    let mut oats = nothing;
    oats[good(&rules, "oats")] = suppers;
    assert!(suppers > 2);
    assert_eq!(supplies, oats);
}

#[test]
fn ck731_a_trip_is_charged_for_the_food_it_eats_and_for_all_of_a_food_that_does_not_keep() {
    // What a cart that wears four wood packs for these suppers, and what the food of it costs.
    let packed = |rules: &Rules, state: &EconomyState, suppers: u64| {
        let nothing = vec![0; rules.goods.len()];
        let supplies = look(rules, state, &[], &mut || 2, |evaluation| {
            let vehicles = WITH_CART.vehicles();
            let trade = (&nothing[..], suppers + 1);
            let timing = evaluation
                .timing(&WITH_CART, &vehicles, 1, &nothing, trade, &nothing)
                .unwrap()
                .unwrap();
            assert_eq!(evaluation.meal_suppers(&timing), suppers);
            evaluation.supplies_for(&timing, &WITH_CART, &vehicles, 1)
        })
        .unwrap();
        let home = &state.places[0];
        let wood = good(rules, "hardwood");
        let wear = u128::from(supplies.units[wood]) * price(home, wood);
        assert!(wear > 0);
        let cost = supplies.cost(rules, home, (SUPPER * suppers).into());
        let food = supplies.food.unwrap();
        (food, cost - i128::try_from(wear).unwrap())
    };
    // Peas at 1,000 thousandths: 3,411 of the 7,000 kcal of the one unit are eaten, 487.3 thousandths' worth. They spoil as slowly
    // as the shipped grain, so none is packed against it.
    let (mut rules, state) = walker(1, false, 80);
    rules.expedition.wear_hours = 1;
    let peas = good(&rules, "peas_beans");
    rules.goods[peas].kcal = 7000;
    for spoil_ppm in [0, 141] {
        rules.goods[peas].spoil_ppm = spoil_ppm;
        let (food, cost) = packed(&rules, &state, 1);
        assert_eq!((food.good, food.units, food.keeps), (peas, 1, true));
        assert_eq!(cost, 488);
    }
    // Fish at 2,000 for five suppers of a unit each: more than five are packed, for some spoil, and all are charged.
    let (mut rules, state) = walker(1, true, 80);
    rules.expedition.wear_hours = 1;
    rules.goods[peas].kcal = 0;
    let (food, cost) = packed(&rules, &state, 5);
    assert_eq!((food.good, food.keeps), (good(&rules, "white_fish"), false));
    assert!(food.units > 5);
    assert_eq!(cost, i128::from(food.units) * 2000);
}

#[test]
fn ck731_a_trip_that_would_lose_by_the_food_it_brings_home_is_made() {
    // Two casks, eight hours each way: one supper, from a great sack of oats, the cheapest food for its hunger.
    let (mut rules, mut state, wants) = cask_trade(2);
    let oats = good(&rules, "oats");
    rules.goods[oats].kcal = 100_000_000;
    for place in &mut state.places {
        settle_the_rest(&rules, place, &[]);
    }
    let [home, dest] = &mut state.places[..] else {
        panic!("two places");
    };
    want(&rules, home, PEASANT, "white_fish", 20);
    spare(&rules, home, PEASANT, "barley", 60);
    spare(&rules, dest, CLERGY, "white_fish", 40_000);
    want(&rules, dest, CLERGY, "barley", 60);
    let gain = |state: &EconomyState| {
        let parties = BTreeMap::from([(WITH_CART.party(&rules), vec!["dest".to_owned()])]);
        let worked = look(&rules, state, &wants, &mut || 8, |evaluation| {
            evaluation.cheapest(&[WITH_CART], &parties)
        });
        let Worked { plan, gain, .. } = worked.unwrap().expect("a plan that gains");
        assert_eq!(plan.supplies[oats], 1);
        assert!((1..100_000).contains(&plan.planned_food_kcal));
        gain
    };
    let cheap = gain(&state);
    // Now the sack is worth more than the whole trip gains, but nine tenths of it and more come home.
    let sack = u64::try_from(cheap / 1000).unwrap() + 2;
    set_price(&rules, &mut state.places[0], "oats", sack);
    let dear = gain(&state);
    assert!(dear > 0 && dear < cheap);
}

#[test]
fn a_boat_packs_its_wear_by_the_hours_of_its_own_kind() {
    let (mut rules, state) = walker(1, false, 80);
    let boats = crate::fixtures::shipped().vehicles.into_iter();
    rules
        .vehicles
        .extend(boats.filter(|kind| kind.water.is_some()));
    let nothing = vec![0; rules.goods.len()];
    for (id, wear, hours, packed) in [
        ("currach", "hides", 2_879, 0),
        ("currach", "hides", 2_880, 1),
        ("simple_barge", "hardwood", 719, 0),
        ("simple_barge", "hardwood", 720, 1),
    ] {
        let boat = ExpeditionVehicle {
            number: 1,
            kind: u32::try_from(
                rules
                    .vehicles
                    .iter()
                    .position(|kind| kind.id == id)
                    .unwrap(),
            )
            .unwrap(),
            worn_hours: whole(0),
        };
        let cart = WITH_CART.vehicles();
        let supplies = look(&rules, &state, &[], &mut || 2, |evaluation| {
            let mut timing = evaluation
                .timing(&WITH_CART, &cart, 1, &nothing, (&nothing, 1), &nothing)
                .unwrap()
                .unwrap();
            timing.water = whole(hours);
            evaluation.supplies_for(&timing, &WITH_CART, &[boat], 1)
        });
        assert_eq!(
            supplies.unwrap().units[good(&rules, wear)],
            packed,
            "{id} {hours}"
        );
    }
}
