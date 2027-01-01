use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::expedition::{Delays, room_for_more};
use crate::fixtures::{
    CLERGY, PEASANT, dest_place, good, home_place, rules_with, seed_planning_cells, spare, world,
};
use crate::home_goods::HomeParts;
use crate::swap_tests::{account, add_building, own, storehouse};

/// Where the monks' units of each good come from when so many are drawn.
fn drawn_from(place: &PlaceState, units: &[u64]) -> Vec<HomeParts> {
    let kept = crate::food_plan::Kept::default();
    let of = |(good, &units)| HomeParts::of(place, None, CLERGY, good, units, &kept).unwrap();
    units.iter().enumerate().map(of).collect()
}

fn leg(mode: Mode, hours: u64) -> Leg {
    Leg {
        tide: None,
        mode,
        terms: Vec::new(),
        fixed: whole(hours),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    }
}

fn plan(rules: &Rules, destination: usize) -> Plan {
    Plan {
        destination: trade::convert(destination),
        out: Vec::new(),
        back: Vec::new(),
        market_days: 1,
        back_load: None,
        planning_food: crate::food_expedition::FoodRoster::default(),
        planned_food_kcal: 0,
        vehicles: Vec::new(),
        people: vec![(trade::convert(PEASANT), 1)],
        cargo: vec![0; rules.goods.len()],
        wanted: vec![0; rules.goods.len()],
        supplies: vec![0; rules.goods.len()],
        arrival: None,
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Each generated load checks the reference, the real fit and its carrier bound together."
)]
fn generated_return_loads_match_the_original_packing_with_the_real_carriers() {
    let rules = rules_with(&["ox_cart", "covered_wagon", "simple_barge", "currach"]);
    let vehicle = |id: &str, number| ExpeditionVehicle {
        number,
        kind: trade::convert(
            rules
                .vehicles
                .iter()
                .position(|kind| kind.id == id)
                .unwrap(),
        ),
        worn_hours: whole(0),
    };
    let barley = good(&rules, "barley");
    let fish = good(&rules, "white_fish");
    let cattle = good(&rules, "cattle");
    let goods = rules.goods.len();
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let bulk: Vec<_> = rules.goods.iter().map(|good| good.volume_ml).collect();
    let mut whole_fit = false;
    let mut partial_fit = false;
    let mut no_fit = false;
    for (mode, vehicles, people) in [
        (Mode::Land, vec![], 2),
        (
            Mode::Land,
            vec![vehicle("covered_wagon", 1), vehicle("currach", 2)],
            5,
        ),
        (
            Mode::Water,
            vec![vehicle("ox_cart", 1), vehicle("simple_barge", 2)],
            5,
        ),
    ] {
        let legs = [leg(mode, 2), leg(mode, 3), leg(mode, 1)];
        let bounds: Vec<_> = (0..goods)
            .map(|good| carrier_bound(&rules, &vehicles, people, good, mode))
            .collect();
        let mut supplies = vec![0; goods];
        supplies[fish] = 1;
        let empty = vec![0; goods];
        let base = assign_leg(&rules, &vehicles, people, &empty, &supplies, mode).unwrap();
        assert_eq!(base.carried.len(), usize::from(!vehicles.is_empty()));
        let mut animal = empty.clone();
        animal[cattle] = 1;
        let animal_load = assign_leg(&rules, &vehicles, people, &animal, &supplies, mode).unwrap();
        assert_eq!(animal_load.driven.len(), usize::from(mode == Mode::Land));
        if mode == Mode::Water {
            assert_ne!(animal_load.loads, base.loads);
        } else {
            assert_eq!(
                room_for_more(&rules, &vehicles, people, &empty, &supplies, mode, cattle),
                u64::MAX
            );
        }
        // The generated amounts straddle each good's capacity, including cargo
        // that all sold and purchases that already leave no room for a good.
        let amounts = |good: usize| [0, 1, bounds[good].saturating_add(3)];
        for barley_units in amounts(barley) {
            for fish_units in amounts(fish) {
                for cattle_units in amounts(cattle) {
                    for sold in [false, true] {
                        let mut received = empty.clone();
                        received[fish] = fish_units / 2;
                        let mut cargo = empty.clone();
                        cargo[barley] = barley_units;
                        cargo[fish] = fish_units;
                        cargo[cattle] = cattle_units;
                        let given = if sold { &cargo } else { &empty };
                        let fits = |trial: &[u64]| {
                            assign_leg(&rules, &vehicles, people, trial, &supplies, mode).is_some()
                        };
                        let expected = forecast::pack_reference(
                            &received, &cargo, given, &prices, &bulk, &bounds, fits,
                        );
                        let got = pack_return(
                            &rules, &vehicles, people, &legs, &supplies, &prices, &received,
                            &cargo, given, assign_leg,
                        );
                        assert_eq!(
                            got, expected,
                            "{mode:?}, {barley_units}/{fish_units}/{cattle_units}, sold={sold}"
                        );
                        let total = |load: &[u64]| load.iter().sum::<u64>();
                        if !sold && total(&cargo) > 0 {
                            let added = total(&got) - total(&received);
                            whole_fit |= added == total(&cargo);
                            partial_fit |= added > 0 && added < total(&cargo);
                            no_fit |= added == 0;
                        }
                        // Use the initial purchases and the completed loads as
                        // the fixed cargo when checking every candidate above the bound.
                        for loaded in [&received, &got] {
                            for good in [barley, fish, cattle] {
                                let bound = room_for_more(
                                    &rules, &vehicles, people, loaded, &supplies, mode, good,
                                );
                                for extra in (bound.saturating_add(1))..=cargo[good] {
                                    let mut trial = loaded.clone();
                                    trial[good] += extra;
                                    assert!(!fits(&trial), "{mode:?}, good {good}, added {extra}");
                                }
                            }
                        }
                    }
                }
            }
        }
        // The same mode on three legs needs one test for a wholly fitting
        // addition. Nothing unsold and a zero addition need none.
        let mut cargo = empty.clone();
        cargo[fish] = 1;
        let tested = RefCell::new(Vec::new());
        let run = |given: &[u64], received: &[u64]| {
            pack_return(
                &rules,
                &vehicles,
                people,
                &legs,
                &supplies,
                &prices,
                received,
                &cargo,
                given,
                |rules, vehicles, people, trial, supplies, mode| {
                    assert_ne!(trial, received);
                    tested.borrow_mut().push(mode);
                    assign_leg(rules, vehicles, people, trial, supplies, mode)
                },
            )
        };
        assert_eq!(run(&cargo, &empty), empty);
        assert!(tested.borrow().is_empty());
        assert_eq!(run(&empty, &empty), cargo);
        assert_eq!(*tested.borrow(), [mode]);
        tested.borrow_mut().clear();
        let mut full = empty.clone();
        full[fish] = bounds[fish];
        assert_eq!(run(&empty, &full), full);
        assert!(tested.borrow().is_empty());
    }
    assert!(whole_fit && partial_fit && no_fit);
}

fn timing(hours: u64) -> Timing {
    Timing {
        out: std::rc::Rc::new(Journey {
            legs: vec![leg(Mode::Land, hours)],
            arrival: [0; 2],
        }),
        back: std::rc::Rc::new(Journey {
            legs: Vec::new(),
            arrival: [0; 2],
        }),
        out_hours: whole(hours),
        paces: (Paces::uniform(1000), Paces::uniform(1000)),
        hours: whole(hours),
        travel: whole(hours),
        home_tick: 0,
        land: whole(hours),
        water: whole(0),
        days: 1,
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Each source uses one fixture across both request orders, hit timing and the error cases."
)]
fn outgoing_age_matches_the_original_draw_from_each_stock_source() {
    let rules = rules_with(&[]);
    let fish = good(&rules, "white_fish");
    let iron = good(&rules, "wrought_iron");
    assert!(rules.goods[fish].spoil_ppm > 0);
    assert_eq!(rules.goods[iron].spoil_ppm, 0);
    let key = trade::convert(fish);
    let short_way = timing(1);
    let long_way = timing(97);
    for source in ["personal", "account", "owned building"] {
        let mut home = crate::fixtures::place(&rules, 2);
        let stock = if source == "owned building" {
            crate::fixtures::target(&rules, &home, CLERGY, "white_fish") + 12
        } else {
            12
        };
        match source {
            "personal" => {
                home.pops[CLERGY].stock[fish] = stock;
                home.pops[CLERGY]
                    .consumption
                    .stock_spoilage
                    .set(key, 900_000);
            }
            "account" => {
                let house = storehouse(&rules, &mut home);
                account(&mut home, house, CLERGY, fish, stock);
                home.buildings[house]
                    .recipe_state
                    .account_spoilage
                    .entry(trade::convert(CLERGY))
                    .or_default()
                    .set(key, 900_000);
            }
            _ => {
                let building = add_building(&rules, &mut home, "monastery", 1);
                own(&mut home, building, CLERGY, 1);
                home.buildings[building].stock[fish] = stock;
                home.buildings[building]
                    .recipe_state
                    .stock_spoilage
                    .set(key, 900_000);
            }
        }
        let state = world(vec![home]);
        let home = CachedPlace::build(&rules, &state, 0).unwrap();
        let view = home.snapshot.trader_view(&rules, &state.places[0], CLERGY);
        let (dest_want, dest_spare) = home.snapshot.place_totals();
        let market = swap::HouseholdMarket {
            want: dest_want.to_vec(),
            surplus: dest_spare.to_vec(),
        };
        let mut evaluation = Evaluation {
            input: LookInputs {
                rules: &rules,
                state: &state,
                now: 0,
                opening: false,
                home: 0,
                pop: CLERGY,
                limit: 168,
                view: &view,
                wants: &[],
                cargo_goods: &cargo_goods(&rules, &view),
                available: None,
                makeable: None,
                home_snapshot: &home.snapshot,
                home_entry: &home,
                own_food_parties: &BTreeMap::new(),
            },
            journey: &mut |_, _, _, _, _| Ok(None),
            observer: &mut (),
            destination: 0,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &vec![0; rules.goods.len()],
            orders: home.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        let mut draw = plan(&rules, 0);
        draw.cargo[iron] = 1;
        draw.cargo[fish] = 8;
        draw.supplies[fish] = 2;
        let mut no_draw = draw.clone();
        no_draw.supplies[fish] += no_draw.cargo[fish];
        no_draw.cargo[fish] = 0;
        let mut short_stock = draw.clone();
        short_stock.cargo[fish] = stock + 1;
        let mut overflow = draw.clone();
        overflow.cargo[fish] = u64::MAX;
        let compare = |evaluation: &mut Evaluation<'_, '_, '_>, plan, timing| {
            let expected = evaluation.forecast_outbound_reference(plan, timing);
            let got = evaluation.forecast_outbound(plan, timing);
            assert_eq!(got, expected, "{source}");
            got
        };
        let error = compare(&mut evaluation, &overflow, &short_way).unwrap_err();
        assert!(evaluation.outbound_ages.is_empty());
        assert_eq!(
            compare(&mut evaluation, &no_draw, &short_way).unwrap().0,
            no_draw.cargo
        );
        assert!(evaluation.outbound_ages.is_empty());
        let first = compare(&mut evaluation, &draw, &short_way).unwrap();
        assert_eq!(evaluation.outbound_ages.len(), 1);
        assert!(
            evaluation.outbound_ages.values().next().unwrap().get(key) > 0,
            "{source}"
        );
        assert_eq!(compare(&mut evaluation, &draw, &short_way).unwrap(), first);
        assert_ne!(
            compare(&mut evaluation, &draw, &long_way).unwrap().0,
            first.0
        );
        assert_eq!(evaluation.outbound_ages.len(), 1);
        assert_eq!(
            compare(&mut evaluation, &no_draw, &short_way).unwrap().0,
            no_draw.cargo
        );
        assert_eq!(evaluation.outbound_ages.len(), 1);
        let short = compare(&mut evaluation, &short_stock, &short_way).unwrap();
        assert_eq!(
            compare(&mut evaluation, &short_stock, &short_way).unwrap(),
            short
        );
        assert_eq!(evaluation.outbound_ages.len(), 2);
        assert_eq!(
            compare(&mut evaluation, &overflow, &short_way).unwrap_err(),
            error
        );
        assert_eq!(evaluation.outbound_ages.len(), 2);
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Tests mixed personal+account+building food draw parity and failure-path precedence against the reference."
)]
fn preview_take_ages_matches_reference_on_mixed_food_and_failure_paths() {
    let rules = rules_with(&[]);
    let fish = good(&rules, "white_fish");
    let key = u32::try_from(fish).unwrap();
    let short_way = timing(12);

    let eval_pair = |state: &EconomyState, cargo_units: u64, supply_units: u64| {
        let home = CachedPlace::build(&rules, state, 0).unwrap();
        let view = home.snapshot.trader_view(&rules, &state.places[0], CLERGY);
        let (dest_want, dest_spare) = home.snapshot.place_totals();
        let market = swap::HouseholdMarket {
            want: dest_want.to_vec(),
            surplus: dest_spare.to_vec(),
        };
        let mut evaluation = Evaluation {
            input: LookInputs {
                rules: &rules,
                state,
                now: 0,
                opening: false,
                home: 0,
                pop: CLERGY,
                limit: 168,
                view: &view,
                wants: &[],
                cargo_goods: &cargo_goods(&rules, &view),
                available: None,
                makeable: None,
                home_snapshot: &home.snapshot,
                home_entry: &home,
                own_food_parties: &BTreeMap::new(),
            },
            journey: &mut |_, _, _, _, _| Ok(None),
            observer: &mut (),
            destination: 0,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &vec![0; rules.goods.len()],
            orders: home.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        let mut p = plan(&rules, 0);
        p.cargo[fish] = cargo_units;
        p.supplies[fish] = supply_units;
        let expected = evaluation.forecast_outbound_reference(&p, &short_way);
        let got = evaluation.forecast_outbound(&p, &short_way);
        assert_eq!(got, expected);
        (got, evaluation.outbound_ages.len())
    };

    // 1. Mixed personal + storehouse account + building food draw (exercises `spare_after_deductions`).
    let mut home = crate::fixtures::place(&rules, 2);
    home.pops[CLERGY].stock[fish] = 4;
    home.pops[CLERGY]
        .consumption
        .stock_spoilage
        .set(key, 1_500_000);
    let house = storehouse(&rules, &mut home);
    account(&mut home, house, CLERGY, fish, 5);
    home.buildings[house]
        .recipe_state
        .account_spoilage
        .entry(trade::convert(CLERGY))
        .or_default()
        .set(key, 2_000_000);
    let building_stock = crate::fixtures::target(&rules, &home, CLERGY, "white_fish") + 100;
    let farm = add_building(&rules, &mut home, "monastery", 1);
    own(&mut home, farm, CLERGY, 1);
    home.buildings[farm].stock[fish] = building_stock;
    home.buildings[farm]
        .recipe_state
        .stock_spoilage
        .set(key, u128::from(building_stock) * 400_000);
    let mixed = world(vec![home]);
    let (res, cached) = eval_pair(&mixed, 30, 10);
    assert!(res.is_ok());
    assert_eq!(cached, 1);

    // 2. Invalid personal age fails with identical error and leaves outbound_ages empty.
    let mut bad_personal = mixed.clone();
    bad_personal.places[0].pops[CLERGY].stock[fish] = 0;
    bad_personal.places[0].pops[CLERGY]
        .consumption
        .stock_spoilage
        .set(key, 1);
    let (res, cached) = eval_pair(&bad_personal, 10, 0);
    assert_eq!(res.unwrap_err().problem, "invalid personal age");
    assert_eq!(cached, 0);

    // 3. Invalid storehouse account age fails with identical error and leaves outbound_ages empty.
    let mut bad_account = mixed.clone();
    bad_account.places[0].buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .pops[CLERGY][fish] = 0;
    bad_account.places[0].buildings[house].stock[fish] = 0;
    let (res, cached) = eval_pair(&bad_account, 10, 0);
    assert_eq!(res.unwrap_err().problem, "invalid account age");
    assert_eq!(cached, 0);

    // 4. Competing personal + account invalid ages preserve personal-first precedence.
    let mut competing = bad_personal.clone();
    competing.places[0].buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .pops[CLERGY][fish] = 0;
    competing.places[0].buildings[house].stock[fish] = 0;
    let (res, cached) = eval_pair(&competing, 10, 0);
    assert_eq!(res.unwrap_err().problem, "invalid personal age");
    assert_eq!(cached, 0);

    // 5. Invalid building age when drawing from building stock.
    let mut bad_building = mixed.clone();
    bad_building.places[0].buildings[farm]
        .recipe_state
        .stock_spoilage
        .set(key, (u128::from(building_stock) + 1) * 1_000_000 + 1);
    let (res, cached) = eval_pair(&bad_building, 30, 10);
    assert_eq!(res.unwrap_err().problem, "invalid building age");
    assert_eq!(cached, 0);

    // 6. Invalid building stock draw when monthly_make exceeds physical stock.
    let mut bad_draw = mixed.clone();
    bad_draw.places[0].buildings[farm]
        .monthly_make
        .insert(key, building_stock + 1);
    let (res, cached) = eval_pair(&bad_draw, 30, 10);
    assert_eq!(res.unwrap_err().problem, "invalid building stock draw");
    assert_eq!(cached, 0);

    // 7. Valid aged stock with an unrepresentable outbound duration fails after preview
    // and must leave `outbound_ages` untouched.
    let huge_hours = whole(u64::MAX) + whole(1);
    let mut bad_timing = timing(1);
    bad_timing.out_hours = huge_hours.clone();
    bad_timing.out = std::rc::Rc::new(Journey {
        legs: vec![Leg {
            tide: None,
            mode: Mode::Land,
            terms: Vec::new(),
            fixed: huge_hours,
            delays: Delays::Along,
            key: [0; 4],
            along: Vec::new(),
            path: Vec::new(),
        }],
        arrival: [0; 2],
    });
    let home = CachedPlace::build(&rules, &mixed, 0).unwrap();
    let view = home.snapshot.trader_view(&rules, &mixed.places[0], CLERGY);
    let (dest_want, dest_spare) = home.snapshot.place_totals();
    let market = swap::HouseholdMarket {
        want: dest_want.to_vec(),
        surplus: dest_spare.to_vec(),
    };
    let mut evaluation = Evaluation {
        input: LookInputs {
            rules: &rules,
            state: &mixed,
            now: 0,
            opening: false,
            home: 0,
            pop: CLERGY,
            limit: 168,
            view: &view,
            wants: &[],
            cargo_goods: &cargo_goods(&rules, &view),
            available: None,
            makeable: None,
            home_snapshot: &home.snapshot,
            home_entry: &home,
            own_food_parties: &BTreeMap::new(),
        },
        journey: &mut |_, _, _, _, _| Ok(None),
        observer: &mut (),
        destination: 0,
        sellers: &[&market],
        offer: &market.surplus,
        spoken: &vec![0; rules.goods.len()],
        orders: home.snapshot.funded_orders(),
        food_parties: BTreeMap::new(),
        outbound_ages: BTreeMap::new(),
    };
    let mut p = plan(&rules, 0);
    p.cargo[fish] = 30;
    p.supplies[fish] = 10;
    let expected = evaluation.forecast_outbound_reference(&p, &bad_timing);
    let got = evaluation.forecast_outbound(&p, &bad_timing);
    assert_eq!(got, expected);
    assert_eq!(got.unwrap_err().problem, "invalid forecast stock or age");
    assert!(evaluation.outbound_ages.is_empty());

    // Cases 8 & 9: Abandoned storehouse where physical stock (5) equals trader's account (5)
    // while another pop's account holds 1 locked unit. Initial snapshot succeeds, but withdrawing
    // 5 from trader's account leaves insufficient physical stock for the other pop's estate lock.
    // Both a fully satisfied request (Case 8) and a request with remaining building food (Case 9)
    // must fail with `trade.take` / `invalid estate locks` and leave `outbound_ages` untouched.
    let mut locked_house = crate::fixtures::place(&rules, 2);
    locked_house.pops[PEASANT].id = 7;
    locked_house.pops[CLERGY].id = 8;
    let house = storehouse(&rules, &mut locked_house);
    account(&mut locked_house, house, CLERGY, fish, 5);
    locked_house.buildings[house]
        .recipe_state
        .account_spoilage
        .entry(trade::convert(CLERGY))
        .or_default()
        .set(key, 5_u128 * 200_000);
    // Record 1 locked unit in PEASANT's account without increasing physical stock above 5.
    locked_house.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .pops[PEASANT][fish] = 1;
    let farm = add_building(&rules, &mut locked_house, "monastery", 1);
    own(&mut locked_house, farm, CLERGY, 1);
    let barn_fish = crate::fixtures::target(&rules, &locked_house, CLERGY, "white_fish") + 100;
    locked_house.buildings[farm].stock[fish] = barn_fish;
    locked_house.buildings[farm]
        .recipe_state
        .stock_spoilage
        .set(key, u128::from(barn_fish) * 350_000);
    let mut locked_world = world(vec![locked_house]);
    let mut hold = crate::contracts::EstateHold {
        pop: 7,
        place: locked_world.places[0].id.clone(),
        ..Default::default()
    };
    hold.accounts
        .entry(trade::convert(house))
        .or_default()
        .insert(key, 1);
    locked_world.contracts.estates.insert(11, hold);
    for cargo_units in [5_u64, 10_u64] {
        let entry = CachedPlace::build(&rules, &locked_world, 0).unwrap();
        let view = entry
            .snapshot
            .trader_view(&rules, &locked_world.places[0], CLERGY);
        let (dest_want, dest_spare) = entry.snapshot.place_totals();
        let market = swap::HouseholdMarket {
            want: dest_want.to_vec(),
            surplus: dest_spare.to_vec(),
        };
        let mut eval = Evaluation {
            input: LookInputs {
                rules: &rules,
                state: &locked_world,
                now: 0,
                opening: false,
                home: 0,
                pop: CLERGY,
                limit: 168,
                view: &view,
                wants: &[],
                cargo_goods: &cargo_goods(&rules, &view),
                available: None,
                makeable: None,
                home_snapshot: &entry.snapshot,
                home_entry: &entry,
                own_food_parties: &BTreeMap::new(),
            },
            journey: &mut |_, _, _, _, _| Ok(None),
            observer: &mut (),
            destination: 0,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &vec![0; rules.goods.len()],
            orders: entry.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        let mut p = plan(&rules, 0);
        p.cargo[fish] = cargo_units;
        let expected = eval.forecast_outbound_reference(&p, &short_way);
        let got = eval.forecast_outbound(&p, &short_way);
        assert_eq!(got, expected);
        let err = got.unwrap_err();
        assert_eq!(err.entry, "trade.take");
        assert_eq!(err.problem, "invalid estate locks");
        assert!(eval.outbound_ages.is_empty());
    }

    // Case 10: Malformed zero-level unstaffed ruin with saved Contract ownership for CLERGY
    // (Existing ownership treats it as abandoned so CachedPlace::build succeeds) must still fail
    // with `employment.jobs` / `method levels do not match definition` even when personal stock
    // fully satisfies the request, leaving `outbound_ages` untouched.
    let mut ruin_place = crate::fixtures::place(&rules, 2);
    ruin_place.pops[CLERGY].stock[fish] = 10;
    ruin_place.pops[CLERGY]
        .consumption
        .stock_spoilage
        .set(key, 10_u128 * 200_000);
    let ruin = add_building(&rules, &mut ruin_place, "farm", 0);
    ruin_place.buildings[ruin].condition.ruins_only = true;
    ruin_place.buildings[ruin].condition.ruin_owners =
        BTreeMap::from([(trade::convert(CLERGY), 1)]);
    ruin_place.buildings[ruin].herds.clear();
    ruin_place.buildings[ruin].method_levels.clear();
    let ruin_world = world(vec![ruin_place]);
    {
        let entry = CachedPlace::build(&rules, &ruin_world, 0).unwrap();
        let view = entry
            .snapshot
            .trader_view(&rules, &ruin_world.places[0], CLERGY);
        let (dest_want, dest_spare) = entry.snapshot.place_totals();
        let market = swap::HouseholdMarket {
            want: dest_want.to_vec(),
            surplus: dest_spare.to_vec(),
        };
        let mut eval = Evaluation {
            input: LookInputs {
                rules: &rules,
                state: &ruin_world,
                now: 0,
                opening: false,
                home: 0,
                pop: CLERGY,
                limit: 168,
                view: &view,
                wants: &[],
                cargo_goods: &cargo_goods(&rules, &view),
                available: None,
                makeable: None,
                home_snapshot: &entry.snapshot,
                home_entry: &entry,
                own_food_parties: &BTreeMap::new(),
            },
            journey: &mut |_, _, _, _, _| Ok(None),
            observer: &mut (),
            destination: 0,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &vec![0; rules.goods.len()],
            orders: entry.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        let mut p = plan(&rules, 0);
        p.cargo[fish] = 5;
        let expected = eval.forecast_outbound_reference(&p, &short_way);
        let got = eval.forecast_outbound(&p, &short_way);
        assert_eq!(got, expected);
        let err = got.unwrap_err();
        assert_eq!(err.entry, "employment.jobs");
        assert_eq!(err.problem, "method levels do not match definition");
        assert!(eval.outbound_ages.is_empty());
    }

    // Case 11: Valid aged non-food cargo with a representable journey crossing a spoilage pass
    // and an invalid spoilage rate (> 1_000_000) fails inside `forecast_survivors` after both
    // `preview_take_ages` and `ticks_of` succeed, leaving `outbound_ages` untouched.
    let mut bad_spoil_rules = rules.clone();
    let iron = good(&bad_spoil_rules, "wrought_iron");
    let iron_key = trade::convert(iron);
    assert_eq!(bad_spoil_rules.goods[iron].kcal, 0);
    bad_spoil_rules.goods[iron].spoil_ppm = 1_000_001;
    let mut spoil_place = crate::fixtures::place(&bad_spoil_rules, 2);
    spoil_place.pops[CLERGY].stock[iron] = 10;
    spoil_place.pops[CLERGY]
        .consumption
        .stock_spoilage
        .set(iron_key, 10_u128 * 200_000);
    let spoil_world = world(vec![spoil_place]);
    let pass_way = timing(25);
    {
        let entry = CachedPlace::build(&rules, &spoil_world, 0).unwrap();
        let view = entry
            .snapshot
            .trader_view(&rules, &spoil_world.places[0], CLERGY);
        let (dest_want, dest_spare) = entry.snapshot.place_totals();
        let market = swap::HouseholdMarket {
            want: dest_want.to_vec(),
            surplus: dest_spare.to_vec(),
        };
        let mut eval = Evaluation {
            input: LookInputs {
                rules: &bad_spoil_rules,
                state: &spoil_world,
                now: 0,
                opening: false,
                home: 0,
                pop: CLERGY,
                limit: 168,
                view: &view,
                wants: &[],
                cargo_goods: &cargo_goods(&bad_spoil_rules, &view),
                available: None,
                makeable: None,
                home_snapshot: &entry.snapshot,
                home_entry: &entry,
                own_food_parties: &BTreeMap::new(),
            },
            journey: &mut |_, _, _, _, _| Ok(None),
            observer: &mut (),
            destination: 0,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &vec![0; bad_spoil_rules.goods.len()],
            orders: entry.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        let mut p = plan(&bad_spoil_rules, 0);
        p.cargo[iron] = 5;
        let expected = eval.forecast_outbound_reference(&p, &pass_way);
        let got = eval.forecast_outbound(&p, &pass_way);
        assert_eq!(got, expected);
        assert_eq!(got.unwrap_err().problem, "invalid forecast stock or age");
        assert!(eval.outbound_ages.is_empty());
    }

    // Case 12: Combined private-account + communal draw from the same owned storehouse where
    // physical stock (5) covers the 5-unit private account draw but not the subsequent 1-unit
    // communal draw. With all goods caloric/live/fuel so `building_market_sells` skips
    // `building_market_holding`, both preview and reference must fail with `trade.take` /
    // `invalid building stock draw` and leave `outbound_ages` untouched.
    let mut fuel_rules = rules.clone();
    let live_sp = crate::live_species(&fuel_rules);
    for (idx, g) in fuel_rules.goods.iter_mut().enumerate() {
        if g.kcal == 0 && live_sp[idx].is_none() && g.category_supplied("fuel", 1) == 0 {
            if !g.tags.iter().any(|t| t == "fuel") {
                g.tags.push("fuel".to_owned());
            }
            g.supplies.insert("fuel".to_owned(), 1_000);
        }
    }
    fuel_rules.invalidate_derived_caches();
    let fuel_good = (0..fuel_rules.goods.len())
        .find(|&idx| fuel_rules.fuel_supply(idx) > 0 && fuel_rules.goods[idx].kcal == 0)
        .expect("rules include a non-caloric fuel good");
    let fuel_key = trade::convert(fuel_good);
    let mut comb_place = crate::fixtures::place(&fuel_rules, 2);
    let house = storehouse(&fuel_rules, &mut comb_place);
    comb_place.buildings[house].levels = 0;
    comb_place.buildings[house].method_levels = vec![0, 0, 0];
    comb_place.buildings[house].level_records.clear();
    own(&mut comb_place, house, CLERGY, 1);
    account(&mut comb_place, house, CLERGY, fuel_good, 5);
    comb_place.buildings[house]
        .recipe_state
        .account_spoilage
        .entry(trade::convert(CLERGY))
        .or_default()
        .set(fuel_key, 5_u128 * 200_000);
    // Add 1 communal unit without raising physical stock above 5.
    comb_place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[fuel_good] = 1;
    let comb_world = world(vec![comb_place]);
    {
        let entry = CachedPlace::build(&fuel_rules, &comb_world, 0).unwrap();
        let view = entry
            .snapshot
            .trader_view(&fuel_rules, &comb_world.places[0], CLERGY);
        let (dest_want, dest_spare) = entry.snapshot.place_totals();
        let market = swap::HouseholdMarket {
            want: dest_want.to_vec(),
            surplus: dest_spare.to_vec(),
        };
        let mut eval = Evaluation {
            input: LookInputs {
                rules: &fuel_rules,
                state: &comb_world,
                now: 0,
                opening: false,
                home: 0,
                pop: CLERGY,
                limit: 168,
                view: &view,
                wants: &[],
                cargo_goods: &cargo_goods(&fuel_rules, &view),
                available: None,
                makeable: None,
                home_snapshot: &entry.snapshot,
                home_entry: &entry,
                own_food_parties: &BTreeMap::new(),
            },
            journey: &mut |_, _, _, _, _| Ok(None),
            observer: &mut (),
            destination: 0,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &vec![0; fuel_rules.goods.len()],
            orders: entry.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        let mut p = plan(&fuel_rules, 0);
        p.cargo[fuel_good] = 6;
        let expected = eval.forecast_outbound_reference(&p, &short_way);
        let got = eval.forecast_outbound(&p, &short_way);
        assert_eq!(got, expected);
        let err = got.unwrap_err();
        assert_eq!(err.entry, "trade.take");
        assert_eq!(err.problem, "invalid building stock draw");
        assert!(eval.outbound_ages.is_empty());
    }

    // Cases 13a & 13b: Communal draw that exhausts physical stock backing another pop's estate
    // lock at the same storehouse (6 physical units, 5 aged CLERGY account units, 1 locked PEASANT
    // account unit, 1 communal unit, 6-unit request). Without a subsequent qualifying building
    // (13a), both preview and reference succeed; with a subsequent CLERGY-owned building (13b),
    // both fail on that building's lock validation with `trade.take` / `invalid estate locks` and
    // leave `outbound_ages` untouched.
    for with_next_building in [false, true] {
        let mut lock_comb = crate::fixtures::place(&fuel_rules, 2);
        lock_comb.pops[PEASANT].id = 7;
        lock_comb.pops[CLERGY].id = 8;
        let house = storehouse(&fuel_rules, &mut lock_comb);
        lock_comb.buildings[house].levels = 0;
        lock_comb.buildings[house].method_levels = vec![0, 0, 0];
        lock_comb.buildings[house].level_records.clear();
        own(&mut lock_comb, house, CLERGY, 1);
        account(&mut lock_comb, house, CLERGY, fuel_good, 5);
        lock_comb.buildings[house]
            .recipe_state
            .account_spoilage
            .entry(trade::convert(CLERGY))
            .or_default()
            .set(fuel_key, 5_u128 * 200_000);
        // Add 1 locked unit to PEASANT's account (physical stock 5 -> 6) and 1 communal unit
        // without raising physical stock above 6.
        account(&mut lock_comb, house, PEASANT, fuel_good, 1);
        lock_comb.buildings[house]
            .storehouse_accounts
            .as_mut()
            .unwrap()
            .communal[fuel_good] = 1;
        if with_next_building {
            let next_b = add_building(&fuel_rules, &mut lock_comb, "monastery", 1);
            own(&mut lock_comb, next_b, CLERGY, 1);
        }
        let mut lock_comb_world = world(vec![lock_comb]);
        let mut hold = crate::contracts::EstateHold {
            pop: 7,
            place: lock_comb_world.places[0].id.clone(),
            ..Default::default()
        };
        hold.accounts
            .entry(trade::convert(house))
            .or_default()
            .insert(fuel_key, 1);
        lock_comb_world.contracts.estates.insert(13, hold);
        let entry = CachedPlace::build(&fuel_rules, &lock_comb_world, 0).unwrap();
        let view = entry
            .snapshot
            .trader_view(&fuel_rules, &lock_comb_world.places[0], CLERGY);
        let (dest_want, dest_spare) = entry.snapshot.place_totals();
        let market = swap::HouseholdMarket {
            want: dest_want.to_vec(),
            surplus: dest_spare.to_vec(),
        };
        let mut eval = Evaluation {
            input: LookInputs {
                rules: &fuel_rules,
                state: &lock_comb_world,
                now: 0,
                opening: false,
                home: 0,
                pop: CLERGY,
                limit: 168,
                view: &view,
                wants: &[],
                cargo_goods: &cargo_goods(&fuel_rules, &view),
                available: None,
                makeable: None,
                home_snapshot: &entry.snapshot,
                home_entry: &entry,
                own_food_parties: &BTreeMap::new(),
            },
            journey: &mut |_, _, _, _, _| Ok(None),
            observer: &mut (),
            destination: 0,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &vec![0; fuel_rules.goods.len()],
            orders: entry.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        let mut p = plan(&fuel_rules, 0);
        p.cargo[fuel_good] = 6;
        let expected = eval.forecast_outbound_reference(&p, &short_way);
        let got = eval.forecast_outbound(&p, &short_way);
        assert_eq!(got, expected);
        if with_next_building {
            let err = got.unwrap_err();
            assert_eq!(err.entry, "trade.take");
            assert_eq!(err.problem, "invalid estate locks");
            assert!(eval.outbound_ages.is_empty());
        } else {
            assert!(got.is_ok());
            assert_eq!(eval.outbound_ages.len(), 1);
        }
    }

    // Cases 14a, 14b, 14c: Abandoned storehouse where physical stock is less than CLERGY's
    // private account (4 vs 5, without and with a PEASANT lock) or truncated (`stock.clear()`).
    // Both `take` and `preview_take_ages` must fail cleanly without panicking with `trade.take` /
    // `invalid account stock draw` and leave `outbound_ages` untouched.
    for (with_lock, truncate_stock) in [(false, false), (true, false), (false, true)] {
        let mut short_phys = crate::fixtures::place(&rules, 2);
        short_phys.pops[PEASANT].id = 7;
        short_phys.pops[CLERGY].id = 8;
        let house = storehouse(&rules, &mut short_phys);
        account(&mut short_phys, house, CLERGY, fish, 5);
        short_phys.buildings[house]
            .recipe_state
            .account_spoilage
            .entry(trade::convert(CLERGY))
            .or_default()
            .set(key, 5_u128 * 200_000);
        if truncate_stock {
            short_phys.buildings[house].stock.clear();
        } else {
            short_phys.buildings[house].stock[fish] = 4;
        }
        if with_lock {
            short_phys.buildings[house]
                .storehouse_accounts
                .as_mut()
                .unwrap()
                .pops[PEASANT][fish] = 1;
        }
        let mut short_phys_world = world(vec![short_phys]);
        if with_lock {
            let mut hold = crate::contracts::EstateHold {
                pop: 7,
                place: short_phys_world.places[0].id.clone(),
                ..Default::default()
            };
            hold.accounts
                .entry(trade::convert(house))
                .or_default()
                .insert(key, 1);
            short_phys_world.contracts.estates.insert(14, hold);
        }
        let entry = CachedPlace::build(&rules, &short_phys_world, 0).unwrap();
        let view = entry
            .snapshot
            .trader_view(&rules, &short_phys_world.places[0], CLERGY);
        let (dest_want, dest_spare) = entry.snapshot.place_totals();
        let market = swap::HouseholdMarket {
            want: dest_want.to_vec(),
            surplus: dest_spare.to_vec(),
        };
        let mut eval = Evaluation {
            input: LookInputs {
                rules: &rules,
                state: &short_phys_world,
                now: 0,
                opening: false,
                home: 0,
                pop: CLERGY,
                limit: 168,
                view: &view,
                wants: &[],
                cargo_goods: &cargo_goods(&rules, &view),
                available: None,
                makeable: None,
                home_snapshot: &entry.snapshot,
                home_entry: &entry,
                own_food_parties: &BTreeMap::new(),
            },
            journey: &mut |_, _, _, _, _| Ok(None),
            observer: &mut (),
            destination: 0,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &vec![0; rules.goods.len()],
            orders: entry.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        let mut p = plan(&rules, 0);
        p.cargo[fish] = 5;
        let expected = eval.forecast_outbound_reference(&p, &short_way);
        let got = eval.forecast_outbound(&p, &short_way);
        assert_eq!(got, expected);
        let err = got.unwrap_err();
        assert_eq!(err.entry, "home.goods");
        assert_eq!(err.problem, "the home holds too little");
        assert!(eval.outbound_ages.is_empty());
    }

    // Case 14d: Multi-storehouse private-account draw (CK-831 `HomeParts`): 3 units in storehouse 1
    // plus 2 units in storehouse 2, tested with valid physical stock (exact age parity), with
    // storehouse 2 physical stock short (1 < 2 -> `home.goods` / `the home holds too little`), and
    // with a PEASANT lock on storehouse 2 invalidated by the draw (`trade.take` / `invalid estate locks`).
    for mode in ["ok", "short_phys", "locked"] {
        let mut multi = crate::fixtures::place(&rules, 2);
        multi.pops[PEASANT].id = 7;
        multi.pops[CLERGY].id = 8;
        let h1 = storehouse(&rules, &mut multi);
        let h2 = storehouse(&rules, &mut multi);
        account(&mut multi, h1, CLERGY, fish, 3);
        multi.buildings[h1]
            .recipe_state
            .account_spoilage
            .entry(trade::convert(CLERGY))
            .or_default()
            .set(key, 3_u128 * 150_000);
        account(&mut multi, h2, CLERGY, fish, 2);
        multi.buildings[h2]
            .recipe_state
            .account_spoilage
            .entry(trade::convert(CLERGY))
            .or_default()
            .set(key, 2_u128 * 300_000);
        if mode == "short_phys" {
            multi.buildings[h2].stock[fish] = 1;
        }
        let mut multi_world = world(vec![multi]);
        if mode == "locked" {
            multi_world.places[0].buildings[h2]
                .storehouse_accounts
                .as_mut()
                .unwrap()
                .pops[PEASANT][fish] = 1;
            let mut hold = crate::contracts::EstateHold {
                pop: 7,
                place: multi_world.places[0].id.clone(),
                ..Default::default()
            };
            hold.accounts
                .entry(trade::convert(h2))
                .or_default()
                .insert(key, 1);
            multi_world.contracts.estates.insert(18, hold);
        }
        let entry = CachedPlace::build(&rules, &multi_world, 0).unwrap();
        let view = entry
            .snapshot
            .trader_view(&rules, &multi_world.places[0], CLERGY);
        let (dest_want, dest_spare) = entry.snapshot.place_totals();
        let market = swap::HouseholdMarket {
            want: dest_want.to_vec(),
            surplus: dest_spare.to_vec(),
        };
        let mut eval = Evaluation {
            input: LookInputs {
                rules: &rules,
                state: &multi_world,
                now: 0,
                opening: false,
                home: 0,
                pop: CLERGY,
                limit: 168,
                view: &view,
                wants: &[],
                cargo_goods: &cargo_goods(&rules, &view),
                available: None,
                makeable: None,
                home_snapshot: &entry.snapshot,
                home_entry: &entry,
                own_food_parties: &BTreeMap::new(),
            },
            journey: &mut |_, _, _, _, _| Ok(None),
            observer: &mut (),
            destination: 0,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &vec![0; rules.goods.len()],
            orders: entry.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        let mut p = plan(&rules, 0);
        p.cargo[fish] = 5;
        let expected = eval.forecast_outbound_reference(&p, &short_way);
        let got = eval.forecast_outbound(&p, &short_way);
        assert_eq!(got, expected);
        match mode {
            "ok" => {
                assert!(got.is_ok());
                assert_eq!(eval.outbound_ages.len(), 1);
            }
            "short_phys" => {
                let err = got.unwrap_err();
                assert_eq!(err.entry, "home.goods");
                assert_eq!(err.problem, "the home holds too little");
                assert!(eval.outbound_ages.is_empty());
            }
            "locked" => {
                let err = got.unwrap_err();
                assert_eq!(err.entry, "trade.take");
                assert_eq!(err.problem, "invalid estate locks");
                assert!(eval.outbound_ages.is_empty());
            }
            _ => unreachable!(),
        }
    }

    // Case 15: Two storehouses under `fuel_rules` where the second owned storehouse has an
    // available communal fuel unit and a truncated physical `stock` vector (`stock.clear()`).
    // Both `take` and `preview_take_ages` must use lazy source selection so communal-age
    // validation runs first and the physical debit fails cleanly without panicking.
    let mut two_houses = crate::fixtures::place(&fuel_rules, 2);
    let h1 = storehouse(&fuel_rules, &mut two_houses);
    two_houses.buildings[h1].levels = 0;
    two_houses.buildings[h1].method_levels = vec![0, 0, 0];
    two_houses.buildings[h1].level_records.clear();
    let h2 = storehouse(&fuel_rules, &mut two_houses);
    two_houses.buildings[h2].levels = 0;
    two_houses.buildings[h2].method_levels = vec![0, 0, 0];
    two_houses.buildings[h2].level_records.clear();
    own(&mut two_houses, h2, CLERGY, 1);
    two_houses.buildings[h2]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[fuel_good] = 1;
    two_houses.buildings[h2]
        .recipe_state
        .communal_spoilage
        .set(fuel_key, 200_000);
    two_houses.buildings[h2].stock.clear();
    let two_houses_world = world(vec![two_houses]);
    {
        let entry = CachedPlace::build(&fuel_rules, &two_houses_world, 0).unwrap();
        let view = entry
            .snapshot
            .trader_view(&fuel_rules, &two_houses_world.places[0], CLERGY);
        let (dest_want, dest_spare) = entry.snapshot.place_totals();
        let market = swap::HouseholdMarket {
            want: dest_want.to_vec(),
            surplus: dest_spare.to_vec(),
        };
        let mut eval = Evaluation {
            input: LookInputs {
                rules: &fuel_rules,
                state: &two_houses_world,
                now: 0,
                opening: false,
                home: 0,
                pop: CLERGY,
                limit: 168,
                view: &view,
                wants: &[],
                cargo_goods: &cargo_goods(&fuel_rules, &view),
                available: None,
                makeable: None,
                home_snapshot: &entry.snapshot,
                home_entry: &entry,
                own_food_parties: &BTreeMap::new(),
            },
            journey: &mut |_, _, _, _, _| Ok(None),
            observer: &mut (),
            destination: 0,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &vec![0; fuel_rules.goods.len()],
            orders: entry.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        let mut p = plan(&fuel_rules, 0);
        p.cargo[fuel_good] = 1;
        let expected = eval.forecast_outbound_reference(&p, &short_way);
        let got = eval.forecast_outbound(&p, &short_way);
        assert_eq!(got, expected);
        let err = got.unwrap_err();
        assert_eq!(err.entry, "trade.take");
        assert_eq!(err.problem, "invalid building stock draw");
        assert!(eval.outbound_ages.is_empty());
    }

    // Cases 16a & 16b: Competing-invalidity age-error precedence regressions.
    // 16a: Invalid account spoilage age + insufficient or truncated physical stock must fail with
    // `trade.spoilage` / `invalid account age` (before `invalid account stock draw`) and leave
    // `outbound_ages` untouched.
    for truncate_stock in [false, true] {
        let mut bad_age_short = crate::fixtures::place(&rules, 2);
        let house = storehouse(&rules, &mut bad_age_short);
        account(&mut bad_age_short, house, CLERGY, fish, 5);
        bad_age_short.buildings[house]
            .recipe_state
            .account_spoilage
            .entry(trade::convert(CLERGY))
            .or_default()
            .set(key, u128::MAX);
        if truncate_stock {
            bad_age_short.buildings[house].stock.truncate(fish);
        } else {
            bad_age_short.buildings[house].stock[fish] = 4;
        }
        let bad_age_world = world(vec![bad_age_short]);
        let entry = CachedPlace::build(&rules, &bad_age_world, 0).unwrap();
        let view = entry
            .snapshot
            .trader_view(&rules, &bad_age_world.places[0], CLERGY);
        let (dest_want, dest_spare) = entry.snapshot.place_totals();
        let market = swap::HouseholdMarket {
            want: dest_want.to_vec(),
            surplus: dest_spare.to_vec(),
        };
        let mut eval = Evaluation {
            input: LookInputs {
                rules: &rules,
                state: &bad_age_world,
                now: 0,
                opening: false,
                home: 0,
                pop: CLERGY,
                limit: 168,
                view: &view,
                wants: &[],
                cargo_goods: &cargo_goods(&rules, &view),
                available: None,
                makeable: None,
                home_snapshot: &entry.snapshot,
                home_entry: &entry,
                own_food_parties: &BTreeMap::new(),
            },
            journey: &mut |_, _, _, _, _| Ok(None),
            observer: &mut (),
            destination: 0,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &vec![0; rules.goods.len()],
            orders: entry.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        let mut p = plan(&rules, 0);
        p.cargo[fish] = 5;
        let expected = eval.forecast_outbound_reference(&p, &short_way);
        let got = eval.forecast_outbound(&p, &short_way);
        assert_eq!(got, expected);
        let err = got.unwrap_err();
        assert_eq!(err.entry, "trade.spoilage");
        assert_eq!(err.problem, "invalid account age");
        assert!(eval.outbound_ages.is_empty());
    }

    // 16b: Invalid communal spoilage age + truncated second-storehouse physical stock must fail
    // with `trade.spoilage` / `invalid building age` (before `invalid building stock draw`) and
    // leave `outbound_ages` untouched.
    {
        let mut two_houses_bad_age = crate::fixtures::place(&fuel_rules, 2);
        let h1 = storehouse(&fuel_rules, &mut two_houses_bad_age);
        two_houses_bad_age.buildings[h1].levels = 0;
        two_houses_bad_age.buildings[h1].method_levels = vec![0, 0, 0];
        two_houses_bad_age.buildings[h1].level_records.clear();
        let h2 = storehouse(&fuel_rules, &mut two_houses_bad_age);
        two_houses_bad_age.buildings[h2].levels = 0;
        two_houses_bad_age.buildings[h2].method_levels = vec![0, 0, 0];
        two_houses_bad_age.buildings[h2].level_records.clear();
        own(&mut two_houses_bad_age, h2, CLERGY, 1);
        two_houses_bad_age.buildings[h2]
            .storehouse_accounts
            .as_mut()
            .unwrap()
            .communal[fuel_good] = 1;
        two_houses_bad_age.buildings[h2]
            .recipe_state
            .communal_spoilage
            .set(fuel_key, u128::MAX);
        two_houses_bad_age.buildings[h2].stock.clear();
        let bad_age_world = world(vec![two_houses_bad_age]);
        let entry = CachedPlace::build(&fuel_rules, &bad_age_world, 0).unwrap();
        let view = entry
            .snapshot
            .trader_view(&fuel_rules, &bad_age_world.places[0], CLERGY);
        let (dest_want, dest_spare) = entry.snapshot.place_totals();
        let market = swap::HouseholdMarket {
            want: dest_want.to_vec(),
            surplus: dest_spare.to_vec(),
        };
        let mut eval = Evaluation {
            input: LookInputs {
                rules: &fuel_rules,
                state: &bad_age_world,
                now: 0,
                opening: false,
                home: 0,
                pop: CLERGY,
                limit: 168,
                view: &view,
                wants: &[],
                cargo_goods: &cargo_goods(&fuel_rules, &view),
                available: None,
                makeable: None,
                home_snapshot: &entry.snapshot,
                home_entry: &entry,
                own_food_parties: &BTreeMap::new(),
            },
            journey: &mut |_, _, _, _, _| Ok(None),
            observer: &mut (),
            destination: 0,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &vec![0; fuel_rules.goods.len()],
            orders: entry.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        let mut p = plan(&fuel_rules, 0);
        p.cargo[fuel_good] = 1;
        let expected = eval.forecast_outbound_reference(&p, &short_way);
        let got = eval.forecast_outbound(&p, &short_way);
        assert_eq!(got, expected);
        let err = got.unwrap_err();
        assert_eq!(err.entry, "trade.spoilage");
        assert_eq!(err.problem, "invalid building age");
        assert!(eval.outbound_ages.is_empty());
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Tests cultured diet and nutrient-shortage deduction-sensitive building spare parity against the full-draw reference."
)]
fn preview_take_ages_matches_reference_with_cultured_diet_and_nutrient_shortage() {
    let rules = crate::fixtures::shipped();
    let oats = good(&rules, "oats");
    let barley = good(&rules, "barley");
    let cow_cheese = good(&rules, "cow_cheese");
    let sheep_cheese = good(&rules, "sheep_cheese");
    let oats_key = trade::convert(oats);
    let barley_key = trade::convert(barley);
    let cow_key = trade::convert(cow_cheese);
    let sheep_key = trade::convert(sheep_cheese);
    let short_way = timing(1);

    let build_state = |personal_days: u64, account_days: u64| {
        let mut home = crate::fixtures::place(&rules, 2);
        let burn = crate::food_energy::household_burn(&rules, &home, CLERGY)
            .unwrap()
            .total;
        let oats_day = burn.div_ceil(rules.goods[oats].kcal);
        // Vitamin C shortage activates `home_mends` whenever the pop holds >= FOOD_DAYS_KEPT days of food.
        home.pops[CLERGY].consumption.nutrients.units[0] = crate::food_energy::FULL_STORE / 2;
        home.pops[CLERGY].stock[oats] = oats_day * personal_days;
        home.pops[CLERGY]
            .consumption
            .stock_spoilage
            .set(oats_key, u128::from(oats_day * personal_days) * 200_000);
        let house = storehouse(&rules, &mut home);
        account(&mut home, house, CLERGY, oats, oats_day * account_days);
        home.buildings[house]
            .recipe_state
            .account_spoilage
            .entry(trade::convert(CLERGY))
            .or_default()
            .set(oats_key, u128::from(oats_day * account_days) * 300_000);
        let farm = add_building(&rules, &mut home, "monastery", 1);
        own(&mut home, farm, CLERGY, 1);
        // Make oats strictly cheaper per kcal than barley so oats precedes barley in the grain class:
        // deducting personal+account oats increases the remaining grain shortfall covered by barn barley.
        home.prices_milli[oats] = 1_000;
        home.prices_milli[barley] = 5_000;
        // 400 days exceeds the annual grain target so the monastery has positive spare barley before and after deductions.
        home.buildings[farm].stock[barley] = oats_day * 400;
        home.buildings[farm]
            .recipe_state
            .stock_spoilage
            .set(barley_key, u128::from(oats_day * 400) * 350_000);
        // Same-class dairy pair: cow_cheese (cheaper, personal) precedes sheep_cheese (pricier, barn).
        home.prices_milli[cow_cheese] = 1_000;
        home.prices_milli[sheep_cheese] = 5_000;
        home.pops[CLERGY].stock[cow_cheese] = 500;
        home.pops[CLERGY]
            .consumption
            .stock_spoilage
            .set(cow_key, 500_u128 * 250_000);
        let sheep_stock = (burn * 365).div_ceil(rules.goods[sheep_cheese].kcal);
        home.buildings[farm].stock[sheep_cheese] = sheep_stock;
        home.buildings[farm]
            .recipe_state
            .stock_spoilage
            .set(sheep_key, u128::from(sheep_stock) * 300_000);
        let all_present = vec![true; rules.goods.len()];
        let prices = home.prices_milli.clone();
        home.market
            .snapshot(&all_present, &all_present, &prices, 365)
            .unwrap();
        let culture_id = home.pops[CLERGY].culture.clone();
        let mut state = world(vec![home]);
        let known = crate::culture_goods::CultureGood {
            known: true,
            factor_pm: 1000,
            used_year: 0,
            wanted_year: 0,
            arrival: None,
            comparison: None,
            skipped_year: None,
        };
        state
            .culture_goods
            .insert(culture_id, vec![known; rules.goods.len()]);
        (state, farm, burn, oats_day)
    };

    let spare_pair = |rules_arg: &Rules,
                      state: &EconomyState,
                      farm: usize,
                      building_good: usize,
                      deductions: &[HomeParts]| {
        let entry = CachedPlace::build_at(rules_arg, state, 0, Some(530_000)).unwrap();
        let day = look_taste(
            rules_arg,
            state,
            &state.places[0],
            entry.snapshot.latitude_e4,
        )
        .unwrap();
        let taste = day.as_ref().map(LookTaste::snapshot);
        let before = entry.snapshot.food().spare(farm, CLERGY, building_good);
        let after = entry
            .snapshot
            .food()
            .spare_after_deductions(
                rules_arg,
                &state.places[0],
                CLERGY,
                taste.as_ref(),
                deductions,
            )
            .unwrap()[farm][building_good];
        (entry, before, after)
    };

    let check_parity = |rules_arg: &Rules,
                        state: &EconomyState,
                        cargo_oats: u64,
                        supply_oats: u64,
                        cargo_barley: u64,
                        cargo_cow: u64,
                        cargo_sheep: u64| {
        let home = CachedPlace::build_at(rules_arg, state, 0, Some(530_000)).unwrap();
        let view = home
            .snapshot
            .trader_view(rules_arg, &state.places[0], CLERGY);
        let (dest_want, dest_spare) = home.snapshot.place_totals();
        let market = swap::HouseholdMarket {
            want: dest_want.to_vec(),
            surplus: dest_spare.to_vec(),
        };
        let mut evaluation = Evaluation {
            input: LookInputs {
                rules: rules_arg,
                state,
                now: 0,
                opening: false,
                home: 0,
                pop: CLERGY,
                limit: 168,
                view: &view,
                wants: &[],
                cargo_goods: &cargo_goods(rules_arg, &view),
                available: None,
                makeable: None,
                home_snapshot: &home.snapshot,
                home_entry: &home,
                own_food_parties: &BTreeMap::new(),
            },
            journey: &mut |_, _, _, _, _| Ok(None),
            observer: &mut (),
            destination: 0,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &vec![0; rules_arg.goods.len()],
            orders: home.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        let mut p = plan(rules_arg, 0);
        p.cargo[oats] = cargo_oats;
        p.supplies[oats] = supply_oats;
        p.cargo[barley] = cargo_barley;
        p.cargo[cow_cheese] = cargo_cow;
        p.cargo[sheep_cheese] = cargo_sheep;
        let expected = evaluation.forecast_outbound_reference(&p, &short_way);
        let got = evaluation.forecast_outbound(&p, &short_way);
        assert_eq!(got, expected);
        got.unwrap()
    };

    // Case A: Drawing personal + account oats crosses FOOD_DAYS_KEPT (24d -> 0d personal/account),
    // flipping `short_of_food_at_with_deductions` from false to true, turning off `home_mends`,
    // and reducing the building's spare barley. Requesting `spare_after + 1` straddles the boundary.
    let (state_a, farm_a, burn_a, oats_day_a) = build_state(12, 12);
    let mut drawn_a = vec![0_u64; rules.goods.len()];
    drawn_a[oats] = oats_day_a * 24;
    let deductions_a = drawn_from(&state_a.places[0], &drawn_a);
    assert_eq!(
        crate::food_plan::short_of_food_at_with_deductions(
            &rules,
            &state_a.places[0],
            CLERGY,
            burn_a,
            None
        ),
        Ok(false)
    );
    assert_eq!(
        crate::food_plan::short_of_food_at_with_deductions(
            &rules,
            &state_a.places[0],
            CLERGY,
            burn_a,
            Some(&deductions_a)
        ),
        Ok(true)
    );
    let (entry_a, spare_before_a, spare_after_a) =
        spare_pair(&rules, &state_a, farm_a, barley, &deductions_a);
    assert!(
        !entry_a
            .snapshot
            .food()
            .home(CLERGY)
            .unwrap()
            .mends
            .is_empty(),
        "before deductions, Vitamin C shortage with >= FOOD_DAYS_KEPT must activate home_mends"
    );
    assert!(
        spare_before_a > spare_after_a && spare_after_a > 0,
        "deducting personal+account oats must reduce positive building barley spare ({spare_before_a} vs {spare_after_a})"
    );
    let req_a = spare_after_a + 1;
    assert!(req_a > spare_after_a && req_a <= spare_before_a);
    let (_, ages_a) = check_parity(
        &rules,
        &state_a,
        oats_day_a * 20,
        oats_day_a * 4,
        req_a,
        0,
        0,
    );
    assert!(ages_a.get(barley_key) > 0);

    // Case B: Staying above FOOD_DAYS_KEPT (30d oats) keeps `home_mends` active while
    // drawing personal cow_cheese (cheaper member of `dairy`) increases the barn sheep_cheese
    // hold and reduces building sheep_cheese spare under `class_home_food`.
    let (state_b, farm_b, burn_b, _oats_day_b) = build_state(15, 15);
    let mut drawn_b = vec![0_u64; rules.goods.len()];
    drawn_b[cow_cheese] = 200;
    let deductions_b = drawn_from(&state_b.places[0], &drawn_b);
    assert_eq!(
        crate::food_plan::short_of_food_at_with_deductions(
            &rules,
            &state_b.places[0],
            CLERGY,
            burn_b,
            Some(&deductions_b)
        ),
        Ok(false)
    );
    let (_, spare_before_b, spare_after_b) =
        spare_pair(&rules, &state_b, farm_b, sheep_cheese, &deductions_b);
    assert!(
        spare_before_b > spare_after_b && spare_after_b > 0,
        "deducting personal cow_cheese while staying above FOOD_DAYS_KEPT must reduce positive building sheep_cheese spare ({spare_before_b} vs {spare_after_b})"
    );
    let req_b = spare_after_b + 1;
    assert!(req_b > spare_after_b && req_b <= spare_before_b);
    let (_, ages_b) = check_parity(&rules, &state_b, 0, 0, 0, 200, req_b);
    assert!(ages_b.get(sheep_key) > 0);

    // Case C: Zero-burn household (all members away on an expedition) exercises zero-clone
    // `all_home_burn` during a mixed personal + building food draw.
    let (mut state_c, farm_c, _, _) = build_state(15, 15);
    let mut dest = crate::fixtures::place(&rules, 2);
    dest.id = "dest".to_owned();
    state_c.places.push(dest);
    {
        let pop = &mut state_c.places[0].pops[CLERGY];
        pop.workers = 2;
        pop.dependents = 0;
        pop.cells = crate::population::Population::default();
        pop.cells.men.adults = 2;
        pop.disease_state = crate::disease::DiseaseStates::default();
    }
    seed_planning_cells(&mut state_c);
    let mut away_plan = plan(&rules, 1);
    away_plan.out = vec![crate::expedition_tests::fixed_leg(Mode::Land, 6)];
    away_plan.back = vec![crate::expedition_tests::fixed_leg(Mode::Land, 5)];
    away_plan.people = vec![(trade::convert(CLERGY), 2)];
    away_plan.supplies[oats] = 2;
    let made = crate::expedition_tests::hours(crate::expedition_tests::at(10, 5));
    state_c
        .order_trade(&rules, 0, CLERGY, away_plan, made)
        .unwrap();
    crate::expedition_tests::tick(&rules, &mut state_c, crate::expedition_tests::at(10, 5));
    assert_eq!(
        crate::food_energy::household_burn(&rules, &state_c.places[0], CLERGY)
            .unwrap()
            .total,
        0
    );
    assert!(crate::food_energy::all_home_burn(&rules, &state_c.places[0], CLERGY).unwrap() > 0);
    // Keep personal cow_cheese below the 60-day return dairy reserve (~38 units for 2 adults)
    // so deducting 20 personal cow_cheese increases the barn sheep_cheese hold by ~20 units.
    state_c.places[0].pops[CLERGY].stock[cow_cheese] = 20;
    state_c.places[0].pops[CLERGY]
        .consumption
        .stock_spoilage
        .set(cow_key, 20_u128 * 250_000);
    let mut drawn_c = vec![0_u64; rules.goods.len()];
    drawn_c[cow_cheese] = 20;
    let deductions_c = drawn_from(&state_c.places[0], &drawn_c);
    let (_, spare_before_c, spare_after_c) =
        spare_pair(&rules, &state_c, farm_c, sheep_cheese, &deductions_c);
    assert!(
        spare_before_c > spare_after_c && spare_after_c > 0,
        "zero-burn household deduction must reduce building sheep_cheese spare ({spare_before_c} vs {spare_after_c})"
    );
    let req_c = spare_after_c + 1;
    assert!(req_c > spare_after_c && req_c <= spare_before_c);
    let (_, ages_c) = check_parity(&rules, &state_c, 0, 0, 0, 20, req_c);
    assert!(ages_c.get(sheep_key) > 0);

    // Case D: Dual-purpose caloric + fuel good (`is_market_food == false`, `kcal > 0`) must still
    // trigger building-spare recalculation when drawn before building food.
    let mut dual_rules = rules.clone();
    dual_rules.goods[oats].tags.push("fuel".to_owned());
    dual_rules.goods[oats]
        .supplies
        .insert("fuel".to_owned(), 1000);
    assert!(
        !crate::food_lots::is_market_food(&dual_rules, &crate::live_species(&dual_rules), oats)
            && dual_rules.goods[oats].kcal > 0
    );
    let (_, spare_before_d, spare_after_d) =
        spare_pair(&dual_rules, &state_a, farm_a, barley, &deductions_a);
    assert!(
        spare_before_d > spare_after_d && spare_after_d > 0,
        "dual-purpose caloric+fuel oats deduction must reduce building barley spare ({spare_before_d} vs {spare_after_d})"
    );
    let req_d = spare_after_d + 1;
    assert!(req_d > spare_after_d && req_d <= spare_before_d);
    let (_, ages_d) = check_parity(
        &dual_rules,
        &state_a,
        oats_day_a * 20,
        oats_day_a * 4,
        req_d,
        0,
        0,
    );
    assert!(ages_d.get(barley_key) > 0);
    // Vehicle preview preserves its prior `foods[good]` deduction policy on dual-purpose caloric+fuel goods.
    let entry_d = CachedPlace::build_at(&dual_rules, &state_a, 0, Some(530_000)).unwrap();
    let preview_d = entry_d
        .stock_preview(&dual_rules, &state_a.places[0])
        .unwrap();
    let day_d = look_taste(&dual_rules, &state_a, &state_a.places[0], Some(530_000)).unwrap();
    let taste_d = day_d.as_ref().map(LookTaste::snapshot);
    let unlocked_herds_d: Vec<Vec<u64>> = state_a.places[0]
        .buildings
        .iter()
        .map(|building| building.herds.clone())
        .collect();
    let harnessed_d: Vec<Vec<u64>> = (0..dual_rules.herd_species.len())
        .map(|species| trade::in_harness(&state_a.places[0], species))
        .collect();
    let mut veh_goods = vec![0_u64; dual_rules.goods.len()];
    veh_goods[oats] = oats_day_a * 24;
    veh_goods[barley] = req_d;
    let veh_animals = vec![0_u64; dual_rules.herd_species.len()];
    let veh_got = trade::preview_take_for_vehicle(
        &dual_rules,
        &state_a.places[0],
        entry_d.supply_view(&state_a.places[0]),
        &state_a.places[0].prices_milli,
        CLERGY,
        &veh_goods,
        &veh_animals,
        &entry_d.locks,
        &preview_d.sells,
        &preview_d.resolved_ownership,
        &unlocked_herds_d,
        &harnessed_d,
        entry_d.snapshot.food(),
        taste_d.as_ref(),
    )
    .unwrap();
    assert_eq!(veh_got.0[barley], req_d);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Tests cold-cache opening forecasts with malformed vehicles, competing invalid personal age, and nonempty estate locks."
)]
fn opening_forecast_with_malformed_vehicle_and_nonempty_locks_avoids_supply_init() {
    let rules = crate::fixtures::shipped();
    let fish = good(&rules, "white_fish");
    let key = trade::convert(fish);
    let short_way = timing(1);

    let mut home = crate::fixtures::place(&rules, 2);
    home.pops[CLERGY].stock[fish] = 20;
    home.pops[CLERGY]
        .consumption
        .stock_spoilage
        .set(key, 20_u128 * 300_000);
    let farm = add_building(&rules, &mut home, "monastery", 1);
    own(&mut home, farm, CLERGY, 1);
    let building_stock = crate::fixtures::target(&rules, &home, CLERGY, "white_fish") + 100;
    home.buildings[farm].stock[fish] = building_stock;
    home.buildings[farm]
        .recipe_state
        .stock_spoilage
        .set(key, u128::from(building_stock) * 400_000);
    let state = world(vec![home]);

    let run_opening = |rules_arg: &Rules, state_arg: &EconomyState, cargo_units: u64| {
        let entry = CachedPlace::build(rules_arg, state_arg, 0).unwrap();
        let view = entry
            .snapshot
            .trader_view(rules_arg, &state_arg.places[0], CLERGY);
        let (dest_want, dest_spare) = entry.snapshot.place_totals();
        let market = swap::HouseholdMarket {
            want: dest_want.to_vec(),
            surplus: dest_spare.to_vec(),
        };
        let mut evaluation = Evaluation {
            input: LookInputs {
                rules: rules_arg,
                state: state_arg,
                now: 0,
                opening: true,
                home: 0,
                pop: CLERGY,
                limit: 168,
                view: &view,
                wants: &[],
                cargo_goods: &cargo_goods(rules_arg, &view),
                available: None,
                makeable: None,
                home_snapshot: &entry.snapshot,
                home_entry: &entry,
                own_food_parties: &BTreeMap::new(),
            },
            journey: &mut |_, _, _, _, _| Ok(None),
            observer: &mut (),
            destination: 0,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &vec![0; rules_arg.goods.len()],
            orders: entry.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        let mut p = plan(rules_arg, 0);
        p.cargo[fish] = cargo_units;
        let expected = evaluation.forecast_outbound_reference(&p, &short_way);
        let got = evaluation.forecast_outbound(&p, &short_way);
        assert_eq!(got, expected);
        assert!(
            !entry.supply_initialized(),
            "outbound forecast must not initialize PlaceSupply or run vehicle most_needed()"
        );
        (got, entry)
    };

    // 1. Cold-cache opening forecast succeeds even when an unavailable vehicle names an unknown species.
    let mut bad_rules = rules.clone();
    bad_rules
        .vehicles
        .iter_mut()
        .find(|vehicle| !vehicle.animals.is_empty())
        .expect("shipped rules include an animal-drawn vehicle")
        .animals[0]
        .species = "unicorn".to_owned();
    let (res, entry) = run_opening(&bad_rules, &state, 30);
    assert!(res.is_ok());
    assert!(entry.supply(&bad_rules, &state.places[0]).is_err());

    // 2. With the same malformed vehicle and a competing invalid personal age, personal-age error wins.
    let mut bad_personal = state.clone();
    bad_personal.places[0].pops[CLERGY].stock[fish] = 0;
    bad_personal.places[0].pops[CLERGY]
        .consumption
        .stock_spoilage
        .set(key, 1);
    let (res, _) = run_opening(&bad_rules, &bad_personal, 10);
    assert_eq!(res.unwrap_err().problem, "invalid personal age");

    // 3. Cold-cache aged opening forecast with nonempty estate locks reuses the retained locked_view
    // without initializing PlaceSupply.
    let mut locked_state = state;
    locked_state.places[0].pops[CLERGY].id = 42;
    let mut hold = crate::contracts::EstateHold {
        pop: locked_state.places[0].pops[CLERGY].id,
        place: locked_state.places[0].id.clone(),
        ..Default::default()
    };
    hold.personal.insert(key, 5);
    locked_state.contracts.estates.insert(9, hold);
    let (res, entry) = run_opening(&rules, &locked_state, 30);
    assert!(res.is_ok());
    assert!(!entry.locks.is_empty());
    assert!(!std::ptr::eq(
        std::ptr::from_ref(entry.supply_view(&locked_state.places[0])),
        std::ptr::from_ref(&locked_state.places[0]),
    ));

    // 4. Complete opening Looker::look with nonempty estate locks exercises available_at and
    // heads_for_others_with_supply directly on CachedPlace's retained locked_view without
    // initializing PlaceSupply.
    let (tie_rules, mut locked_tie) = tie_fixture();
    locked_tie.places[0].pops[PEASANT].id = 42;
    let mut tie_hold = crate::contracts::EstateHold {
        pop: locked_tie.places[0].pops[PEASANT].id,
        place: locked_tie.places[0].id.clone(),
        ..Default::default()
    };
    tie_hold.personal.insert(0, 1);
    locked_tie.contracts.estates.insert(7, tie_hold);
    let mut cache = LookCache::new(locked_tie.places.len());
    let mut observed = Observed::default();
    let decision = Looker {
        rules: &tie_rules,
        state: &locked_tie,
        now: 240,
        ways: &mut TwoWays,
        observer: &mut observed,
        cache: &mut cache,
        opening: true,
        reason: "",
        chosen: None,
        rotation: None,
    }
    .look(0, PEASANT)
    .unwrap();
    assert!(decision.is_some());
    let home_cached = cache.places[0]
        .as_ref()
        .expect("opening look caches home place");
    assert!(!home_cached.locks.is_empty());
    assert!(!home_cached.supply_initialized());
    assert!(!std::ptr::eq(
        std::ptr::from_ref(home_cached.supply_view(&locked_tie.places[0])),
        std::ptr::from_ref(&locked_tie.places[0]),
    ));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Builds a mixed land+water journey fixture and verifies cached timing and forecast parity."
)]
fn mixed_mode_way_and_timing_cache_matches_journey_hours() {
    use crate::expedition::{Speed, Term};
    let mut rules = crate::fixtures::shipped();
    let land_kind = rules
        .vehicles
        .iter()
        .position(|vehicle| vehicle.id == "hand_cart")
        .expect("rules include hand_cart");
    let boat_kind = rules
        .vehicles
        .iter()
        .position(|vehicle| vehicle.id == "currach")
        .expect("rules include currach");
    // Size the currach so it fits aboard the hand_cart on land legs while hand_cart fits aboard currach on water legs.
    rules.vehicles[boat_kind].carried_g = Some(100_000);
    rules.vehicles[boat_kind].carried_ml = Some(400_000);
    let fish = good(&rules, "white_fish");
    let key = trade::convert(fish);
    let mut home = crate::fixtures::place(&rules, 2);
    home.pops[CLERGY].stock[fish] = 10;
    home.pops[CLERGY]
        .consumption
        .stock_spoilage
        .set(key, 10_u128 * 250_000);
    let mut dest = crate::fixtures::place(&rules, 2);
    dest.id = "dest".to_owned();
    let state = world(vec![home, dest]);
    let home_entry = CachedPlace::build(&rules, &state, 0).unwrap();
    let dest_entry = CachedPlace::build(&rules, &state, 1).unwrap();
    let view = home_entry
        .snapshot
        .trader_view(&rules, &state.places[0], CLERGY);
    let (dest_want, dest_spare) = dest_entry.snapshot.place_totals();
    let market = swap::HouseholdMarket {
        want: dest_want.to_vec(),
        surplus: dest_spare.to_vec(),
    };
    let mixed_leg = |mode: Mode, work: u64, speed: u64, fixed_h: u64| Leg {
        tide: None,
        mode,
        terms: vec![Term {
            work: whole(work),
            speed: Speed::Plain(speed),
        }],
        fixed: whole(fixed_h),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    };
    let out_journey = Journey {
        legs: vec![
            mixed_leg(Mode::Land, 3_000, 1_500, 1),
            mixed_leg(Mode::Water, 6_000, 2_000, 2),
        ],
        arrival: [0; 2],
    };
    let back_journey = Journey {
        legs: vec![
            mixed_leg(Mode::Water, 4_000, 2_000, 1),
            mixed_leg(Mode::Land, 6_000, 1_500, 2),
        ],
        arrival: [0; 2],
    };
    let mut calls = 0_usize;
    let mut journey_fn = |_from: &str, _to: &str, _: &Party, _: Modes, way: Way| {
        calls += 1;
        match way {
            Way::Out => Ok(Some(out_journey.clone())),
            Way::Back => Ok(Some(back_journey.clone())),
        }
    };
    let mut evaluation = Evaluation {
        input: LookInputs {
            rules: &rules,
            state: &state,
            now: 0,
            opening: false,
            home: 0,
            pop: CLERGY,
            limit: 168,
            view: &view,
            wants: &[],
            cargo_goods: &cargo_goods(&rules, &view),
            available: None,
            makeable: None,
            home_snapshot: &home_entry.snapshot,
            home_entry: &home_entry,
            own_food_parties: &BTreeMap::new(),
        },
        journey: &mut journey_fn,
        observer: &mut (),
        destination: 1,
        sellers: &[&market],
        offer: &market.surplus,
        spoken: &vec![0; rules.goods.len()],
        orders: dest_entry.snapshot.funded_orders(),
        food_parties: BTreeMap::new(),
        outbound_ages: BTreeMap::new(),
    };
    let vehicles = vec![
        ExpeditionVehicle {
            number: 1,
            kind: trade::convert(land_kind),
            worn_hours: whole(0),
        },
        ExpeditionVehicle {
            number: 2,
            kind: trade::convert(boat_kind),
            worn_hours: whole(0),
        },
    ];
    let shape = Shape {
        land: Some(Held {
            kind: land_kind,
            number: Some(1),
        }),
        boat: Some(Held {
            kind: boat_kind,
            number: Some(2),
        }),
        crew: Crew::Full,
        boat_only: false,
        out_only: None,
        back_only: None,
    };
    let empty = vec![0_u64; rules.goods.len()];
    let mut cargo = empty.clone();
    cargo[fish] = 5;
    let mut journey_cache = JourneyCache::default();
    let first = evaluation
        .timing_cached(
            &shape,
            &vehicles,
            10,
            &cargo,
            (&empty, 1),
            &empty,
            Some(&mut journey_cache),
        )
        .unwrap()
        .expect("mixed-mode timing succeeds");
    let second = evaluation
        .timing_cached(
            &shape,
            &vehicles,
            10,
            &cargo,
            (&empty, 1),
            &empty,
            Some(&mut journey_cache),
        )
        .unwrap()
        .expect("cached mixed-mode timing succeeds");
    assert!(std::rc::Rc::ptr_eq(&first.out, &second.out));
    assert!(std::rc::Rc::ptr_eq(&first.back, &second.back));
    assert_eq!(first.out_hours, second.out_hours);
    assert_eq!(first.land, second.land);
    assert_eq!(first.water, second.water);
    assert_eq!(first.travel, second.travel);

    let mode_hours = |journey: &Journey, pace: Paces, mode: Mode| -> Hours {
        let mut sum = whole(0);
        for leg in &journey.legs {
            if leg.mode == mode {
                sum += Journey {
                    legs: vec![leg.clone()],
                    arrival: [0; 2],
                }
                .hours(pace);
            }
        }
        sum
    };
    let expected_out_land = mode_hours(&out_journey, first.paces.0, Mode::Land);
    let expected_out_water = mode_hours(&out_journey, first.paces.0, Mode::Water);
    let expected_back_land = mode_hours(&back_journey, first.paces.1, Mode::Land);
    let expected_back_water = mode_hours(&back_journey, first.paces.1, Mode::Water);
    assert_eq!(first.out_hours, &expected_out_land + &expected_out_water);
    assert_eq!(first.land, &expected_out_land + &expected_back_land);
    assert_eq!(first.water, &expected_out_water + &expected_back_water);
    assert_ne!(first.land, first.water);
    assert_eq!(first.travel, &first.land + &first.water);
    let mut p = plan(&rules, 1);
    p.cargo[fish] = 5;
    assert_eq!(
        evaluation.forecast_outbound(&p, &first),
        evaluation.forecast_outbound_reference(&p, &first)
    );
    drop(evaluation);
    assert_eq!(calls, 2, "second timing_cached call must hit JourneyCache");
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Observed {
    events: Vec<LookEvent>,
    trace: Vec<String>,
}

impl LookObserver for Observed {
    fn observe(&mut self, event: LookEvent) {
        self.events.push(event);
    }

    fn tracing(&self) -> bool {
        true
    }

    fn trace(&mut self, line: &str) {
        self.trace.push(line.to_owned());
    }
}

struct TwoWays;

impl TwoWays {
    fn route(home: &str, other: &str) -> Option<Journey> {
        (home == "home" || other == "home").then(|| Journey {
            legs: vec![leg(Mode::Land, 6)],
            arrival: [0, 0],
        })
    }
}

impl Ways for TwoWays {
    fn neighbours(&self, _: &str, _: &str) -> bool {
        false
    }

    fn destinations(&mut self, home: &str, _: &Party) -> Result<Vec<String>, String> {
        Ok(if home == "home" {
            vec!["z-place".into(), "a-place".into()]
        } else {
            vec!["home".into()]
        })
    }

    fn journey(
        &mut self,
        home: &str,
        other: &str,
        _: &Party,
        _: Modes,
        _: Way,
    ) -> Result<Option<Journey>, String> {
        Ok(Self::route(home, other))
    }

    fn freeze(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String> {
        self.journey(home, other, party, modes, way)
    }
}

#[derive(Default)]
struct ParallelWays(AtomicUsize);

impl Ways for ParallelWays {
    fn neighbours(&self, a: &str, b: &str) -> bool {
        TwoWays.neighbours(a, b)
    }

    fn destinations(&mut self, home: &str, party: &Party) -> Result<Vec<String>, String> {
        TwoWays.destinations(home, party)
    }

    fn journey(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String> {
        TwoWays.journey(home, other, party, modes, way)
    }

    fn concurrent_journey(&mut self) -> Option<ConcurrentJourney<'_>> {
        Some(Box::new(|home, other, _, _, _| {
            assert!(rayon::current_thread_index().is_some());
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(TwoWays::route(home, other))
        }))
    }

    fn freeze(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String> {
        TwoWays.freeze(home, other, party, modes, way)
    }
}

fn tie_fixture() -> (Rules, EconomyState) {
    let mut rules = rules_with(&["ox_cart"]);
    let barley = good(&rules, "barley");
    rules.goods[barley].weight_g = 500;
    let home = home_place(&rules, "home", 40, 40);
    let mut first = dest_place(&rules, "z-place", 25, 100);
    spare(&rules, &mut first, CLERGY, "oats", 500);
    let mut second = first.clone();
    "a-place".clone_into(&mut second.id);
    let mut state = world(vec![home, first, second]);
    seed_planning_cells(&mut state);
    (rules, state)
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The tied-destination fixture compares serial and pooled live and opening choices together."
)]
fn destinations_tie_in_gain_and_time_on_both_pools_and_the_serial_network() {
    let (rules, state) = tie_fixture();
    let run = |ways: &mut dyn Ways| {
        let mut cache = LookCache::new(state.places.len());
        let mut observed = Observed::default();
        let decision = Looker {
            rules: &rules,
            state: &state,
            now: 240,
            ways,
            observer: &mut observed,
            cache: &mut cache,
            opening: false,
            reason: "",
            chosen: None,
            rotation: None,
        }
        .look(0, PEASANT)
        .unwrap();
        let snapshots: Vec<_> = cache
            .places
            .into_iter()
            .map(|slot| {
                slot.map(|entry| {
                    let (want, spare) = entry.snapshot.place_totals();
                    (
                        want.to_vec(),
                        spare.to_vec(),
                        entry.snapshot.funded_orders().clone(),
                    )
                })
            })
            .collect();
        (decision, observed, snapshots)
    };
    let serial = run(&mut TwoWays);
    let Some(Decision::Trade(plan)) = &serial.0 else {
        panic!("fixture chose no trip: {:?}", serial.1);
    };
    assert_eq!(
        plan.destination, 2,
        "a-place wins over the identical z-place"
    );
    assert_eq!(
        serial
            .1
            .events
            .iter()
            .filter(|&&event| event == LookEvent::Destination)
            .count(),
        2
    );
    assert_eq!(serial.1.trace.len(), 1);
    assert!(serial.2.iter().all(Option::is_some));
    for threads in [1, 8] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let parallel = pool.install(|| {
            let mut ways = ParallelWays::default();
            let result = run(&mut ways);
            assert!(ways.0.load(Ordering::Relaxed) > 0);
            result
        });
        assert_eq!(serial, parallel);
    }
    let first_looks = |ways: &mut dyn Ways| {
        let mut state = state.clone();
        let handoff = crate::fixtures::no_imports(&rules, &mut state);
        let first = ck_sim::GameTime::from_date(ck_sim::Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 6,
        })
        .unwrap()
        .hours();
        let mut observed = Observed::default();
        let report = crate::run_opening(
            &rules,
            &mut state,
            &handoff,
            None,
            first,
            42,
            ways,
            &mut observed,
        )
        .unwrap();
        (report, state, observed)
    };
    let serial_opening = first_looks(&mut TwoWays);
    assert!(serial_opening.2.events.contains(&LookEvent::Destination));
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(8)
        .build()
        .unwrap();
    let parallel_opening = pool.install(|| {
        let mut ways = ParallelWays::default();
        let result = first_looks(&mut ways);
        assert!(ways.0.load(Ordering::Relaxed) > 0);
        result
    });
    assert_eq!(serial_opening, parallel_opening);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The same outcomes exercise the complete prefix and destination ranking contract."
)]
fn gathering_preserves_the_observer_and_cache_prefix_and_ranks_the_successes() {
    let (rules, mut state) = tie_fixture();
    let mut later = state.places[1].clone();
    "later".clone_into(&mut later.id);
    state.places.push(later.clone());
    "already cached".clone_into(&mut later.id);
    state.places.push(later);
    let snapshot = |destination| CachedPlace::build(&rules, &state, destination).unwrap();
    let worked = |destination, gain, hours| Worked {
        plan: plan(&rules, destination),
        shape: Shape {
            land: None,
            boat: None,
            crew: Crew::Foot(1),
            boat_only: false,
            out_only: None,
            back_only: None,
        },
        cost: 0,
        gain,
        hours: whole(hours),
        paces: (Paces::uniform(1000), Paces::uniform(1000)),
        new: Vec::new(),
        parts: Vec::new(),
        yearly: 0,
    };
    let early = missing_data("trade.look.journey".into(), "earliest");
    let late = missing_data("trade.look.journey".into(), "later");
    let outcome = |destination, snapshot, worked, event| {
        let mut events = DestinationEvents::default();
        events.observe(LookEvent::Destination);
        if let Some(event) = event {
            events.observe(event);
        }
        DestinationOutcome {
            destination,
            events,
            snapshot,
            worked,
        }
    };
    for existing in [false, true] {
        let mut cache = LookCache::new(state.places.len());
        if existing {
            cache.insert(4, snapshot(4));
        }
        let prior = cache.places[4]
            .as_ref()
            .map(|entry| entry.snapshot.funded_orders().as_ptr());
        let mut observer = Observed::default();
        // The later error is found first and the later successful snapshot is
        // built before the earlier destination reports its failure.
        let later_error = outcome(4, None, Err(late.clone()), None);
        let later_success = outcome(
            3,
            Some(snapshot(3)),
            Ok(Some(worked(3, 11, 2))),
            Some(LookEvent::Plan),
        );
        let failed = outcome(
            2,
            Some(snapshot(2)),
            Err(early.clone()),
            Some(LookEvent::Refused),
        );
        let first = outcome(
            1,
            Some(snapshot(1)),
            Ok(Some(worked(1, 9, 3))),
            Some(LookEvent::Plan),
        );
        let mut best = None;
        assert_eq!(
            gather_destinations(
                &state,
                &mut cache,
                &mut observer,
                &mut best,
                [first, failed, later_success, later_error]
            ),
            Err(early.clone()),
        );
        assert_eq!(
            observer.events,
            [
                LookEvent::Destination,
                LookEvent::Plan,
                LookEvent::Destination,
                LookEvent::Refused
            ]
        );
        assert!(cache.places[1].is_some() && cache.places[2].is_some());
        assert!(cache.places[3].is_none());
        assert_eq!(
            cache.places[4]
                .as_ref()
                .map(|entry| entry.snapshot.funded_orders().as_ptr()),
            prior
        );
    }
    let mut cache = LookCache::new(state.places.len());
    let mut observer = Observed::default();
    let mut best = None;
    let failed = outcome(1, None, Err(early.clone()), None);
    assert_eq!(
        gather_destinations(&state, &mut cache, &mut observer, &mut best, [failed]),
        Err(early)
    );
    assert!(cache.places[1].is_none());
    assert_eq!(observer.events, [LookEvent::Destination]);

    for (gain, hours, winner) in [(11, 9, 2), (9, 1, 1), (10, 2, 2), (10, 4, 1), (10, 3, 2)] {
        let mut cache = LookCache::new(state.places.len());
        let mut best = None;
        let second = outcome(
            2,
            Some(snapshot(2)),
            Ok(Some(worked(2, gain, hours))),
            Some(LookEvent::Plan),
        );
        let first = outcome(
            1,
            Some(snapshot(1)),
            Ok(Some(worked(1, 10, 3))),
            Some(LookEvent::Plan),
        );
        gather_destinations(&state, &mut cache, &mut (), &mut best, [first, second]).unwrap();
        assert_eq!(best.unwrap().0, winner);
        assert!(cache.places[1].is_some() && cache.places[2].is_some());
    }
}

/// The check a trader asks for each load it tries, prepared once, takes just the loads that the packer takes.
#[test]
fn the_prepared_leg_takes_the_loads_the_packer_takes() {
    let rules = rules_with(&["ox_cart", "covered_wagon", "simple_barge", "currach"]);
    let vehicle = |id: &str, number| {
        let kind = rules.vehicles.iter().position(|kind| kind.id == id);
        ExpeditionVehicle {
            number,
            kind: trade::convert(kind.unwrap()),
            worn_hours: whole(0),
        }
    };
    let goods = ["barley", "white_fish", "cattle", "wool"].map(|id| good(&rules, id));
    let wagon = || vec![vehicle("covered_wagon", 1), vehicle("currach", 2)];
    let barge = || vec![vehicle("ox_cart", 1), vehicle("simple_barge", 2)];
    // The last three cannot leave at all: too few people for the crew, nobody to row on foot, and a cart that swims.
    let trips = [
        (Mode::Land, vec![], 3, true),
        (Mode::Land, wagon(), 5, true),
        (Mode::Water, barge(), 5, true),
        (Mode::Land, wagon(), 0, false),
        (Mode::Water, vec![], 3, false),
        (Mode::Water, vec![vehicle("ox_cart", 1)], 5, false),
    ];
    for (mode, vehicles, people, leaves) in trips {
        let mut supplies = vec![0; rules.goods.len()];
        supplies[goods[1]] = 1;
        let leg = LegFit::new(&rules, &vehicles, people, &supplies, mode);
        let (mut taken, mut refused) = (0, 0);
        let mut load = vec![0; rules.goods.len()];
        let steps = goods.map(|good| {
            let most = carrier_bound(&rules, &vehicles, people, good, mode);
            [0, 1, most / 3, most / 2, most, most.saturating_add(1)]
        });
        for turn in 0..6_usize.pow(4) {
            for (place, good) in goods.iter().enumerate() {
                load[*good] = steps[place][turn / 6_usize.pow(trade::convert(place)) % 6];
            }
            let packed = assign_leg(&rules, &vehicles, people, &load, &supplies, mode).is_some();
            assert_eq!(leg.fits(&load), packed, "{mode:?} {load:?}");
            if packed {
                taken += 1;
            } else {
                refused += 1;
            }
        }
        assert_eq!(taken > 0, leaves, "{mode:?} {people}");
        assert!(refused > 0, "{mode:?} {people}");
        // A supply that is a live animal is never packed.
        supplies[goods[2]] = 1;
        let leg = LegFit::new(&rules, &vehicles, people, &supplies, mode);
        assert!(!leg.fits(&vec![0; rules.goods.len()]));
    }
}
