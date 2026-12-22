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
