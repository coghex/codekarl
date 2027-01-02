//! Market turns against the live per-good control.

use super::*;
use crate::swap_tests::{CLERGY, PEASANT, capacity, place, rules, set_price};
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::{settle_the_rest, spare, want};

fn snapshot(group: &GroupMarket<'_>) -> String {
    format!(
        "{:?}",
        (
            &group.places,
            &group.sales,
            &group.trace,
            &group.days[0].book.funded,
            group.days[0].pool
        )
    )
}

fn fixture() -> (Rules, PlaceState) {
    let mut rules = rules();
    let fish = good(&rules, "white_fish");
    rules.goods[fish].spoil_ppm = 0;
    rules.goods[fish].kcal = 1320;
    rules.goods[fish].base_price = 30;
    let mut place = place(&rules, 2);
    set_price(&rules, &mut place, "oats", 101);
    set_price(&rules, &mut place, "white_fish", 30);
    spare(&rules, &mut place, PEASANT, "oats", 20);
    want(&rules, &mut place, PEASANT, "white_fish", 40);
    spare(&rules, &mut place, CLERGY, "white_fish", 25);
    want(&rules, &mut place, CLERGY, "oats", 6);
    settle_the_rest(&rules, &mut place, &["oats", "white_fish"]);
    capacity(&mut rules, &mut place, PEASANT, 1_000_000);
    (rules, place)
}

fn group<'a>(rules: &'a Rules, place: &PlaceState) -> GroupMarket<'a> {
    let day = PlaceDay::new_with(rules, place, &place.prices_milli, vec![]).unwrap();
    GroupMarket::new(
        rules,
        0,
        &[0],
        vec![place.clone()],
        vec![day],
        vec![vec![false]],
    )
}

#[test]
fn turn_demand_preserves_order_and_refreshes_after_settlement() {
    let (rules, place) = fixture();
    let mut control = group(&rules, &place);
    let mut cached = group(&rules, &place);
    let mut actual = group(&rules, &place);
    let initial_rows = control.days[0].book.funded.clone();
    let mut scratch = vec![0; rules.goods.len()];
    let mut changed_funding = false;
    let mut round = 0;
    loop {
        round += 1;
        let mut posts = 0;
        for part in 0..control.participants.len() {
            let ParticipantKind::Pop(pop) = cached.participants[part].kind else {
                panic!("fixture contains residents only");
            };
            cached.days[0].book.fill_turn_wants(pop, &mut scratch);
            for (good, &want) in scratch.iter().enumerate() {
                assert_eq!(want, control.participant_want(part, good));
            }
            let scalar_post = control.post_sale_turn(part, None).unwrap();
            assert_eq!(
                cached.post_sale_turn(part, Some(&scratch)).unwrap(),
                scalar_post
            );
            posts += usize::from(scalar_post);
            assert_eq!(
                format!("{:?}", cached.sales),
                format!("{:?}", control.sales)
            );
            control.place_bid_turn(round, part, None).unwrap();
            cached.place_bid_turn(round, part, Some(&scratch)).unwrap();
            assert_eq!(
                format!("{:?}", cached.sales),
                format!("{:?}", control.sales)
            );
        }
        let trades = control.settle_round(round).unwrap();
        assert_eq!(cached.settle_round(round).unwrap(), trades);
        assert_eq!(snapshot(&cached), snapshot(&control));
        if round == 1 {
            assert!(trades > 0);
            changed_funding = control.days[0].book.funded != initial_rows;
        }
        if posts == 0 && trades == 0 {
            break;
        }
        assert!(round < 40);
    }
    assert!(round >= 2 && changed_funding && !control.trace.is_empty());
    actual.run().unwrap();
    assert_eq!(snapshot(&actual), snapshot(&control));
}

#[test]
fn turn_pool_ignores_want_for_the_sale_good() {
    let (rules, place) = fixture();
    let mut market = group(&rules, &place);
    let seller = 0;
    let ParticipantKind::Pop(pop) = market.participants[seller].kind else {
        panic!("fixture contains residents only");
    };
    let sold = good(&rules, "white_fish");
    let payment = good(&rules, "oats");
    market.days[0].pool = PlacePool {
        volume_ml: u128::from(rules.goods[sold].volume_ml),
        weight_g: u128::from(rules.goods[sold].weight_g),
    };
    let wanted = Want {
        tier: 0,
        units: 1,
        value: 1000,
        funded: 1,
        funded_value: 1000,
        destination: Destination::Household(sold),
    };
    let rows = market.days[0].book.funded.as_mut().unwrap();
    rows[pop] = vec![wanted];
    let mut scratch = vec![0; rules.goods.len()];
    market.days[0].book.fill_turn_wants(pop, &mut scratch);
    assert_eq!(scratch[sold], 1);
    assert!(market.pool_can_fit_sale(0, seller, sold, None));
    assert!(market.pool_can_fit_sale(0, seller, sold, Some(&scratch)));

    market.days[0].book.funded.as_mut().unwrap()[pop].push(Want {
        destination: Destination::Household(payment),
        ..wanted
    });
    market.days[0].book.fill_turn_wants(pop, &mut scratch);
    assert!(!market.pool_can_fit_sale(0, seller, sold, None));
    assert!(!market.pool_can_fit_sale(0, seller, sold, Some(&scratch)));
}

#[test]
fn closed_sales_are_pruned_and_skipped_in_later_rounds() {
    let (rules, place) = fixture();
    let mut market = group(&rules, &place);
    let oats = good(&rules, "oats");
    let fish = good(&rules, "white_fish");
    let seller = 0;
    let buyer = 1;
    assert!(market.post_sale_turn(seller, None).unwrap());
    assert!(market.post_sale_turn(buyer, None).unwrap());
    let posted_oats = market.sales_by_good[oats].len();
    assert!(posted_oats > 0 || !market.sales_by_good[fish].is_empty());
    // Close all posted sales and settle round 1 so prune_closed_sales clears sales_by_good.
    for sale in &mut market.sales {
        sale.amount = 0;
    }
    assert_eq!(market.settle_round(1).unwrap(), 0);
    assert!(market.sales_by_good[oats].is_empty());
    assert!(market.sales_by_good[fish].is_empty());
    // In round 2, bidding cleanly skips the closed goods and leaves zero new bids.
    market.place_bid_turn(2, seller, None).unwrap();
    market.place_bid_turn(2, buyer, None).unwrap();
    assert!(market.sales.iter().all(|sale| sale.bids.is_empty()));
}

#[test]
fn unavailable_funded_livestock_good_still_propagates_spare_error() {
    let mut rules = crate::fixtures::shipped();
    let cattle = good(&rules, "cattle");
    let mut place = place(&rules, 2);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.pops[PEASANT].consumption.status = Some(crate::status::Snapshot {
        status_pm: 0,
        wanted_pm: 0,
        culture: String::new(),
        components: Vec::new(),
        targets: [Some(crate::fractions::Fraction::integer(1)), None],
    });
    capacity(&mut rules, &mut place, PEASANT, 1_000_000);
    let mut day = PlaceDay::new_with(&rules, &place, &place.prices_milli, vec![]).unwrap();
    day.book.hungry[PEASANT] = false;
    day.parts.spare[farm][PEASANT][cattle] = 1;
    day.book.funded = Some(vec![
        vec![Want {
            tier: 0,
            units: 1,
            value: 1000,
            funded: 1,
            funded_value: 1000,
            destination: Destination::Household(cattle),
        }],
        vec![],
    ]);
    let mut market = GroupMarket::new(&rules, 0, &[0], vec![place], vec![day], vec![vec![false]]);
    // Corrupt the building kind after construction so herd_plan_with_locks fails inside live_source_spare.
    market.places[0].buildings[farm].kind = "unknown_building".into();
    let buyer = market
        .participants
        .iter()
        .position(|p| p.kind == ParticipantKind::Pop(PEASANT))
        .unwrap();
    assert!(market.sales_by_good[cattle].is_empty());
    assert!(market.place_bid_turn(1, buyer, None).is_err());
}

#[test]
fn sales_index_synchronizes_direct_pushes_normal_posts_and_prunes_closed() {
    let (rules, place) = fixture();
    let mut market = group(&rules, &place);
    let oats = good(&rules, "oats");
    let fish = good(&rules, "white_fish");
    let seller = 0;
    let buyer = 1;
    // Direct test push onto `market.sales` before any normal post.
    market.sales.push(Sale {
        id: 0,
        seller,
        local_place: 0,
        good: oats,
        pm: 1000,
        animals: Vec::new(),
        ask: 101,
        amount: 5,
        bids: Vec::new(),
    });
    // Normal post by buyer must sync the direct push first and index the new post in order.
    assert!(market.post_sale_turn(buyer, None).unwrap());
    assert_eq!(market.sales_indexed_len, market.sales.len());
    assert_eq!(market.sales_by_good[oats], vec![0]);
    assert_eq!(market.sales_by_good[fish], vec![1]);
    // Direct push of another sale followed by bidding must sync before indexed bidding.
    market.sales.push(Sale {
        id: 2,
        seller,
        local_place: 0,
        good: oats,
        pm: 1000,
        animals: Vec::new(),
        ask: 100,
        amount: 3,
        bids: Vec::new(),
    });
    market.place_bid_turn(1, buyer, None).unwrap();
    assert_eq!(market.sales_indexed_len, 3);
    assert_eq!(market.sales_by_good[oats], vec![0, 2]);
    // Closing sale 0 and settling prunes sale 0 while keeping sale 2 in posting order.
    market.sales[0].amount = 0;
    let _ = market.settle_round(1).unwrap();
    assert!(!market.sales_by_good[oats].contains(&0));
}

#[test]
fn the_food_that_mends_is_bid_for_first_until_it_is_bought() {
    let (rules, mut place) = fixture();
    let [barley, fish] = ["barley", "white_fish"].map(|id| good(&rules, id));
    set_price(&rules, &mut place, "barley", 30);
    spare(&rules, &mut place, CLERGY, "barley", 25);
    let row = |units, destination| Want {
        tier: 1,
        units,
        value: units * 30,
        funded: units,
        funded_value: units * 30,
        destination,
    };
    let bid_for = |rows: &[Want]| {
        let mut group = group(&rules, &place);
        group.days[0].book.funded.as_mut().unwrap()[PEASANT] = rows.to_vec();
        let part = |pop| {
            let kind = ParticipantKind::Pop(pop);
            group.participants.iter().position(|part| part.kind == kind)
        };
        let (buyer, seller) = (part(PEASANT).unwrap(), part(CLERGY).unwrap());
        for (id, good) in [barley, fish].into_iter().enumerate() {
            group.sales.push(Sale {
                id,
                seller,
                local_place: 0,
                good,
                pm: 1000,
                animals: Vec::new(),
                ask: 30,
                amount: 25,
                bids: Vec::new(),
            });
        }
        group.place_bid_turn(2, buyer, None).unwrap();
        let bids = group.sales.iter().filter(|sale| !sale.bids.is_empty());
        bids.map(|sale| sale.good).collect::<Vec<_>>()
    };
    let mend = |good, units| row(units, Destination::Mend { good, rank: 0 });
    let much = row(20, Destination::Household(barley));
    let little = row(10, Destination::Household(fish));
    assert_eq!(bid_for(&[much, little]), [barley]);
    // Far more barley is lacking, and yet the fish comes first while its first units are to buy.
    assert_eq!(bid_for(&[mend(fish, 5), much, little]), [fish]);
    let bought = Want {
        funded: 0,
        funded_value: 0,
        ..mend(fish, 5)
    };
    assert_eq!(bid_for(&[bought, much, little]), [barley]);
    // What a workshop lacks of it has no such place.
    let inputs = Destination::BuildingInput {
        building: 0,
        good: fish,
    };
    assert_eq!(bid_for(&[row(5, inputs), much, little]), [barley]);
    // Of two foods that mend, the first by worth.
    let two = [mend(fish, 5), mend(barley, 20)];
    assert_eq!(bid_for(&two), [fish]);
}

#[test]
fn post_all_sales_interleaved_posts_by_rank_and_exits_on_zero_trades() {
    let (rules, mut place) = fixture();
    let oats = good(&rules, "oats");
    let barley = good(&rules, "barley");
    let fish = good(&rules, "white_fish");
    let wool = good(&rules, "wool");
    set_price(&rules, &mut place, "oats", 100);
    set_price(&rules, &mut place, "barley", 50);
    set_price(&rules, &mut place, "white_fish", 100);
    set_price(&rules, &mut place, "wool", 10);
    // Give each pop two surplus goods that nobody wants, so zero trades can happen.
    spare(&rules, &mut place, PEASANT, "oats", 10);
    spare(&rules, &mut place, PEASANT, "barley", 5);
    want(&rules, &mut place, PEASANT, "white_fish", 0);
    spare(&rules, &mut place, CLERGY, "white_fish", 10);
    spare(&rules, &mut place, CLERGY, "wool", 5);
    want(&rules, &mut place, CLERGY, "oats", 0);
    settle_the_rest(
        &rules,
        &mut place,
        &["oats", "barley", "white_fish", "wool"],
    );

    let mut market = group(&rules, &place);
    market.run().unwrap();
    // All four surplus sales posted up front before Round-1 bidding, interleaved by rank
    // (#1 from each pop, then #2), and the market exited after exactly one round on zero trades.
    assert_eq!(market.rounds_run, 1);
    assert!(market.trace.is_empty());
    let posted: Vec<(usize, usize)> = market
        .sales
        .iter()
        .map(|sale| (sale.seller, sale.good))
        .collect();
    assert_eq!(posted.len(), 4, "all four surplus goods posted: {posted:?}");
    assert_eq!(
        posted[0].0, 0,
        "rank 0 first sale from participant 0: {posted:?}"
    );
    assert_eq!(
        posted[1].0, 1,
        "rank 0 second sale from participant 1: {posted:?}"
    );
    assert_eq!(
        posted[2].0, 0,
        "rank 1 first sale from participant 0: {posted:?}"
    );
    assert_eq!(
        posted[3].0, 1,
        "rank 1 second sale from participant 1: {posted:?}"
    );
    assert_eq!(posted[0].1, oats);
    assert_eq!(posted[1].1, fish);
    assert_eq!(posted[2].1, barley);
    assert_eq!(posted[3].1, wool);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Covers all three repair_step cache-invalidation triggers with explicit stale-vs-fresh differential checks."
)]
fn repair_step_invalidates_cached_plans_on_global_fill_price_change_and_digging() {
    let mut rules = crate::fixtures::shipped();
    // Give the non-fuel "straw" upkeep class two competing non-fuel members (`straw` and `clay`).
    rules.building_class_values.insert(
        "straw".into(),
        BTreeMap::from([("straw".into(), 1000), ("clay".into(), 1000)]),
    );
    let straw = good(&rules, "straw");
    let clay = good(&rules, "clay");
    let mut place = place(&rules, 2);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, PEASANT, 1);
    // Use Timber form so the farm has straw upkeep and zero independent clay upkeep.
    place.buildings[farm].form = crate::BuildingForm::Timber;
    place.buildings[farm].units = 1;
    place.buildings[farm].stock[straw] = 0;
    place.buildings[farm].stock[clay] = 0;
    // Give PEASANT ample food, fuel, and clothing floors so Purse::new succeeds.
    place.pops[PEASANT].stock[good(&rules, "oats")] = 50_000;
    place.pops[PEASANT].consumption.hearth_milli = 100_000_000;
    place.pops[PEASANT].clothing_state.balance_tenths = 100_000_000;
    place.pops[CLERGY].stock[straw] = 200;
    place.pops[CLERGY].stock[clay] = 200;
    // Set opening prices so straw is cheaper than clay.
    place.prices_milli[straw] = 1_000;
    place.prices_milli[clay] = 50_000;

    let make_group = |global_places: &'static [usize],
                      p: &PlaceState,
                      moved_prices: Option<(usize, u64)>,
                      dug: bool,
                      fill_place: Option<usize>| {
        let opening = p.prices_milli.clone();
        let day = PlaceDay::new_with(&rules, p, &opening, vec![]).unwrap();
        let mut p_after = p.clone();
        if let Some((g, price)) = moved_prices {
            p_after.prices_milli[g] = price;
        }
        let mut m = GroupMarket::new(
            &rules,
            global_places[0],
            global_places,
            vec![p_after],
            vec![day],
            vec![vec![false]],
        );
        m.dug_places[0] = dug;
        if let Some(gp) = fill_place {
            m.trace.push(MarketFill {
                group_first_place: global_places[0],
                round: 1,
                sale_id: 0,
                seller_place: gp,
                seller: ParticipantKind::Pop(CLERGY),
                buyer_place: gp,
                buyer: ParticipantKind::Pop(PEASANT),
                good: straw,
                pm: 1000,
                quantity: 1,
                price_milli: 1_000,
                value_milli: 1_000,
                payment: Vec::new(),
            });
        }
        m
    };

    let assert_stale_differs_from_fresh = |m: &GroupMarket<'_>, target_good: usize, label: &str| {
        let forced_cached = crate::market::repair_orders::repair_orders_with_plans(
            &rules,
            &m.places[0],
            &m.days[0].estate_locks,
            &m.days[0].parts,
            Some(&m.days[0].book.plans),
            |g| g == target_good,
        )
        .unwrap();
        let uncached = crate::market::repair_orders::repair_orders(
            &rules,
            &m.places[0],
            &m.days[0].estate_locks,
            &m.days[0].parts,
            |g| g == target_good,
        )
        .unwrap();
        assert!(
            forced_cached.is_empty(),
            "{label}: stale cached plan must suppress the order so the test proves invalidation"
        );
        assert!(
            uncached
                .iter()
                .any(|o| o.building == farm && o.good == target_good),
            "{label}: fresh uncached plan must require the order"
        );
    };

    // 1. Price-ranking crossover after Book built: straw jumps above clay, so fresh repair orders
    //    switch to clay while the stale opening plan has wants[clay] == 0.
    let mut moved = make_group(&[0], &place, Some((straw, 200_000)), false, None);
    assert_stale_differs_from_fresh(&moved, clay, "price crossover");
    moved.sales.push(Sale {
        id: 0,
        seller: 1,
        local_place: 0,
        good: clay,
        pm: 1000,
        animals: Vec::new(),
        ask: 25_000,
        amount: 50,
        bids: Vec::new(),
    });
    moved.run_repair_step().unwrap();
    assert!(
        moved
            .repairs
            .iter()
            .any(|item| item.order.building == farm && item.order.good == clay),
        "price crossover must recompute repair plan at moved prices instead of reusing opening plan"
    );

    // For cases 2 and 3, build the opening Book with ample straw so cached plans have wants[straw] == 0,
    // then drain straw afterward so stale cached plans suppress the newly required order.
    let mut stocked = place.clone();
    stocked.buildings[farm].stock[straw] = 500;

    // 2. Nonzero, noncontiguous global place index [3] with a fill at global place 3 must
    //    invalidate local place 0's cached plans.
    let mut filled = make_group(&[3], &stocked, None, false, Some(3));
    filled.places[0].buildings[farm].stock[straw] = 0;
    assert_stale_differs_from_fresh(&filled, straw, "global-place fill");
    filled.sales.push(Sale {
        id: 0,
        seller: 1,
        local_place: 0,
        good: straw,
        pm: 1000,
        animals: Vec::new(),
        ask: 500,
        amount: 50,
        bids: Vec::new(),
    });
    filled.run_repair_step().unwrap();
    assert!(
        filled
            .repairs
            .iter()
            .any(|item| item.order.building == farm && item.order.good == straw),
        "fill at global place 3 must invalidate local place 0 cached plans"
    );

    // 3. Newly dug stock (dug_places[0] == true) with zero fills must also invalidate cached plans.
    let mut dug = make_group(&[0], &stocked, None, true, None);
    dug.places[0].buildings[farm].stock[straw] = 0;
    assert_stale_differs_from_fresh(&dug, straw, "dug_places flag");
    dug.sales.push(Sale {
        id: 0,
        seller: 1,
        local_place: 0,
        good: straw,
        pm: 1000,
        animals: Vec::new(),
        ask: 500,
        amount: 50,
        bids: Vec::new(),
    });
    dug.run_repair_step().unwrap();
    assert!(
        dug.repairs
            .iter()
            .any(|item| item.order.building == farm && item.order.good == straw),
        "newly dug stock must invalidate cached plans in repair_step"
    );
}

#[test]
fn uncached_extra_demand_preserves_invalid_repair_reserve_error_even_when_payer_covered() {
    let rules = crate::fixtures::shipped();
    let straw = good(&rules, "straw");
    let mut place = place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, PEASANT, 1);
    place.buildings[farm].units = 1;
    place.buildings[farm].condition.value = 60_000;
    place.buildings[farm].stock[straw] = 0;
    place.pops[PEASANT].stock[good(&rules, "oats")] = 50_000;
    place.pops[PEASANT].consumption.hearth_milli = 100_000_000;
    place.pops[PEASANT].clothing_state.balance_tenths = 100_000_000;
    place.buildings[farm].condition.repair_intent = Some(crate::building_condition::RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::from([(
            "straw".into(),
            crate::building_condition::RepairAmount(ck_sim::exact_ratio::ExactRatio::from_signed(
                10, 1,
            )),
        )]),
        plan: None,
    });
    place.buildings[farm].condition.repair_reserve.insert(
        crate::building_condition::RepairSource::Building,
        BTreeMap::from([(
            99_999,
            crate::building_condition::RepairReserveLot {
                pantry_milli: 0,
                earmarked_units: 1,
                reserved_milli: 1_000,
            },
        )]),
    );
    let locks = crate::contracts::PlaceEstateLocks::default();
    let parts =
        crate::swap::BuildingParts::new_with(&rules, &place, &place.prices_milli, 0).unwrap();
    // Give payer a huge budget (`u128::MAX`) so `worth <= budgets[payer]` holds.
    let err = crate::market::repair_orders::extra_demand(
        &rules,
        &place,
        &locks,
        &parts,
        &[Vec::new()],
        &[u128::MAX],
    )
    .unwrap_err();
    assert_eq!(
        err,
        missing_data("supply.repair".into(), "unknown reserved good")
    );
}

#[test]
fn cached_and_uncached_extra_demand_match_on_keeper_overflow_for_covered_payer() {
    let mut rules = crate::fixtures::shipped();
    // Clear granary job-pool definitions so BuildingParts/herd_levels pass and execution reaches receipt_capacity_ml.
    rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "granary")
        .unwrap()
        .jobs
        .clear();
    let mut place = place(&rules, 2);
    let granary = crate::swap_tests::add_building(&rules, &mut place, "granary", 1);
    crate::swap_tests::own(&mut place, granary, PEASANT, 1);
    place.buildings[granary].units = 1;
    place.buildings[granary].levels = 1;
    place.buildings[granary].condition.value = 60_000;
    place.buildings[granary].stock.fill(0);
    place.pops[PEASANT].stock[good(&rules, "oats")] = 50_000;
    place.pops[PEASANT].consumption.hearth_milli = 100_000_000;
    place.pops[PEASANT].clothing_state.balance_tenths = 100_000_000;
    place.buildings[granary].employment[PEASANT]
        .jobs
        .insert("keepers".into(), u64::MAX);
    place.buildings[granary].employment[CLERGY]
        .jobs
        .insert("keepers".into(), 1);
    let locks = crate::contracts::PlaceEstateLocks::default();
    let parts =
        crate::swap::BuildingParts::new_with(&rules, &place, &place.prices_milli, 0).unwrap();
    let (book, parts) = crate::swap::Book::new_with_views_and_parts(
        &rules,
        &place,
        &place,
        &place.prices_milli,
        &[],
        None,
        Some(&locks),
        Some(parts),
    )
    .unwrap();
    assert!(
        book.plans[granary]
            .as_ref()
            .is_some_and(|(_, plan)| plan.wants.iter().any(|&w| w > 0)),
        "fixture must enter the cached-plan covered-payer shortcut with positive wants"
    );
    let empty = vec![Vec::new(); place.pops.len()];
    let huge = vec![u128::MAX; place.pops.len()];
    let run_both = |p: &PlaceState| {
        let uncached =
            crate::market::repair_orders::extra_demand(&rules, p, &locks, &parts, &empty, &huge)
                .unwrap_err();
        let cached = crate::market::repair_orders::extra_demand_with_supply_and_plans(
            &rules,
            p,
            None,
            &locks,
            &parts,
            &empty,
            &huge,
            Some(&book.plans),
        )
        .unwrap_err();
        (uncached, cached)
    };

    // 1. Both cached and uncached paths must report the keeper count overflow.
    let expected_keepers = missing_data("storage.keepers".into(), "keeper count overflow");
    assert_eq!(
        run_both(&place),
        (expected_keepers.clone(), expected_keepers)
    );

    // 2. When an invalid repair_reserve with repair_intent is also present, supply.repair precedes storage.keepers on both paths.
    place.buildings[granary].condition.repair_intent =
        Some(crate::building_condition::RepairIntent {
            target: 120_000,
            remaining_materials: BTreeMap::from([(
                "straw".into(),
                crate::building_condition::RepairAmount(
                    ck_sim::exact_ratio::ExactRatio::from_signed(10, 1),
                ),
            )]),
            plan: None,
        });
    place.buildings[granary].condition.repair_reserve.insert(
        crate::building_condition::RepairSource::Building,
        BTreeMap::from([(
            99_999,
            crate::building_condition::RepairReserveLot {
                pantry_milli: 0,
                earmarked_units: 1,
                reserved_milli: 1_000,
            },
        )]),
    );
    let expected_reserve = missing_data("supply.repair".into(), "unknown reserved good");
    assert_eq!(
        run_both(&place),
        (expected_reserve.clone(), expected_reserve)
    );
}

#[test]
fn cached_and_uncached_extra_demand_match_on_workshop_month_overflow_for_covered_payer() {
    let mut rules = crate::fixtures::shipped();
    let low_good = good(&rules, "wool");
    let high_good = good(&rules, "flax");
    rules.goods[low_good].tags.push("test_mat".into());
    rules.goods[low_good].supplies.insert("test_mat".into(), 1);
    rules.goods[high_good].tags.push("test_mat".into());
    rules.goods[high_good]
        .supplies
        .insert("test_mat".into(), 10_000);
    let wright_def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "wright")
        .unwrap();
    let method = &mut wright_def.methods[0];
    method.containers_per_output.clear();
    method.input_quality_pm.clear();
    method.recipes.truncate(1);
    method.recipes[0].input = crate::RecipeInput::Class("test_mat".into());
    method.recipes[0].input_units = 1_000_000_000_000_000_000;
    method.recipes[0].input_denominator = 1;
    method.recipes[0].work_milli = 1_000;
    method.recipes[0].extra_inputs.clear();
    method.recipes[0].physical_byproducts.clear();
    rules.invalidate_derived_caches();

    let mut place = place(&rules, 1);
    place.prices_milli[low_good] = 1_000_000;
    place.prices_milli[high_good] = 1_000;
    let wright = crate::swap_tests::add_building(&rules, &mut place, "wright", 1);
    place.buildings[wright].method_levels[0] = 1;
    place.buildings[wright]
        .level_records
        .push(crate::tests::level(0, 0, None, 13));
    crate::swap_tests::own(&mut place, wright, PEASANT, 1);
    place.buildings[wright].stock.fill(0);
    place.pops[PEASANT].stock[good(&rules, "oats")] = 50_000;
    place.pops[PEASANT].consumption.hearth_milli = 100_000_000;
    place.pops[PEASANT].clothing_state.balance_tenths = 100_000_000;

    let locks = crate::contracts::PlaceEstateLocks::default();
    let parts =
        crate::swap::BuildingParts::new_with(&rules, &place, &place.prices_milli, 0).unwrap();
    let (book, parts) = crate::swap::Book::new_with_views_and_parts(
        &rules,
        &place,
        &place,
        &place.prices_milli,
        &[],
        None,
        Some(&locks),
        Some(parts),
    )
    .unwrap();
    let plan = &book.plans[wright]
        .as_ref()
        .expect("annual plan succeeds using high_good")
        .1;
    assert_eq!(plan.wants[low_good], 0);
    assert!(plan.wants[high_good] > 0);

    let empty = vec![Vec::new(); place.pops.len()];
    let huge = vec![u128::MAX; place.pops.len()];
    let uncached =
        crate::market::repair_orders::extra_demand(&rules, &place, &locks, &parts, &empty, &huge)
            .unwrap_err();
    let cached = crate::market::repair_orders::extra_demand_with_supply_and_plans(
        &rules,
        &place,
        None,
        &locks,
        &parts,
        &empty,
        &huge,
        Some(&book.plans),
    )
    .unwrap_err();
    let expected = missing_data("supply.reserve".into(), "lack overflow");
    assert_eq!(uncached, expected);
    assert_eq!(cached, expected);
}

#[test]
fn empty_surplus_buyer_still_bids_on_zero_ask_sale_after_positive_ask_candidate() {
    let mut rules = rules();
    let oats = good(&rules, "oats");
    let barley = good(&rules, "barley");
    let wool = good(&rules, "wool");
    let mut place = place(&rules, 2);
    want(&rules, &mut place, PEASANT, "oats", 10);
    want(&rules, &mut place, PEASANT, "barley", 10);
    spare(&rules, &mut place, PEASANT, "wool", 50);
    spare(&rules, &mut place, CLERGY, "oats", 50);
    spare(&rules, &mut place, CLERGY, "barley", 50);
    settle_the_rest(&rules, &mut place, &["oats", "barley", "wool"]);
    capacity(&mut rules, &mut place, PEASANT, 1_000_000);
    place.prices_milli[oats] = 10_000;
    place.prices_milli[barley] = 1;

    let mut group = group(&rules, &place);
    // Spend PEASANT's only surplus (in both physical stock and Book::holding) so
    // sorted_buyer_surpluses_with_wants is genuinely empty while funded wants remain.
    group.places[0].pops[PEASANT].stock[wool] = 0;
    group.days[0].book.holding[PEASANT][wool] = 0;
    assert!(
        group
            .sorted_buyer_surpluses_with_wants(PEASANT, None)
            .unwrap()
            .is_empty(),
        "buyer must have genuinely empty surpluses before bidding"
    );
    let zero_ask = asking_price(1, 0, 50);
    assert_eq!(zero_ask, 0);
    // Positive-ask candidate (higher gap_val) precedes the zero-ask candidate.
    group.sales.push(Sale {
        id: 0,
        seller: CLERGY,
        local_place: 0,
        good: oats,
        pm: 1000,
        animals: Vec::new(),
        ask: 10_000,
        amount: 50,
        bids: Vec::new(),
    });
    group.sales.push(Sale {
        id: 1,
        seller: CLERGY,
        local_place: 0,
        good: barley,
        pm: 1000,
        animals: Vec::new(),
        ask: zero_ask,
        amount: 50,
        bids: Vec::new(),
    });
    group
        .place_bid_turn_with_tiers(1, PEASANT, None, None)
        .unwrap();
    assert!(group.sales[0].bids.is_empty());
    assert_eq!(group.sales[1].bids.len(), 1);
    assert_eq!(group.sales[1].bids[0].buyer, PEASANT);
    assert_eq!(group.sales[1].bids[0].quote, 0);
}

#[test]
fn cached_and_uncached_tool_orders_match_on_alternative_tool_month_overflow() {
    let mut rules = crate::fixtures::shipped();
    let cheapest = good(&rules, "wool");
    let stronger = good(&rules, "flax");
    rules.goods[cheapest].tags.push("tools".into());
    rules.goods[cheapest].supplies.insert("tools".into(), 1);
    rules.goods[stronger].tags.push("tools".into());
    rules.goods[stronger]
        .supplies
        .insert("tools".into(), 1_000_000_000);
    let farm_def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    farm_def.methods[0]
        .gear_annual_milli
        .insert("tools".into(), u64::MAX);
    rules.invalidate_derived_caches();

    let mut place = place(&rules, 1);
    place.prices_milli.fill(1_000_000_000);
    place.prices_milli[cheapest] = 1;
    place.prices_milli[stronger] = 10_000_000_000;
    assert_eq!(
        crate::supply::work_tool(&rules, &place.prices_milli)
            .unwrap()
            .unwrap()
            .0,
        cheapest
    );
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 13);
    place.buildings[farm].method_levels[0] = 13;
    for number in 0..13 {
        place.buildings[farm]
            .level_records
            .push(crate::tests::level(number, 0, None, 13));
    }
    crate::swap_tests::own(&mut place, farm, PEASANT, 1);
    place.buildings[farm].stock.fill(0);
    place.buildings[farm].stock[stronger] = 1_000_000_000_000;

    let locks = crate::contracts::PlaceEstateLocks::default();
    let parts =
        crate::swap::BuildingParts::new_with(&rules, &place, &place.prices_milli, 0).unwrap();
    let (book, parts) = crate::swap::Book::new_with_views_and_parts(
        &rules,
        &place,
        &place,
        &place.prices_milli,
        &[],
        None,
        Some(&locks),
        Some(parts),
    )
    .unwrap();
    let plan = &book.plans[farm]
        .as_ref()
        .expect("annual plan succeeds using stocked stronger tool")
        .1;
    assert_eq!(plan.wants[cheapest], 0);

    let expected = missing_data("supply.tools".into(), "quantity overflow");
    let uncached =
        crate::market::repair_orders::tool_orders(&rules, &place, &locks, &parts, |_| true)
            .unwrap_err();
    let cached = crate::market::repair_orders::tool_orders_with_plans(
        &rules,
        &place,
        &locks,
        &parts,
        Some(&book.plans),
        |_| true,
    )
    .unwrap_err();
    assert_eq!(uncached, expected);
    assert_eq!(cached, expected);
}

#[test]
fn cached_and_uncached_repair_orders_match_on_invalid_locks_when_no_good_wanted() {
    let rules = crate::fixtures::shipped();
    let mut place = place(&rules, 1);
    place.pops[PEASANT].id = 1;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, PEASANT, 1);
    place.buildings[farm].units = 1;
    place.buildings[farm].stock.fill(0);
    place.pops[PEASANT].stock[good(&rules, "oats")] = 50_000;
    place.pops[PEASANT].consumption.hearth_milli = 100_000_000;
    place.pops[PEASANT].clothing_state.balance_tenths = 100_000_000;

    let empty_locks = crate::contracts::PlaceEstateLocks::default();
    let parts =
        crate::swap::BuildingParts::new_with(&rules, &place, &place.prices_milli, 0).unwrap();
    let (book, parts) = crate::swap::Book::new_with_views_and_parts(
        &rules,
        &place,
        &place,
        &place.prices_milli,
        &[],
        None,
        Some(&empty_locks),
        Some(parts),
    )
    .unwrap();
    assert!(book.plans[farm].is_some());

    // Build an estate lock reserving 5 cattle at a farm that holds 0 herds.
    let mut contract_book = crate::contracts::ContractBook::default();
    let mut hold = crate::contracts::EstateHold {
        pop: 1,
        place: place.id.clone(),
        ..Default::default()
    };
    hold.buildings
        .entry(u32::try_from(farm).unwrap())
        .or_default()
        .insert(crate::contracts::Resource::Herd(0), 5);
    contract_book.estates.insert(1, hold);
    let bad_locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &contract_book).unwrap();

    let expected = missing_data("market.repairs".into(), "invalid estate locks");
    let uncached =
        crate::market::repair_orders::repair_orders(&rules, &place, &bad_locks, &parts, |_| false)
            .unwrap_err();
    let cached = crate::market::repair_orders::repair_orders_with_plans(
        &rules,
        &place,
        &bad_locks,
        &parts,
        Some(&book.plans),
        |_| false,
    )
    .unwrap_err();
    assert_eq!(uncached, expected);
    assert_eq!(cached, expected);
}

#[test]
fn ck881_a_cow_whose_condition_changed_after_the_offer_is_offered_anew() {
    let mut rules = crate::swap_tests::herd_rules();
    let mut place = place(&rules, 2);
    settle_the_rest(&rules, &mut place, &[]);
    capacity(&mut rules, &mut place, PEASANT, 1_000_000);
    let farm = crate::swap_tests::cattle_farm(&rules, &mut place, 9, &[(PEASANT, 1)]);
    let stands = |place: &mut PlaceState, points| {
        let condition = crate::herd_condition::Condition {
            points,
            ..Default::default()
        };
        let conditions = &mut place.buildings[farm].recipe_state.conditions;
        conditions.set(0, condition);
    };
    stands(&mut place, 500_000);
    let mut group = group(&rules, &place);
    let cattle = good(&rules, "cattle");
    let part = group
        .participants
        .iter()
        .position(|part| matches!(part.kind, ParticipantKind::Pop(pop) if pop == PEASANT));
    let part = part.unwrap();
    while group.post_sale_turn(part, None).unwrap() {}
    let offered = |group: &GroupMarket<'_>| {
        let sales = group.sales.iter().filter(|sale| sale.good == cattle);
        sales
            .map(|sale| {
                let limit = group.sale_limit(sale).unwrap();
                let animals = group.plan_sale_debit(sale, 1).unwrap();
                let points = animals.map(|debit| debit.animals[0].points);
                (sale.pm, limit, points)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(offered(&group), [(750, 2, Some(500_000))]);
    // It fetches as much as before, but it is not the cow that was offered.
    stands(&mut group.places[0], 501_000);
    assert_eq!(offered(&group), [(750, 0, None)]);
    while group.post_sale_turn(part, None).unwrap() {}
    assert_eq!(offered(&group), [(750, 0, None), (750, 2, Some(501_000))]);
}
