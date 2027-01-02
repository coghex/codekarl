//! Journey shapes, perishable food, and demand forecasts.

use super::*;

pub(super) struct NoWays;

impl Ways for NoWays {
    fn neighbours(&self, _: &str, _: &str) -> bool {
        false
    }
    fn destinations(&mut self, _: &str, _: &Party) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
    fn journey(
        &mut self,
        _: &str,
        _: &str,
        _: &Party,
        _: Modes,
        _: Way,
    ) -> Result<Option<Journey>, String> {
        Ok(Some(Journey {
            legs: vec![Leg {
                tide: None,
                mode: Mode::Land,
                terms: Vec::new(),
                fixed: whole(1),
                delays: crate::expedition::Delays::Along,
                key: [0; 4],
                along: Vec::new(),
                path: Vec::new(),
            }],
            arrival: [0, 0],
        }))
    }
    fn freeze(
        &mut self,
        _: &str,
        _: &str,
        _: &Party,
        _: Modes,
        _: Way,
    ) -> Result<Option<Journey>, String> {
        Ok(None)
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture times and values the real loaded return trip."
)]
fn chooser_forecast_packs_purchases_before_unsold_cargo() {
    use crate::fixtures::{self, CLERGY, PEASANT};
    let mut rules = fixtures::rules_with(&[]);
    for good in &mut rules.goods {
        good.weight_g = 1;
        good.volume_ml = 1;
    }
    rules.expedition.pack_g = 10;
    rules.expedition.pack_ml = 10;
    let home = ck_economy_consumption::fixtures::home_place(&rules, "home", 8, 8);
    let mut dest = ck_economy_consumption::fixtures::dest_place(&rules, "dest", 30, 50);
    ck_economy_consumption::fixtures::spare(&rules, &mut dest, CLERGY, "oats", 1000);
    fixtures::set_price(&rules, &mut dest, "barley", 20);
    fixtures::set_price(&rules, &mut dest, "white_fish", 5);
    let state = fixtures::world(vec![home, dest]);
    let fish = fixtures::good(&rules, "white_fish");
    let barley = fixtures::good(&rules, "barley");
    let (dest_want, dest_spare) = swap::place_totals(&rules, &state.places[1]).unwrap();
    let view = swap::trader_view(&rules, &state.places[0], PEASANT).unwrap();
    let wants = [Want {
        good: fish,
        deficit: 8,
        tier: 0,
        share_pm: 1000,
    }];
    let spoken = vec![0; rules.goods.len()];
    let leg = Leg {
        tide: None,
        mode: Mode::Land,
        terms: Vec::new(),
        fixed: whole(1),
        delays: crate::expedition::Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    };
    let mut plan = Plan {
        market_days: 1,
        back_load: None,
        planning_food: crate::food_expedition::FoodRoster::default(),
        planned_food_kcal: 0,
        destination: 1,
        out: vec![leg.clone()],
        back: vec![leg],
        vehicles: Vec::new(),
        people: vec![(u32::try_from(PEASANT).unwrap(), 1)],
        cargo: vec![0; rules.goods.len()],
        wanted: vec![0; rules.goods.len()],
        supplies: vec![0; rules.goods.len()],
        arrival: None,
    };
    plan.cargo[barley] = 8;
    plan.wanted[fish] = 8;
    let mut ways = NoWays;
    let mut cache = LookCache::new(state.places.len());
    let looker = Looker {
        rules: &rules,
        state: &state,
        now: 0,
        ways: &mut ways,
        observer: &mut (),
        cache: &mut cache,
        opening: false,
        reason: "",
        chosen: None,
        rotation: None,
    };
    let home = CachedPlace::build(looker.rules, looker.state, 0).unwrap();
    let destination = CachedPlace::build(looker.rules, looker.state, 1).unwrap();
    let mut journey = |home: &str, other: &str, party: &Party, modes, way| {
        looker.ways.journey(home, other, party, modes, way)
    };
    let market = swap::HouseholdMarket {
        want: dest_want,
        surplus: dest_spare,
    };
    let mut evaluation = Evaluation {
        input: LookInputs {
            rules: looker.rules,
            state: looker.state,
            now: looker.now,
            opening: looker.opening,
            home: 0,
            pop: PEASANT,
            limit: 48,
            view: &view,
            wants: &wants,
            cargo_goods: &cargo_goods(looker.rules, &view),
            available: None,
            makeable: None,
            home_snapshot: &home.snapshot,
            home_entry: &home,
            own_food_parties: &BTreeMap::new(),
        },
        journey: &mut journey,
        observer: looker.observer,
        destination: 1,
        sellers: &[&market],
        offer: &market.surplus,
        spoken: &spoken,
        orders: destination.snapshot.funded_orders(),
        food_parties: BTreeMap::new(),
        outbound_ages: BTreeMap::new(),
    };
    let (received, loaded, _) = evaluation.exchange(&[], &plan, &plan.cargo);
    assert_eq!(received[fish], 8);
    assert_eq!(loaded[fish], 8);
    assert_eq!(loaded[barley], 2);
    assert_eq!(plan.cargo[barley] - loaded[barley], 6);
    let shape = Shape {
        land: None,
        boat: None,
        crew: Crew::Foot(1),
        boat_only: false,
        out_only: None,
        back_only: None,
    };
    let timing = evaluation
        .timing(&shape, &[], 1, &plan.cargo, (&loaded, 1), &plan.supplies)
        .unwrap()
        .expect("the actual return load fits and can be timed");
    assert_eq!(timing.back.legs.len(), 1);
    let gained = worth(&state.places[0], &received)
        - i128::from(6_u8) * i128::try_from(price(&state.places[0], barley)).unwrap();
    assert_eq!(gained, 26_000);
}

#[test]
fn ck539_counts_fresh_food_with_separate_opened_and_unopened_ages() {
    let rules = crate::fixtures::shipped();
    let mut fish = rules.goods[crate::fixtures::good(&rules, "white_fish")].clone();
    assert_eq!((fish.kcal, fish.spoil_ppm), (370, 300_000));
    for (burn, days, units) in [(370_u64, 3, 3), (370, 5, 8), (2800, 3, 34)] {
        let lower = (burn * days).div_ceil(fish.kcal);
        assert_eq!(
            perishable_count(&fish, lower..=60, 12, 18 + (days - 1) * 24, burn, |_| Some(
                true
            )),
            Some(FoodCount::Feeds(units))
        );
        assert_eq!(
            perishable_count(
                &fish,
                lower..=units - 1,
                12,
                18 + (days - 1) * 24,
                burn,
                |_| Some(true)
            ),
            Some(FoodCount::None)
        );
    }
    fish.spoil_ppm = 700_000;
    for (count, covers) in [
        (3, false),
        (4, false),
        (5, false),
        (6, true),
        (7, true),
        (8, false),
    ] {
        assert_eq!(
            crate::food_expedition::fresh_supplies_feed(&fish, count, 12, 66, 370),
            Some(covers)
        );
    }
}

#[test]
fn ck539_passes_over_food_that_feeds_but_does_not_pack() {
    let kinds = ["hand_cart", "ox_cart", "covered_wagon"];
    let mut rules = crate::fixtures::rules_with(&kinds);
    let vehicles = kinds
        .iter()
        .zip([(3, 13), (10, 14), (2, 18)])
        .enumerate()
        .map(|(index, (id, (ml, g)))| {
            let kind = rules
                .vehicles
                .iter()
                .position(|vehicle| vehicle.id == *id)
                .unwrap();
            rules.vehicles[kind].carries_ml = ml;
            rules.vehicles[kind].carries_g = g;
            ExpeditionVehicle {
                number: index as u64 + 1,
                kind: trade::convert(kind),
                worn_hours: whole(0),
            }
        })
        .collect::<Vec<_>>();
    // The unequal convoy from expedition_tests.rs, with its fixed load as wear goods.
    for (id, ml, g) in [
        ("oats", 2, 5),
        ("barley", 1, 9),
        ("white_fish", 1, 5),
        ("hides", 1, 1),
    ] {
        let index = crate::fixtures::good(&rules, id);
        rules.goods[index].volume_ml = ml;
        rules.goods[index].weight_g = g;
    }
    let oats = crate::fixtures::good(&rules, "oats");
    rules.goods[oats].kcal = 370;
    rules.goods[oats].spoil_ppm = 300_000;
    let empty = vec![0; rules.goods.len()];
    let mut supplies = empty.clone();
    for (id, count) in [("barley", 2), ("white_fish", 1), ("hides", 3)] {
        supplies[crate::fixtures::good(&rules, id)] = count;
    }
    let mut packs = |count| {
        supplies[oats] = count;
        Some(assign_leg(&rules, &vehicles, 3, &empty, &supplies, Mode::Land).is_some())
    };
    assert_eq!(
        crate::food_expedition::fresh_supplies_feed(&rules.goods[oats], 2, 12, 42, 370),
        Some(true)
    );
    assert_eq!(packs(2), Some(false));
    assert_eq!(
        perishable_count(&rules.goods[oats], 2..=3, 12, 42, 370, &mut packs),
        Some(FoodCount::Feeds(3))
    );
    assert_eq!(
        perishable_count(&rules.goods[oats], 2..=2, 12, 42, 370, packs),
        Some(FoodCount::None)
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One chooser fixture follows the outbound, stay, and return balances."
)]
fn ck518_chooser_forecasts_outbound_spoilage() {
    use crate::fixtures::{self, CLERGY, PEASANT};
    let mut rules = fixtures::rules_with(&[]);
    for good in &mut rules.goods {
        good.weight_g = 1;
        good.volume_ml = 1;
    }
    rules.expedition.pack_g = 10;
    rules.expedition.pack_ml = 10;
    let barley = fixtures::good(&rules, "barley");
    let mut home = ck_economy_consumption::fixtures::home_place(&rules, "home", 8, 8);
    home.pops[PEASANT].stock[barley] = 100;
    let mut dest = ck_economy_consumption::fixtures::dest_place(&rules, "dest", 30, 50);
    ck_economy_consumption::fixtures::spare(&rules, &mut dest, CLERGY, "oats", 1000);
    fixtures::set_price(&rules, &mut dest, "barley", 20);
    fixtures::set_price(&rules, &mut dest, "white_fish", 5);
    rules.goods[barley].spoil_ppm = 300_000;
    let fish = fixtures::good(&rules, "white_fish");
    rules.goods[fish].spoil_ppm = 300_000;
    let state = fixtures::world(vec![home, dest]);
    let barley = fixtures::good(&rules, "barley");
    let (dest_want, dest_spare) = swap::place_totals(&rules, &state.places[1]).unwrap();
    let view = swap::trader_view(&rules, &state.places[0], PEASANT).unwrap();
    let wants = [Want {
        good: fish,
        deficit: 8,
        tier: 0,
        share_pm: 1000,
    }];
    let spoken = vec![0; rules.goods.len()];
    let leg = Leg {
        tide: None,
        mode: Mode::Land,
        terms: Vec::new(),
        fixed: whole(1),
        delays: crate::expedition::Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    };
    let mut plan = Plan {
        market_days: 1,
        back_load: None,
        planning_food: crate::food_expedition::FoodRoster::default(),
        planned_food_kcal: 0,
        destination: 1,
        out: vec![leg.clone()],
        back: vec![leg],
        vehicles: Vec::new(),
        people: vec![(u32::try_from(PEASANT).unwrap(), 1)],
        cargo: vec![0; rules.goods.len()],
        wanted: vec![0; rules.goods.len()],
        supplies: vec![0; rules.goods.len()],
        arrival: None,
    };
    plan.cargo[barley] = 8;
    plan.wanted[fish] = 8;
    let mut ways = NoWays;
    let mut observer = ();
    let mut cache = LookCache::new(state.places.len());
    let looker = Looker {
        rules: &rules,
        state: &state,
        now: 0,
        ways: &mut ways,
        observer: &mut observer,
        cache: &mut cache,
        opening: false,
        reason: "",
        chosen: None,
        rotation: None,
    };
    let home = CachedPlace::build(looker.rules, looker.state, 0).unwrap();
    let destination = CachedPlace::build(looker.rules, looker.state, 1).unwrap();
    let mut journey = |home: &str, other: &str, party: &Party, modes, way| {
        looker.ways.journey(home, other, party, modes, way)
    };
    let market = swap::HouseholdMarket {
        want: dest_want,
        surplus: dest_spare,
    };
    let mut evaluation = Evaluation {
        input: LookInputs {
            rules: looker.rules,
            state: looker.state,
            now: looker.now,
            opening: looker.opening,
            home: 0,
            pop: PEASANT,
            limit: 48,
            view: &view,
            wants: &wants,
            cargo_goods: &cargo_goods(looker.rules, &view),
            available: None,
            makeable: None,
            home_snapshot: &home.snapshot,
            home_entry: &home,
            own_food_parties: &BTreeMap::new(),
        },
        journey: &mut journey,
        observer: looker.observer,
        destination: 1,
        sellers: &[&market],
        offer: &market.surplus,
        spoken: &spoken,
        orders: destination.snapshot.funded_orders(),
        food_parties: BTreeMap::new(),
        outbound_ages: BTreeMap::new(),
    };
    let (_received, loaded, _) = evaluation.exchange(&[], &plan, &plan.cargo);
    let shape = Shape {
        land: None,
        boat: None,
        crew: Crew::Foot(1),
        boat_only: false,
        out_only: None,
        back_only: None,
    };
    let timing = evaluation
        .timing(&shape, &[], 1, &plan.cargo, (&loaded, 1), &plan.supplies)
        .unwrap()
        .expect("the actual return load fits and can be timed");
    plan.cargo[barley] = 100;
    let mut projection = timing;
    std::rc::Rc::make_mut(&mut projection.out).legs[0].fixed = whole(59);
    projection.out_hours = projection.out.hours(projection.paces.0);
    assert_eq!(
        evaluation.forecast_outbound(&plan, &projection).unwrap().0[barley],
        35
    );
    let empty = vec![0_u64; rules.goods.len()];
    let mut bought = empty.clone();
    bought[fish] = 10;
    let (loaded, _, _, live_bought) = evaluation
        .departure_load(
            &[],
            &plan,
            &empty,
            &crate::spoilage::Ages::default(),
            &empty,
            &bought,
            3,
        )
        .unwrap()
        .unwrap();
    assert_eq!((bought[fish], live_bought[fish], loaded[fish]), (10, 7, 7));
    let arrival = crate::spoilage::forecast_market_receipts(10, 300_000, 3, 1)
        .unwrap()
        .0;
    assert_eq!(arrival, 5);
    assert_eq!(i64::try_from(arrival).unwrap() - 8, -3);
    let oats = fixtures::good(&rules, "oats");
    let mut outbound = empty.clone();
    let mut payment = empty.clone();
    let mut receipts = empty.clone();
    outbound[fish] = 5;
    payment[fish] = 2;
    receipts[oats] = 4;
    let (loaded, unsold, ages, _) = evaluation
        .departure_load(
            &[],
            &plan,
            &outbound,
            &crate::spoilage::Ages::default(),
            &payment,
            &receipts,
            2,
        )
        .unwrap()
        .unwrap();
    assert_eq!((loaded[oats], loaded[fish], unsold[fish]), (4, 2, 2));
    assert_eq!(ages.get(u32::try_from(fish).unwrap()), 133_334);
    outbound[fish] = 8;
    payment[fish] = 8;
    assert!(
        evaluation
            .departure_load(
                &[],
                &plan,
                &outbound,
                &crate::spoilage::Ages::default(),
                &payment,
                &receipts,
                2
            )
            .unwrap()
            .is_none()
    );
    outbound[fish] = 9;
    let (_, unsold, _, _) = evaluation
        .departure_load(
            &[],
            &plan,
            &outbound,
            &crate::spoilage::Ages::default(),
            &payment,
            &receipts,
            2,
        )
        .unwrap()
        .unwrap();
    assert_eq!(unsold[fish], 0);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one fixture follows the same forecast across the saved day snapshot"
)]
fn ck462_direct_forecast_uses_the_saved_day_presence_for_trial_demand() {
    use crate::fixtures::{self, CLERGY, PEASANT};
    use ck_sim::Canonical;
    let mut rules = fixtures::rules_with(&[]);
    for good in &mut rules.goods {
        good.weight_g = 1;
        good.volume_ml = 1;
    }
    rules.expedition.pack_g = 100;
    rules.expedition.pack_ml = 100;
    let home = ck_economy_consumption::fixtures::home_place(&rules, "home", 8, 8);
    let mut dest = ck_economy_consumption::fixtures::dest_place(&rules, "dest", 30, 50);
    let fish = fixtures::good(&rules, "white_fish");
    let barley = fixtures::good(&rules, "barley");
    let wool = fixtures::good(&rules, "wool");
    for pop in &mut dest.pops {
        pop.stock[barley] = 0;
        pop.stock[wool] = 1_000_000;
    }
    ck_economy_consumption::fixtures::spare(&rules, &mut dest, CLERGY, "white_fish", 1000);
    fixtures::set_price(&rules, &mut dest, "barley", 20);
    fixtures::set_price(&rules, &mut dest, "white_fish", 5);
    let mut state = fixtures::world(vec![home, dest]);
    let ids: Vec<_> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut culture = crate::culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &crate::culture_goods::Defaults::default(),
    );
    culture[barley].known = false;
    state
        .culture_goods
        .insert(state.places[1].pops[0].culture.clone(), culture);
    let base: Vec<_> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let wanted = vec![true; rules.goods.len()];
    let mut present = vec![false; rules.goods.len()];
    ck_economy_market::internal::good_market::snapshot(
        &mut state.places[1].market,
        &present,
        &wanted,
        &base,
        365,
    )
    .unwrap();
    present[barley] = true;
    ck_economy_market::internal::good_market::enter_present(
        &mut state.places[1].market,
        &present,
        &base,
    )
    .unwrap();
    state.places[1].market =
        crate::good_market::Market::from_bytes(&state.places[1].market.to_bytes().unwrap())
            .unwrap();
    let leg = Leg {
        mode: Mode::Land,
        tide: None,
        terms: Vec::new(),
        fixed: whole(1),
        delays: crate::expedition::Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    };
    let mut plan = Plan {
        market_days: 1,
        back_load: None,
        planning_food: crate::food_expedition::FoodRoster::default(),
        planned_food_kcal: 0,
        destination: 1,
        out: vec![leg.clone()],
        back: vec![leg],
        vehicles: Vec::new(),
        people: vec![(u32::try_from(PEASANT).unwrap(), 1)],
        cargo: vec![0; rules.goods.len()],
        wanted: vec![0; rules.goods.len()],
        supplies: vec![0; rules.goods.len()],
        arrival: None,
    };
    plan.cargo[barley] = 8;
    plan.wanted[fish] = 8;
    let forecast = |state: &EconomyState| {
        let day = look_taste(&rules, state, &state.places[1], None).unwrap();
        let taste = day.as_ref().map(LookTaste::snapshot);
        let (dest_want, mut dest_spare) =
            swap::place_totals_with_taste(&rules, &state.places[1], taste.as_ref()).unwrap();
        // Isolate the destination's funded demand from the separately calculated supply.
        dest_spare[fish] = 1000;
        let view = swap::trader_view(&rules, &state.places[0], PEASANT).unwrap();
        let wants = [Want {
            good: fish,
            deficit: 8,
            tier: 0,
            share_pm: 1000,
        }];
        let spoken = vec![0; rules.goods.len()];
        let mut ways = NoWays;
        let mut observer = ();
        let mut cache = LookCache::new(state.places.len());
        let looker = Looker {
            rules: &rules,
            state,
            now: 100,
            ways: &mut ways,
            observer: &mut observer,
            cache: &mut cache,
            opening: false,
            reason: "",
            chosen: None,
            rotation: None,
        };
        let home = CachedPlace::build(looker.rules, looker.state, 0).unwrap();
        let destination = CachedPlace::build(looker.rules, looker.state, 1).unwrap();
        let mut journey = |home: &str, other: &str, party: &Party, modes, way| {
            looker.ways.journey(home, other, party, modes, way)
        };
        let market = swap::HouseholdMarket {
            want: dest_want,
            surplus: dest_spare,
        };
        let evaluation = Evaluation {
            input: LookInputs {
                rules: looker.rules,
                state: looker.state,
                now: looker.now,
                opening: looker.opening,
                home: 0,
                pop: PEASANT,
                limit: 48,
                view: &view,
                wants: &wants,
                cargo_goods: &cargo_goods(looker.rules, &view),
                available: None,
                makeable: None,
                home_snapshot: &home.snapshot,
                home_entry: &home,
                own_food_parties: &BTreeMap::new(),
            },
            journey: &mut journey,
            observer: looker.observer,
            destination: 1,
            sellers: &[&market],
            offer: &market.surplus,
            spoken: &spoken,
            orders: destination.snapshot.funded_orders(),
            food_parties: BTreeMap::new(),
            outbound_ages: BTreeMap::new(),
        };
        evaluation.exchange(&[], &plan, &plan.cargo).0[fish]
    };
    assert_eq!(
        forecast(&state),
        0,
        "late presence is not in today's forecast"
    );
    ck_economy_market::internal::good_market::snapshot(
        &mut state.places[1].market,
        &present,
        &wanted,
        &base,
        365,
    )
    .unwrap();
    assert!(
        forecast(&state) > 0,
        "the next day's funded trial can pay for fish"
    );
}

fn mixed(out_only: Option<Mode>, back_only: Option<Mode>) -> Shape {
    let held = Held {
        kind: 0,
        number: Some(1),
    };
    Shape {
        land: Some(held),
        boat: Some(held),
        crew: Crew::Full,
        boat_only: false,
        out_only,
        back_only,
    }
}

#[test]
fn each_way_of_a_land_vehicle_with_a_boat_has_the_modes_its_own_itinerary_may_use() {
    // A trip can go out wholly by land with the payment fitted to land, and come home wholly by water with the return fitted to
    // water: the two directions are restricted independently (11d.2: feasibility on each itinerary's legs).
    let shape = mixed(Some(Mode::Land), Some(Mode::Water));
    assert_eq!(shape.modes_for(Way::Out), [Mode::Land]);
    assert_eq!(shape.modes_for(Way::Back), [Mode::Water]);
    let free = mixed(None, Some(Mode::Land));
    assert_eq!(free.modes_for(Way::Out), [Mode::Land, Mode::Water]);
    assert_eq!(free.modes_for(Way::Back), [Mode::Land]);
    let mut boat_alone = mixed(None, None);
    boat_alone.land = None;
    boat_alone.boat_only = true;
    assert_eq!(boat_alone.modes_for(Way::Out), [Mode::Water]);
}
