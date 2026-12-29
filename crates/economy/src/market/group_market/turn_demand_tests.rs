//! Market turns against the live per-good control.

use super::*;
use crate::swap_tests::{
    CLERGY, PEASANT, capacity, good, place, rules, set_price, settle_the_rest, spare, want,
};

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
        targets: [Some(crate::switching::Fraction::integer(1)), None],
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
