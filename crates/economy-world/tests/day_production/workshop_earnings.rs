//! Whole-day workshop earnings tests (moved from `ck-economy` in CK-924).

use ck_economy_consumption::fixtures::{settle_the_rest, spare, want};
use std::collections::BTreeMap;

use ck_economy::internal::testing::set_supper_last_completed;
use ck_economy::internal::workshop_earnings::close_quarters;
use ck_economy::workshop_earnings::WorkshopEarnings;
use ck_economy_consumption::internal::testing::plan_place_morning_at;
use ck_economy_market::internal::testing::{
    fill_payment, fill_price_milli, run_noon_market_traced,
};
use ck_economy_production::internal::testing::pay_committed_wages;
use ck_economy_world::fixtures::{rules as base_rules, world as fixture_world};
use ck_sim::exact_ratio::ExactRatio;
use contracts::{ContractBook, PlaceEstateLocks, Resource};

use super::*;

fn on(year: u16, month: u8, day: u8) -> Date {
    Date {
        year,
        month,
        day,
        hour: 12,
    }
}

/// A wright of `levels` full levels that the first pop opened and nobody works.
fn wright(rules: &Rules, place: &mut PlaceState, levels: u32) -> usize {
    let index = add_building(rules, place, "wright", levels);
    let building = &mut place.buildings[index];
    building.method_levels = vec![levels];
    sync_levels(rules, building);
    building.units = levels * 5;
    building.condition.value = 90_000;
    building.opening_owner = Some(0);
    index
}

fn record(quarters: [i64; 4], filled: u8, running: i64, full: bool) -> WorkshopEarnings {
    WorkshopEarnings::test_new(quarters, filled, running, full, 0)
}

fn daily(rules: &Rules, state: &mut EconomyState, date: Date) -> Result<(), DataError> {
    run_daily_economy_with_land(
        rules,
        state,
        date,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::from([("fixture".to_owned(), LandCounts::default())]),
    )
    .map(|_| ())
}

fn world(rules: &Rules, mut place: PlaceState) -> EconomyState {
    prepare_test_people(&mut place);
    place
        .month_opening_prices_milli
        .clone_from(&place.prices_milli);
    let mut state = fixture_world(vec![place]);
    rehydrate_market_prices(rules, &mut state).unwrap();
    save_fixture_prices(&mut state);
    state
}

/// Every day of January to March 770, one of which is the building's look day.
fn look_through_the_quarter(rules: &Rules, state: &mut EconomyState) {
    let land = LandCounts::default();
    for month in 1..=3 {
        for day in 1..=ck_sim::days_in_month(770, month).unwrap() {
            let date = on(770, month, day);
            ck_economy_switching::internal::plan_place_switches(
                rules,
                &mut state.places[0],
                &land,
                date,
                0,
                None,
                &ContractBook::default(),
            )
            .unwrap();
        }
    }
}

#[test]
fn a_workshop_shrinks_only_after_four_counted_quarters_that_lost() {
    let rules = shipped();
    // The look: a sum of -1 plans a downsize, 0 does not, and three quarters never do.
    let look = |earnings: WorkshopEarnings, reload: bool| {
        let mut place = place(&rules, 1);
        let index = wright(&rules, &mut place, 1);
        place.buildings[index].earnings = earnings;
        let mut state = world(&rules, place);
        if reload {
            state = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
            rehydrate_market_prices(&rules, &mut state).unwrap();
            assert_eq!(state.places[0].buildings[index].earnings, earnings);
        }
        look_through_the_quarter(&rules, &mut state);
        let planned = state.places[0].buildings[index].planned_move.clone();
        planned.map(|plan| plan.downsize)
    };
    assert_eq!(
        look(record([5, -7, 4, -3], 4, 900, true), true),
        Some(Some(vec![0]))
    );
    assert_eq!(look(record([5, -7, 4, -2], 4, -900, true), false), None);
    assert_eq!(look(record([-900, -900, -900, 0], 3, 0, true), false), None);

    // The step on the first day of a quarter.
    let mut place = place(&rules, 1);
    let index = wright(&rules, &mut place, 2);
    let mut step = |before: WorkshopEarnings, date: Date| {
        place.buildings[index].earnings = before;
        close_quarters(&rules, &mut place, date).unwrap();
        place.buildings[index].earnings
    };
    let january = on(769, 1, 1);
    assert_eq!(
        step(record([0; 4], 0, 70, false), january),
        record([0; 4], 0, 0, true)
    );
    assert_eq!(
        step(record([3, 2, 1, 0], 3, 4, true), january),
        record([4, 3, 2, 1], 4, 0, true)
    );
    assert_eq!(
        step(record([4, 3, 2, 1], 4, 0, true), january),
        record([0, 4, 3, 2], 4, 0, true)
    );
    let other = record([4, 3, 2, 1], 4, 9, true);
    assert_eq!(step(other, on(769, 2, 1)), other);
    assert_eq!(step(other, on(769, 1, 2)), other);

    // A real 1 April: the downsize empties the record before that day's upkeep, which the step then throws away.
    // The beams in its store are counted anew, not as a gain (CK-657).
    let beams = good(&rules, "hewn_timber_hard");
    let losing = record([-1, 0, 0, 0], 4, 50, true);
    place.buildings[index].earnings = losing;
    place.buildings[index].stock[beams] = 100;
    let mut state = world(&rules, place);
    look_through_the_quarter(&rules, &mut state);
    let plan = state.places[0].buildings[index].planned_move.as_ref();
    assert_eq!(plan.unwrap().downsize, Some(vec![1]));
    let mut april = state.clone();
    daily(&rules, &mut april, on(770, 4, 1)).unwrap();
    let wright = &april.places[0].buildings[index];
    assert_eq!((wright.units, wright.level_records.len()), (5, 1));
    assert!(wright.stock[beams] > 0);
    let begun = WorkshopEarnings::test_new([0; 4], 0, 0, true, wright.stock[beams]);
    assert_eq!(wright.earnings, begun);

    // A plan dropped because the records changed leaves the record alone, but for the day's upkeep.
    let mut dropped = state;
    dropped.places[0].buildings[index].records_version += 1;
    daily(&rules, &mut dropped, on(770, 5, 1)).unwrap();
    let wright = &dropped.places[0].buildings[index];
    assert_eq!(wright.units, 10);
    assert!(wright.planned_move.is_none());
    assert!(wright.earnings.test_running() < 50);
    assert_eq!(
        wright.earnings,
        record([-1, 0, 0, 0], 4, wright.earnings.test_running(), true)
    );
}

/// A place of two pops: `owner` owns a wright and the other has a job that needs `needs`.
fn trading_place(
    rules: &mut Rules,
    owner: usize,
    needs: &[(&str, u64)],
    set: &[&str],
) -> (PlaceState, usize) {
    for item in &mut rules.goods {
        item.pop_limit_milli = 1_000_000_000;
        item.weight_g = 1;
        item.volume_ml = 1;
    }
    // As the market's own cases do, let fish keep, so that a pop buys several days of it at once.
    let fish = good(rules, "white_fish");
    rules.goods[fish].spoil_ppm = 0;
    rules.goods[fish].kcal = 1320;
    let farm = rules.buildings.iter_mut().find(|item| item.id == "farm");
    let farm = farm.unwrap();
    farm.market_capacity_ml_per_unit = 1_000_000_000;
    farm.market_capacity_g_per_unit = 1_000_000_000;
    let mut place = place(rules, 2);
    small(&mut place, 10);
    settle_the_rest(rules, &mut place, set);
    let market = add_building(rules, &mut place, "farm", 1);
    place.buildings[market].levels = 0;
    let index = wright(rules, &mut place, 1);
    place.buildings[index].opening_owner = Some(u32::try_from(owner).unwrap());
    let mut need_goods = vec![0; rules.goods.len()];
    for (id, units) in needs {
        need_goods[good(rules, id)] = *units;
        for pop in &mut place.pops {
            pop.stock[good(rules, id)] = 0;
        }
    }
    place.trade.jobs.push(Job {
        number: 1,
        pop: u32::try_from(1 - owner).unwrap(),
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods,
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::new(),
        conditions: herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    });
    (place, index)
}

fn market(
    rules: &Rules,
    place: &mut PlaceState,
) -> Vec<ck_economy_market::internal::market::MarketFill> {
    let prices = vec![place.prices_milli.clone()];
    let mut state = fixture_world(vec![place.clone()]);
    let outcome =
        run_noon_market_traced(rules, &mut state, &prices, &BTreeMap::new(), 0, None).unwrap();
    *place = state.places.remove(0);
    outcome.trace
}

#[test]
fn every_way_a_product_leaves_and_every_cost_enters_the_running_quarter_once() {
    sales_and_payments();
    a_trip_and_an_estate();
    an_order_that_cannot_be_recorded();
    paydays_and_overflow();
    a_saved_claim(&shipped());
    materials_and_upkeep();
    a_noon_that_fails_and_is_repeated();
}

fn sales_and_payments() {
    let mut rules = base_rules();
    let (timber, lime) = (good(&rules, "hewn_timber_hard"), good(&rules, "lime"));
    let (mut place, index) = trading_place(
        &mut rules,
        0,
        &[("hewn_timber_hard", 4), ("lime", 2)],
        &["oats"],
    );
    spare(&rules, &mut place, 1, "oats", 60);
    want(&rules, &mut place, 0, "oats", 50);
    place.pops[0].stock[timber] = 1;
    place.buildings[index].stock[timber] = 200;
    place.buildings[index].stock[lime] = 9;
    // One measure of oats is worth little beside a beam, so whole measures can pay close to the price.
    for (id, price) in [("hewn_timber_hard", 100), ("lime", 100), ("oats", 20)] {
        set_price(&rules, &mut place, id, price);
    }
    let fills = market(&rules, &mut place);
    let sale = fills.iter().find(|fill| fill.good == timber).unwrap();
    assert_eq!(sale.quantity, 4);
    assert_eq!(place.pops[0].stock[timber], 0);
    assert_eq!(place.buildings[index].stock[timber], 197);
    // The lime it held was paid away too: a material sold on is not income.
    assert!(place.buildings[index].stock[lime] < 9);
    let price = i64::try_from(fill_price_milli(sale)).unwrap();
    assert_eq!(place.buildings[index].earnings.test_running(), 3 * price);

    let mut rules = base_rules();
    let (mut place, index) = trading_place(
        &mut rules,
        1,
        &[("hewn_timber_hard", 4)],
        &["oats", "white_fish"],
    );
    for id in ["hewn_timber_hard", "white_fish", "oats"] {
        let priced = good(&rules, id);
        rules.goods[priced].base_price = 100;
        set_price(&rules, &mut place, id, 100);
    }
    place.pops[0].consumption.status_pm = 0;
    place.pops[1].consumption.status_pm = 100;
    spare(&rules, &mut place, 0, "white_fish", 20);
    want(&rules, &mut place, 0, "oats", 2);
    want(&rules, &mut place, 1, "white_fish", 8);
    spare(&rules, &mut place, 1, "oats", 2);
    place.buildings[index].stock[timber] = 200;
    set_price(&rules, &mut place, "oats", 110);
    let fills = market(&rules, &mut place);
    let [fill] = &fills[..] else {
        panic!("one trade: {fills:?}")
    };
    // Four beams from the wright at 100 each and two oats from the owner's own store at 110.
    let oats = good(&rules, "oats");
    assert_eq!(
        fill_payment(fill)
            .iter()
            .copied()
            .collect::<BTreeMap<_, _>>(),
        BTreeMap::from([(oats, 2), (timber, 4)])
    );
    assert_eq!(place.buildings[index].stock[timber], 196);
    let agreed = u128::from(fill.quantity) * fill_price_milli(fill);
    assert_ne!(agreed * 400 % 620, 0, "the share must round");
    assert_eq!(
        place.buildings[index].earnings.test_running(),
        i64::try_from(agreed * 400 / 620).unwrap()
    );
}

fn a_trip_and_an_estate() {
    let mut rules = base_rules();
    let (timber, lime) = (good(&rules, "hewn_timber_hard"), good(&rules, "lime"));
    let needs = [("hewn_timber_hard", 4), ("lime", 2)];
    let (mut loading, index) = trading_place(&mut rules, 0, &needs, &[]);
    loading.trade.jobs[0].pop = 0;
    loading.pops[0].stock[timber] = 1;
    loading.buildings[index].stock[timber] = 200;
    loading.buildings[index].stock[lime] = 9;
    let mut prices = loading.prices_milli.clone();
    prices[timber] = 41_000;
    // A look's forecast loads a copy with `take` alone: it earns nothing, and a full record cannot make it fail.
    loading.buildings[index].earnings.test_set_running(i64::MAX);
    let mut forecast = loading.clone();
    let none = PlaceEstateLocks::default();
    let mut store = ck_economy_consumption::internal::food_lots::FoodStore::plain(
        &rules, &loading, &none, &prices,
    )
    .unwrap();
    let taken = ck_economy_trade::internal::trade::take_job_goods(
        &rules,
        &mut forecast,
        &prices,
        0,
        &loading.trade.jobs[0].need_goods,
        &loading.trade.jobs[0].need_animals,
        &PlaceEstateLocks::default(),
        &loading.trade.jobs[0].stock,
        &mut store,
    )
    .unwrap();
    assert_eq!(taken[timber], 4);
    assert_eq!(forecast.buildings[index].stock[timber], 197);
    assert_eq!(forecast.buildings[index].earnings.test_running(), i64::MAX);
    loading.buildings[index].earnings.test_set_running(0);
    ck_economy_trade::internal::trade::fill_job_with_locks(
        &rules,
        &mut loading,
        &prices,
        0,
        &PlaceEstateLocks::default(),
        &mut store,
    )
    .unwrap();
    // One beam from the owner's own store and three from the wright; its lime is a material.
    assert_eq!(loading.trade.jobs[0].stock[timber], 4);
    assert_eq!(loading.buildings[index].stock[timber], 197);
    assert_eq!(loading.buildings[index].stock[lime], 7);
    assert_eq!(loading.buildings[index].earnings.test_running(), 3 * 41_000);

    let rules = shipped();
    let mut place = place(&rules, 3);
    for (id, pop) in (1..).zip(&mut place.pops) {
        pop.id = id;
        pop.stock.fill(0);
    }
    place.pops[1].kind = "peasant".into();
    let index = wright(&rules, &mut place, 1);
    for pop in 0..2 {
        employ(&mut place, index, pop, 1);
    }
    place.buildings[index].stock[timber] = 12;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let resource = Resource::Good(u32::try_from(timber).unwrap());
    book.insert(contracts::Contract {
        kind: "loan".into(),
        parties: [1, 3],
        start: 0,
        number: 0,
        schedule: contracts::Schedule::new(on(768, 1, 1), contracts::Period::Monthly, Some(12))
            .unwrap(),
        directions: vec![contracts::Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: contracts::OrderedBundle::default(),
            term: contracts::OrderedBundle::default(),
            final_payment: BTreeMap::from([(resource, 6)]).into(),
            principal: contracts::OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        }],
    })
    .unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let price = i64::try_from(place.prices_milli[timber]).unwrap();
    let mut state = fixture_world(vec![place]);
    state.contracts = book;
    contracts::run_noon_stage(&rules, &mut state, on(768, 2, 1), &BTreeMap::new(), 0).unwrap();
    let paid = &state.places[0];
    assert_eq!(paid.pops[2].stock[timber], 6);
    assert_eq!(paid.buildings[index].earnings.test_running(), 6 * price);
}

/// A real order draws on two wrights and the second's record is full: nothing may change, and once it has room the same order works.
fn an_order_that_cannot_be_recorded() {
    let mut rules = base_rules();
    let timber = good(&rules, "hewn_timber_hard");
    rules.goods[timber].weight_g = 1;
    rules.goods[timber].volume_ml = 1;
    let mut ready = ck_economy_consumption::fixtures::expeditions::two_places(&mut rules);
    let cart = rules
        .vehicles
        .iter_mut()
        .find(|item| item.id == "hand_cart");
    let input = &mut cart.unwrap().inputs[0];
    input.category = None;
    input.good = Some("hewn_timber_hard".into());
    input.amount = 250;
    let mut plan = expeditions::the_plan(&rules, 6, 5);
    plan.cargo[timber] = 250;
    let home = &mut ready.places[0];
    home.pops[PEASANT].stock[timber] = 0;
    let wrights = [(); 2].map(|()| {
        let index = wright(&rules, home, 1);
        home.buildings[index].opening_owner = Some(u32::try_from(PEASANT).unwrap());
        home.buildings[index].stock[timber] = 200;
        index
    });
    let price = home.prices_milli[timber];
    home.buildings[wrights[1]]
        .earnings
        .test_set_running(i64::MAX);
    for trade in [true, false] {
        let mut state = ready.clone();
        let order = |state: &mut EconomyState| {
            if trade {
                state.order_trade(&rules, 0, PEASANT, plan.clone(), 100)
            } else {
                state.order_build(&rules, 0, PEASANT, "hand_cart", 100)
            }
        };
        assert_eq!(order(&mut state).unwrap_err().entry, "workshop.earnings");
        assert_eq!(state, ready);
        state.places[0].buildings[wrights[1]]
            .earnings
            .test_set_running(0);
        order(&mut state).unwrap();
        let home = &state.places[0];
        assert_eq!(home.trade.jobs[0].stock[timber], 250);
        for index in wrights {
            let building = &home.buildings[index];
            let loaded = 200 - building.stock[timber];
            assert!(loaded > 0);
            assert_eq!(
                building.earnings.test_running(),
                i64::try_from(loaded * price).unwrap()
            );
        }
    }
}

fn employ(place: &mut PlaceState, building: usize, pop: usize, workers: u64) {
    let job = Employment {
        jobs: BTreeMap::from([("wrights".into(), workers)]),
        workers,
        ..Employment::default()
    };
    place.buildings[building].employment[pop] = job.clone();
    place.pops[pop].employment[building] = job;
}

fn paydays_and_overflow() {
    let mut rules = shipped();
    let (timber, brushwood) = (good(&rules, "hewn_timber_hard"), good(&rules, "brushwood"));
    let oats = good(&rules, "oats");
    // Only goods a storehouse keeps can reach an account there, so let the wright make one.
    let definition = rules.buildings.iter_mut().find(|item| item.id == "wright");
    definition.unwrap().methods[0].recipes[0]
        .outputs_milli
        .insert("oats".into(), 1);
    // Each pop of 1,000 people may keep 200 units of each, and starts with 196.
    for id in [timber, brushwood, oats] {
        rules.goods[id].pop_limit_milli = 200;
    }
    // Two people work, each for 10 units' worth a month, and the wright holds `held` units it made.
    let payday = |paid: usize, owner: u64, hired: u64, held: u64, stored: bool| {
        let definition = rules.buildings.iter().find(|item| item.id == "wright");
        let mut place = place(&rules, 2);
        let index = wright(&rules, &mut place, 1);
        let house = stored.then(|| storehouse(&rules, &mut place));
        employ(&mut place, index, 0, owner);
        employ(&mut place, index, 1, hired);
        for pop in &mut place.pops {
            pop.stock.fill(0);
            pop.stock[paid] = 196;
        }
        let building = &mut place.buildings[index];
        building.wage_offers.insert("wrights".into(), 10_000);
        building.stock[paid] = held;
        let key = u32::try_from(paid).unwrap();
        building.monthly_make.insert(key, held);
        let mut prices = place.prices_milli.clone();
        prices[paid] = 1_000;
        let overflow = pay_committed_wages(
            &rules,
            &prices,
            &mut place.pops,
            &mut place.buildings[index],
            definition.unwrap(),
            index,
            &vec![0; rules.goods.len()],
            &[],
            30,
            &[owner * 500, 0],
        )
        .unwrap();
        let mut ledger = empty_ledger(&rules);
        for (building, good, lots) in overflow {
            ck_economy::internal::settle_overflow_credited(
                &rules,
                &ck_economy::internal::food_plan::AlmsDay::default(),
                &ck_economy_production::internal::stores::LiveCaps,
                &mut place.pops,
                &mut place.buildings,
                building,
                good,
                &lots,
                &mut place.counters,
                &mut ledger,
                true,
            )
            .unwrap();
        }
        let account = house.map_or(0, |house| {
            let accounts = place.buildings[house].storehouse_accounts.as_ref();
            accounts.unwrap().pops[0][paid]
        });
        let building = &place.buildings[index];
        let home = place.pops[0].stock[paid] - 196;
        (
            home,
            account,
            building.stock[paid],
            building.earnings.test_running(),
        )
    };
    // An owner's 20 faggots: four fit at home and count; the rest stay in the wright's own room and do not (CK-657).
    assert_eq!(payday(brushwood, 2, 0, 100, false), (4, 0, 96, 4_000));
    // With a storehouse, what reaches the owner's account there counts too.
    let (home, account, left, earned) = payday(oats, 2, 0, 100, true);
    assert_eq!((home, left), (4, 80));
    assert!(account > 0);
    assert_eq!(earned, i64::try_from((home + account) * 1_000).unwrap());
    // No household uses beams.
    assert_eq!(payday(timber, 2, 0, 100, false), (4, 0, 96, 0));
    // Hired workers earned 20,000. All 12 beams that settle it count, though only four fit; the 8,000 owed is still a cost.
    assert_eq!(payday(timber, 0, 2, 12, false).3, 12_000 - 20_000);

    // Output with no room in the wright is given out: not income.
    let mut place = place(&rules, 2);
    let index = wright(&rules, &mut place, 1);
    let held = place.pops[1].stock[brushwood];
    let mut output = vec![0; rules.goods.len()];
    output[brushwood] = 1_000_000;
    let rates = vec![None; output.len()];
    let mut ledger = empty_ledger(&rules);
    route_daily_recipe(
        &rules,
        &mut place,
        index,
        &output,
        &rates,
        noon(768, 3, 1),
        &mut ledger,
    )
    .unwrap();
    assert!(place.pops[1].stock[brushwood] > held);
    assert_eq!(place.buildings[index].earnings, WorkshopEarnings::default());
}

fn a_saved_claim(rules: &Rules) {
    let timber = good(rules, "hewn_timber_hard");
    // A saved claim of 4,000 for this month is a cost at the payday that settles it; the 3,000 of old arrears is not.
    let mut owing = place(rules, 2);
    let index = wright(rules, &mut owing, 1);
    let mut prices = owing.prices_milli.clone();
    prices[timber] = 1_000;
    owing.buildings[index].wage_arrears.insert(1, 3_000);
    owing.buildings[index].wage_current.insert(1, 4_000);
    // Five beams pay the arrears and half the claim. The next payday's two pay the rest, which is charged no second time.
    for (held, owed, earned) in [(5, Some(&2_000), 5_000 - 4_000), (2, None, 3_000)] {
        let building = &mut owing.buildings[index];
        building.stock[timber] = held;
        let key = u32::try_from(timber).unwrap();
        building.monthly_make.insert(key, held);
        pay_committed_wages(
            rules,
            &prices,
            &mut owing.pops,
            building,
            rules
                .buildings
                .iter()
                .find(|item| item.id == "wright")
                .unwrap(),
            index,
            &vec![0; rules.goods.len()],
            &[],
            30,
            &[1000, 0],
        )
        .unwrap();
        let building = &owing.buildings[index];
        assert_eq!(building.stock[timber], 0);
        assert_eq!(building.wage_arrears.get(&1), owed);
        assert_eq!(building.earnings.test_running(), earned);
    }
}

fn empty_ledger(rules: &Rules) -> PlaceProductionLedger {
    PlaceProductionLedger::new("fixture", rules.goods.len(), rules.herd_species.len())
}

fn materials_and_upkeep() {
    let rules = shipped();
    let hardwood = good(&rules, "hardwood");
    let definition = rules.buildings.iter().find(|item| item.id == "wright");
    let definition = definition.unwrap();
    let mut working = place(&rules, 1);
    let index = wright(&rules, &mut working, 1);
    employ(&mut working, index, 0, 4);
    working.buildings[index].stock[hardwood] = 1;
    let prices = working.prices_milli.clone();
    let key = (u32::try_from(index).unwrap(), 0, "wrights".to_owned());
    let mut morning = plan_place_morning_at(
        &rules,
        &working,
        &ContractBook::default(),
        &prices,
        on(769, 4, 2),
        &BTreeMap::from([(key, 4_000_000)]),
        &BTreeMap::new(),
    )
    .unwrap();
    // One load is reserved in the morning; the rest arrives after.
    assert_eq!(morning[index].recipes.reservation.stock[hardwood], 1);
    working.buildings[index].stock[hardwood] += 500;
    let rates = daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    morning[index]
        .process_reserved(&rules, &mut working, index, &prices, 4, &[1000], &rates)
        .unwrap();
    let used = 501 - working.buildings[index].stock[hardwood];
    assert!(used > 1);
    assert_eq!(
        working.buildings[index].earnings.test_running(),
        -i64::try_from(used * prices[hardwood]).unwrap()
    );

    // A month's upkeep costs the same met or not, less what the wright's own beams supplied.
    let upkeep = |bought: u64, beams: u64| {
        let mut place = place(&rules, 1);
        let index = wright(&rules, &mut place, 1);
        for (stock, item) in place.buildings[index].stock.iter_mut().zip(&rules.goods) {
            *stock = match item.id.as_str() {
                "hewn_timber_hard" => beams,
                "brushwood" => 0,
                _ => bought,
            };
        }
        let building = &place.buildings[index];
        let year = building_condition::forecast_annual_maintenance_cost(
            &rules, definition, building, &prices,
        );
        building_condition::prepare_place_structural_upkeep(
            &rules,
            &mut place,
            &ContractBook::default(),
            &prices,
        )
        .unwrap();
        (
            year.unwrap(),
            place.buildings[index].earnings.test_running(),
        )
    };
    let (year, unmet) = upkeep(0, 0);
    let month = (&year / &ExactRatio::from_integer(12.into())).round();
    assert_eq!(unmet, -i64::try_from(month.to_integer()).unwrap());
    assert_eq!(upkeep(100, 0).1, unmet);
    let own = upkeep(0, 100).1;
    assert!(unmet < own && own < 0);
    assert_eq!(upkeep(100, 100).1, own);
}

fn a_noon_that_fails_and_is_repeated() {
    let mut rules = base_rules();
    let timber = good(&rules, "hewn_timber_hard");
    // The day begins at base prices, so there too a few measures of oats must pay close to the price of four beams.
    for (id, price) in [("hewn_timber_hard", 100), ("oats", 20)] {
        let priced = good(&rules, id);
        rules.goods[priced].base_price = price;
    }
    let (mut place, index) = trading_place(&mut rules, 0, &[("hewn_timber_hard", 4)], &["oats"]);
    spare(&rules, &mut place, 1, "oats", 60);
    want(&rules, &mut place, 0, "oats", 50);
    place.buildings[index].stock[timber] = 200;
    place.buildings[index].earnings = WorkshopEarnings::test_new([0; 4], 0, 5, true, 200);
    let mut control = world(&rules, place);
    set_supper_last_completed(
        &mut control,
        Some(
            GameTime::from_date(Date {
                hour: 18,
                ..on(768, 12, 31)
            })
            .unwrap()
            .hours(),
        ),
    );
    let mut repeated = control.clone();
    let part = repeated.places[0].pops[0].consumption.food_part_pm;
    repeated.places[0].pops[0].consumption.food_part_pm = 1001;
    let before = repeated.clone();
    // The market and the contracts have run by the time eating refuses the noon.
    let failed = daily(&rules, &mut repeated, on(769, 1, 1)).unwrap_err();
    assert_eq!(failed.entry, "food.necessities");
    assert_eq!(repeated, before);
    repeated.places[0].pops[0].consumption.food_part_pm = part;
    daily(&rules, &mut repeated, on(769, 1, 1)).unwrap();
    daily(&rules, &mut control, on(769, 1, 1)).unwrap();
    assert_eq!(repeated, control);
    // That day's upkeep closed the old quarter and its sale opened the new one.
    let earnings = &control.places[0].buildings[index].earnings;
    assert!(earnings.test_quarters_state().0[0] < 5 && earnings.test_running() > 0);
    assert_eq!(
        (
            earnings.test_quarters_state().1,
            earnings.test_quarters_state().2
        ),
        (1, true)
    );
}
