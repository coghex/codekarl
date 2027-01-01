//! CK-678: money set aside for goods that nobody sells goes to the household's other wishes.

use super::*;
use crate::TradeOrders as _;
use crate::budget::{Destination, Want, fund};
use crate::fixtures::{place, rules, set_price, settle_the_rest};
use crate::swap_tests::capacity;

/// A step of the day's list, units, their worth, and what is wished for.
type Wish = (usize, u128, u128, Destination);
/// What each wish is given: units and worth.
type Given = Vec<(u128, u128)>;
/// The budget, the wishes, the goods on offer, the first list and the second.
type Case<'a> = (u128, Vec<Wish>, &'a [&'a str], Given, Given);

fn group(
    rules: &Rules,
    places: Vec<PlaceState>,
    visits: Vec<Visit>,
    joined: Vec<Vec<bool>>,
) -> GroupMarket<'_> {
    let mut visits = Some(visits);
    let days = places
        .iter()
        .map(|place| {
            let visits = visits.take().unwrap_or_default();
            PlaceDay::new_with(rules, place, &place.prices_milli, visits).unwrap()
        })
        .collect();
    GroupMarket::new(rules, 0, &[0, 1, 2], places, days, joined)
}

/// Gives the peasants of the group's first place these wishes and this budget. Returns what the first list and the second give.
fn share(group: &mut GroupMarket<'_>, budget: u128, wishes: &[Wish]) -> (Given, Given) {
    let given = |rows: &[Want]| {
        rows.iter()
            .map(|row| (row.funded, row.funded_value))
            .collect::<Given>()
    };
    let mut rows: Vec<Want> = wishes
        .iter()
        .map(|&(tier, units, value, destination)| Want {
            tier,
            units,
            value,
            funded: 0,
            funded_value: 0,
            destination,
        })
        .collect();
    fund(&mut rows, budget).unwrap();
    let first = given(&rows);
    let book = &mut group.days[0].book;
    book.funded.as_mut().unwrap()[PEASANT] = rows;
    book.budgets[PEASANT] = budget;
    group.share_out_again().unwrap();
    let second = given(&group.days[0].book.funded.as_ref().unwrap()[PEASANT]);
    (first, second)
}

#[test]
fn ck678_the_second_sharing_out_gives_what_the_spec_says() {
    let rules = rules();
    let [tools, oats, herbs] =
        ["iron_tools", "oats", "herbs"].map(|id| Destination::Household(good(&rules, id)));
    let fuel = Destination::Fuel;
    let run = |sold: &[&str], budget, wishes: &[Wish]| {
        let mut place = place(&rules, 2);
        settle_the_rest(&rules, &mut place, &[]);
        for id in sold {
            spare(&rules, &mut place, CLERGY, id, 10);
        }
        let mut group = group(&rules, vec![place], Vec::new(), vec![vec![false]]);
        share(&mut group, budget, wishes)
    };
    let cases: [Case<'_>; 6] = [
        (
            2000,
            vec![(2, 3, 1059, tools), (4, 1500, 1500, herbs)],
            &["herbs"],
            vec![(3, 1059), (941, 941)],
            vec![(3, 1059), (1500, 1500)],
        ),
        (
            1000,
            vec![
                (0, 800, 800, fuel),
                (1, 500, 500, oats),
                (4, 600, 600, herbs),
            ],
            &["oats", "herbs"],
            vec![(800, 800), (200, 200), (0, 0)],
            vec![(800, 800), (500, 500), (0, 0)],
        ),
        (
            1000,
            vec![(0, 800, 800, fuel), (4, 600, 600, herbs)],
            &["herbs"],
            vec![(800, 800), (200, 200)],
            vec![(800, 800), (200, 200)],
        ),
        (
            600,
            vec![(0, 600, 600, oats), (0, 600, 600, fuel)],
            &["oats"],
            vec![(300, 300), (300, 300)],
            vec![(600, 600), (300, 300)],
        ),
        // The wish for a tool gets nothing at first, and yet costs the other its one unit.
        (
            1000,
            vec![(4, 2000, 2_000_000, herbs), (4, 1, 1000, tools)],
            &["herbs"],
            vec![(0, 999), (0, 0)],
            vec![(1, 1000), (0, 0)],
        ),
        // A need that nobody sells leaves nothing for later steps, even if it is worth more than the budget.
        (
            1000,
            vec![(0, 1600, 1600, fuel), (4, 600, 600, herbs)],
            &["herbs"],
            vec![(1000, 1000), (0, 0)],
            vec![(1000, 1000), (0, 0)],
        ),
    ];
    // CK-799: food that mends, and that nobody sells, passes its money to the next that does, and then to the rest of the step.
    let mend = |id: &str, rank| Destination::Mend {
        good: good(&rules, id),
        rank,
    };
    let wishes = [
        (1, 500, 500, mend("white_fish", 0)),
        (1, 300, 300, mend("oats", 1)),
        (1, 400, 400, herbs),
    ];
    let first = vec![(500, 500), (100, 100), (0, 0)];
    let second = vec![(500, 500), (300, 300), (300, 300)];
    assert_eq!(
        run(&["oats", "herbs"], 600, &wishes),
        (first.clone(), second)
    );
    let all = ["white_fish", "oats", "herbs"];
    assert_eq!(run(&all, 600, &wishes), (first.clone(), first));
    for (budget, wishes, sold, first, second) in cases {
        assert_eq!(run(sold, budget, &wishes), (first.clone(), second));
        // With everything on offer the second list is the first.
        let all = ["iron_tools", "oats", "herbs", "peat"];
        assert_eq!(run(&all, budget, &wishes), (first.clone(), first));
    }
}

#[test]
fn ck678_a_good_is_on_offer_if_another_can_sell_it_here() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let plan = the_plan(&rules, 6, 5);
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let trip = state.places[0].trade.expeditions[0].clone();
    let mut settled = place(&rules, 2);
    settle_the_rest(&rules, &mut settled, &[]);
    // Whether the peasants of the first place find it on offer: they then share their budget between it and the herbs, which the
    // monks beside them always sell. The second place is joined to theirs and the third is not.
    let on_offer = |sellers: &[(usize, usize)], id: &str, wish: Destination, visited: bool| {
        let mut places = vec![settled.clone(); 3];
        spare(&rules, &mut places[0], CLERGY, "herbs", 10);
        for &(at, pop) in sellers {
            spare(&rules, &mut places[at], pop, id, 2000);
        }
        let visits = if visited {
            vec![Visit::new(&rules, &state.places[0], 0, trip.clone()).unwrap()]
        } else {
            Vec::new()
        };
        let joined = [[0, 1, 0], [1, 0, 0], [0, 0, 0]].map(|row| row.map(|yes| yes == 1).to_vec());
        let mut group = group(&rules, places, visits, joined.to_vec());
        let herbs = Destination::Household(good(&rules, "herbs"));
        let wishes = [(4, 1000, 1000, wish), (4, 1000, 1000, herbs)];
        let (first, second) = share(&mut group, 1000, &wishes);
        assert_eq!(first, vec![(500, 500), (500, 500)]);
        assert_eq!(second[0], first[0]);
        match second[1] {
            (500, 500) => true,
            (1000, 1000) => false,
            other => panic!("{other:?}"),
        }
    };
    let wish = |id: &str| Destination::Household(good(&rules, id));
    let tools = wish("iron_tools");
    assert!(on_offer(&[(1, CLERGY)], "iron_tools", tools, false));
    assert!(!on_offer(&[(2, CLERGY)], "iron_tools", tools, false));
    // Its own goods are not on offer to a household, though its neighbours could buy them.
    assert!(!on_offer(&[(0, PEASANT)], "iron_tools", tools, false));
    assert!(on_offer(
        &[(0, PEASANT), (1, CLERGY)],
        "iron_tools",
        tools,
        false
    ));
    // What a visiting trader has brought is.
    assert!(!on_offer(&[], "barley", wish("barley"), false));
    assert!(on_offer(&[], "barley", wish("barley"), true));
    // Any fuel answers a wish for fuel.
    for wish in [Destination::Fuel, Destination::ComfortFuel] {
        assert!(!on_offer(&[], "peat", wish, false));
        assert!(on_offer(&[(1, CLERGY)], "peat", wish, false));
    }
}

/// Peasants with 200 oats to spare who want three tools for a trip and 150 herbs, monks who sell herbs for oats, and a joined
/// place with `tools` tools to spare.
fn three_tools(rules: &mut Rules, tools: u64) -> Vec<PlaceState> {
    for (id, price) in [("oats", 10), ("herbs", 10), ("iron_tools", 353)] {
        let item = good(rules, id);
        rules.goods[item].base_price = price;
    }
    let mut home = place(rules, 2);
    settle_the_rest(rules, &mut home, &[]);
    spare(rules, &mut home, PEASANT, "oats", 200);
    want(rules, &mut home, PEASANT, "herbs", 150);
    spare(rules, &mut home, CLERGY, "herbs", 1000);
    want(rules, &mut home, CLERGY, "oats", 500);
    capacity(rules, &mut home, PEASANT, 1_000_000_000);
    let mut joined = place(rules, 2);
    settle_the_rest(rules, &mut joined, &[]);
    spare(rules, &mut joined, CLERGY, "iron_tools", tools);
    for place in [&mut home, &mut joined] {
        for (id, price) in [("oats", 10), ("herbs", 10), ("iron_tools", 353)] {
            set_price(rules, place, id, price);
        }
    }
    let mut needs = vec![0; rules.goods.len()];
    needs[good(rules, "iron_tools")] = 3;
    home.trade.jobs.push(crate::Job {
        number: 1,
        pop: u32::try_from(PEASANT).unwrap(),
        kind: crate::JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: needs,
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        conditions: crate::herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    });
    // The farm that gives the place its market lacks nothing.
    let day = PlaceDay::new_with(rules, &home, &home.prices_milli, Vec::new()).unwrap();
    for row in &day.book.funded.as_ref().unwrap()[PEASANT] {
        if let Destination::BuildingInput { building, good } = row.destination {
            home.buildings[building].stock[good] += u64::try_from(row.units).unwrap();
        }
    }
    vec![home, joined]
}

#[test]
fn ck678_money_for_missing_tools_buys_more_herbs_and_prices_do_not_see_it() {
    let mut rules = rules();
    let (oats, herbs) = (good(&rules, "oats"), good(&rules, "herbs"));
    let tools = good(&rules, "iron_tools");
    let mut noon = |to_sell: u64, again: bool| {
        let places = three_tools(&mut rules, to_sell);
        let joined = vec![vec![false, true], vec![true, false]];
        let mut group = group(&rules, places.clone(), Vec::new(), joined);
        if again {
            group.share_out_again().unwrap();
        }
        group.run().unwrap();
        let orders = crate::daily_market_orders(&rules, &places[0]).unwrap();
        let [before, after] =
            [&places[0], &group.places[0]].map(|place| place.pops[PEASANT].stock.clone());
        let bought = after[herbs] - before[herbs];
        let paid = before[oats] - after[oats];
        (
            (bought, paid),
            (orders.buy_units[tools], orders.buy_units[herbs]),
            format!("{:?}{:?}", group.places, group.trace),
        )
    };
    let (without, orders, _) = noon(0, false);
    let (with, same_orders, _) = noon(0, true);
    assert!(with.1 <= 200);
    // The orders are those of the first list: three tools in full, and the herbs that the rest pays, which is all it bought before.
    // Now it buys all it wants.
    assert_eq!(orders, (3, without.0.into()));
    assert_eq!(same_orders, orders);
    assert!(without.0 < 150 && with.0 == 150);
    // One tool for sale next door, and the noon is as before.
    assert_eq!(noon(1, true).2, noon(1, false).2);
}

#[test]
fn ck834_second_sharing_turns_to_offered_apples_and_keeps_coowners_clear() {
    let mut rules = rules();
    let oats = good(&rules, "oats");
    let apples = good(&rules, "apples");
    rules.goods[apples].pop_limit_milli = 2_000;
    rules.goods[oats].volume_ml = 100;
    let diet = BTreeMap::from([("oats".to_owned(), 980), ("apples".to_owned(), 20)]);
    rules.diet_profiles.insert("peasant".to_owned(), diet);

    let known_good = crate::culture_goods::CultureGood {
        known: true,
        factor_pm: 1000,
        used_year: 0,
        wanted_year: 0,
        arrival: None,
        comparison: None,
        skipped_year: None,
    };
    let culture = vec![known_good; rules.goods.len()];
    let present = vec![true; rules.goods.len()];
    let apple_limit = u128::from(rules.goods[apples].pop_limit_milli) * 5 / 1000;
    assert_eq!(apple_limit, 10);

    ck834_case1_no_switch(&mut rules, &culture, &present);
    ck834_case2_barn_and_exchange(&mut rules, &culture, &present, apple_limit);
    ck834_case3_tight_budget(&mut rules, &culture, &present);
}

fn ck834_make_place(rules: &mut Rules, peasant_lacks: bool) -> PlaceState {
    let oats = good(rules, "oats");
    let vegetables = good(rules, "vegetables");
    let mut p = place(rules, 2);
    crate::swap_tests::small(&mut p, 5);
    p.pops[CLERGY].workers = 100;
    p.pops[CLERGY].dependents = 0;
    p.pops[CLERGY].cells = crate::population::Population::default();
    p.pops[CLERGY].cells.men.adults = 100;
    p.pops[CLERGY].clothing_state.balance_tenths = 100 * 10 * 365;
    p.pops[PEASANT].stock.fill(0);
    p.pops[CLERGY].stock.fill(0);
    settle_the_rest(rules, &mut p, &[]);
    let oats_need = crate::fixtures::target(rules, &p, PEASANT, "oats");
    p.pops[PEASANT].stock[oats] = oats_need + 500;
    if peasant_lacks {
        p.pops[PEASANT].stock[vegetables] = 1;
        p.pops[PEASANT].consumption.nutrients.units[0] = crate::food_energy::FULL_STORE / 2;
    }
    capacity(rules, &mut p, PEASANT, 1_000_000_000);
    capacity(rules, &mut p, CLERGY, 1_000_000_000);
    p
}

fn ck834_build_group<'a>(
    rules: &'a Rules,
    culture: &[crate::culture_goods::CultureGood],
    present: &[bool],
    places: Vec<PlaceState>,
    joined: Vec<Vec<bool>>,
    lat: Option<i32>,
) -> (
    GroupMarket<'a>,
    BTreeMap<String, Vec<crate::culture_goods::CultureGood>>,
) {
    let cultures = BTreeMap::from([(places[0].pops[PEASANT].culture.clone(), culture.to_vec())]);
    let days = places
        .iter()
        .map(|p| {
            let taste = TasteSnapshot {
                cultures: &cultures,
                present,
                latitude_e4: lat,
            };
            PlaceDay::new_with_locks(
                rules,
                p,
                &p.prices_milli,
                Vec::new(),
                Some(&taste),
                PlaceEstateLocks::default(),
                None,
            )
            .unwrap()
        })
        .collect();
    (
        GroupMarket::new(rules, 0, &[0, 1, 2], places, days, joined),
        cultures,
    )
}

fn ck834_assert_unchanged_case(
    rules: &Rules,
    culture: &[crate::culture_goods::CultureGood],
    present: &[bool],
    places: Vec<PlaceState>,
    joined: Vec<Vec<bool>>,
    vegetables: usize,
) {
    let (mut market, _) = ck834_build_group(rules, culture, present, places, joined, Some(530_000));
    let before = market.days[0].book.funded.as_ref().unwrap()[PEASANT].clone();
    market.share_out_again().unwrap();
    let after = &market.days[0].book.funded.as_ref().unwrap()[PEASANT];
    let mends = |rows: &[Want]| -> Vec<_> {
        rows.iter()
            .filter(|r| matches!(r.destination, Destination::Mend { .. }))
            .map(|r| (r.destination, r.units))
            .collect()
    };
    let after_mends = mends(after);
    assert_eq!(after_mends, mends(&before));
    assert!(after_mends.iter().any(|(d, _)| *d
        == Destination::Mend {
            good: vegetables,
            rank: 0
        }));
}

fn ck834_case1_no_switch(
    rules: &mut Rules,
    culture: &[crate::culture_goods::CultureGood],
    present: &[bool],
) {
    let vegetables = good(rules, "vegetables");
    let apples = good(rules, "apples");

    // 1a. Own spare apples only in the buyer's barn share (with room in store) leave `vegetables`.
    let mut buyer = ck834_make_place(rules, true);
    crate::food_lots::tests::farm(rules, &mut buyer, &[(PEASANT, 1)], apples, 40);
    ck834_assert_unchanged_case(
        rules,
        culture,
        present,
        vec![buyer],
        vec![vec![false]],
        vegetables,
    );

    // 1b. No own apples anywhere; only an unjoined distant place offers apples -> leave `vegetables`.
    let buyer = ck834_make_place(rules, true);
    let mut distant = ck834_make_place(rules, false);
    spare(rules, &mut distant, CLERGY, "apples", 50);
    ck834_assert_unchanged_case(
        rules,
        culture,
        present,
        vec![buyer, distant],
        vec![vec![false, false], vec![false, false]],
        vegetables,
    );
}

fn ck834_case2_barn_and_exchange(
    rules: &mut Rules,
    culture: &[crate::culture_goods::CultureGood],
    present: &[bool],
    apple_limit: u128,
) {
    let vegetables = good(rules, "vegetables");
    let apples = good(rules, "apples");
    // 2. Joined neighbour with apples, co-owned barn with apples, near-need priority, limit sharing,
    //    unchanged first demand & forecast, displaced wish cannot spend, only buyer barn spare withheld.
    let mut buyer = ck834_make_place(rules, true);
    // Co-owned barn at place 0 with 40 apples (20 PEASANT, 20 CLERGY).
    let barn =
        crate::food_lots::tests::farm(rules, &mut buyer, &[(PEASANT, 1), (CLERGY, 1)], apples, 40);
    // Neighbour place 1 offers apples.
    let mut neighbour = ck834_make_place(rules, false);
    spare(rules, &mut neighbour, CLERGY, "apples", 50);
    want(rules, &mut neighbour, CLERGY, "oats", 500);
    capacity(rules, &mut neighbour, CLERGY, 1_000_000_000);

    let joined = vec![vec![false, true], vec![true, false]];
    let (mut market, cultures) = ck834_build_group(
        rules,
        culture,
        present,
        vec![buyer.clone(), neighbour],
        joined,
        Some(530_000),
    );

    // Check first demand and forecast before/after share_out_again.
    let taste = TasteSnapshot {
        cultures: &cultures,
        present,
        latitude_e4: Some(530_000),
    };
    let first_demand_before =
        crate::daily_market_orders_with_taste(rules, &buyer, Some(&taste)).unwrap();
    let forecast_needs = crate::pop_diets::YearNeeds::of(rules, &buyer, 530_000).unwrap();
    let forecast_before =
        crate::pop_diets::PopDiet::new(rules, &buyer, PEASANT, forecast_needs.as_ref())
            .unwrap()
            .orders(rules, &buyer.pops[PEASANT], &BTreeMap::new(), |_| false)
            .unwrap();

    // Verify co-owned barn spare before EO: PEASANT has apple spare in the barn (20 - first_home.barn),
    // CLERGY had 20.
    let peasant_barn_before = market.days[0].parts.spare[barn][PEASANT][apples];
    let clergy_barn_before = market.days[0].parts.spare[barn][CLERGY][apples];
    let peasant_budget_before = market.days[0].book.budgets[PEASANT];
    let clergy_budget_before = market.days[0].book.budgets[CLERGY];
    let peasant_personal_spare_before: Vec<u128> = (0..rules.goods.len())
        .map(|g| market.days[0].book.raw_position(PEASANT, g).spare)
        .collect();
    assert!(peasant_barn_before > 0);
    assert_eq!(clergy_barn_before, 20);

    market.share_out_again().unwrap();

    // Co-owned barn: ONLY buyer's (`PEASANT`'s) apple spare is withheld to 0 and removed from its means.
    assert_eq!(market.days[0].parts.spare[barn][PEASANT][apples], 0);
    assert_eq!(
        market.days[0].parts.spare[barn][CLERGY][apples],
        clergy_barn_before
    );
    let barn_withheld_val = peasant_barn_before * u128::from(rules.goods[apples].base_price) * 1000;
    let personal_withheld_val: u128 = (0..rules.goods.len())
        .map(|g| {
            let after = market.days[0].book.raw_position(PEASANT, g).spare;
            peasant_personal_spare_before[g].saturating_sub(after)
                * u128::from(rules.goods[g].base_price)
                * 1000
        })
        .sum();
    assert_eq!(
        market.days[0].book.budgets[PEASANT],
        peasant_budget_before - barn_withheld_val - personal_withheld_val
    );
    assert_eq!(market.days[0].book.budgets[CLERGY], clergy_budget_before);
    // Neither `vegetables` nor `apples` can be sold by `PEASANT` (`raw_position.spare == 0`).
    assert_eq!(
        market.days[0].book.raw_position(PEASANT, vegetables).spare,
        0
    );
    assert_eq!(market.days[0].book.raw_position(PEASANT, apples).spare, 0);

    // Ordinary apple target + mend share the 5-person limit (`<= apple_limit`).
    assert!(market.days[0].book.target[PEASANT][apples] <= apple_limit);

    // Displaced vegetables wish is gone from funded rows and takes no unpaid entry.
    let rows = &market.days[0].book.funded.as_ref().unwrap()[PEASANT];
    assert!(
        rows.iter().all(
            |r| !matches!(r.destination, Destination::Mend { good, .. } if good == vegetables)
        )
    );
    let apple_mend = rows
        .iter()
        .find(|r| matches!(r.destination, Destination::Mend { good, .. } if good == apples))
        .expect("revised rows must contain apple mend");
    assert!(apple_mend.units > 0);

    // First demand and forecast stay on vegetables, untouched.
    let first_demand_after =
        crate::daily_market_orders_with_taste(rules, &buyer, Some(&taste)).unwrap();
    assert_eq!(first_demand_after.buy_units, first_demand_before.buy_units);
    assert!(first_demand_after.buy_units[vegetables] > 0);
    let forecast_after =
        crate::pop_diets::PopDiet::new(rules, &buyer, PEASANT, forecast_needs.as_ref())
            .unwrap()
            .orders(rules, &buyer.pops[PEASANT], &BTreeMap::new(), |_| false)
            .unwrap();
    assert_eq!(forecast_after, forecast_before);

    // Note unpaid leaves displaced vegetables absent, and exchange buys apples for PEASANT.
    market.note_unpaid();
    market.run().unwrap();
    assert!(market.places[0].pops[PEASANT].stock[apples] > 0);
    assert_eq!(market.days[0].book.raw_position(PEASANT, apples).spare, 0);
    assert_eq!(
        market.days[0].book.raw_position(PEASANT, vegetables).spare,
        0
    );
}

fn ck834_case3_tight_budget(
    rules: &mut Rules,
    culture: &[crate::culture_goods::CultureGood],
    present: &[bool],
) {
    let oats = good(rules, "oats");
    let vegetables = good(rules, "vegetables");
    let apples = good(rules, "apples");
    // 3. Near needs (`Tier 0`) win over the revised `apples` mend (`Tier 1`) when budget is tight:
    //    `PEASANT` holds only 1 spare herb (budget 10,000), below its Tier 0 fuel near-need (21,678), so Tier 0 wins.
    let mut tight_buyer = ck834_make_place(rules, true);
    tight_buyer.pops[PEASANT].stock.fill(0);
    let herbs = good(rules, "herbs");
    rules.goods[herbs].base_price = 10;
    tight_buyer.prices_milli[herbs] = 10_000;
    tight_buyer.pops[PEASANT].stock[vegetables] = 1;
    // Drop oats to 20 days (not short of food, yet below Tier 0 near-need).
    tight_buyer.pops[PEASANT].stock[oats] = (20_u64 * 12_000).div_ceil(rules.goods[oats].kcal);
    let cultures = BTreeMap::from([(tight_buyer.pops[PEASANT].culture.clone(), culture.to_vec())]);
    let taste = TasteSnapshot {
        cultures: &cultures,
        present,
        latitude_e4: Some(530_000),
    };
    let tmp_day = PlaceDay::new_with_locks(
        rules,
        &tight_buyer,
        &tight_buyer.prices_milli,
        Vec::new(),
        Some(&taste),
        PlaceEstateLocks::default(),
        None,
    )
    .unwrap();
    tight_buyer.pops[PEASANT].stock[herbs] =
        u64::try_from(tmp_day.book.target[PEASANT][herbs]).unwrap() + 1;
    let mut seller = ck834_make_place(rules, false);
    spare(rules, &mut seller, CLERGY, "apples", 50);
    spare(rules, &mut seller, CLERGY, "peat", 50);
    let (mut tight_market, _) = ck834_build_group(
        rules,
        culture,
        present,
        vec![tight_buyer, seller],
        vec![vec![false, true], vec![true, false]],
        Some(530_000),
    );
    tight_market.share_out_again().unwrap();
    let tight_rows = &tight_market.days[0].book.funded.as_ref().unwrap()[PEASANT];
    let near_unfunded = tight_rows.iter().any(|r| r.tier == 0 && r.funded < r.units);
    let apple_row = tight_rows
        .iter()
        .find(|r| matches!(r.destination, Destination::Mend { good, .. } if good == apples))
        .expect("apple mend present");
    assert!(near_unfunded);
    assert_eq!(apple_row.funded, 0);
}
