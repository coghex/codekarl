//! Tests for barred bids, unsold food on returning caravans, and opening requotes.

use super::*;
use crate::TradeOrders as _;
use crate::market::fair_payment::Terms;

fn sweep_snapshot(group: &GroupMarket<'_>) -> String {
    format!(
        "{:?}",
        (
            &group.places,
            group.days[0].pool,
            &group.sales,
            &group.trace,
            &group.days[0].visitors[0].cargo,
            &group.days[0].visitors[0].received,
        )
    )
}

#[test]
fn ck474_unsold_food_stays_aboard_until_departure() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let plan = the_plan(&rules, 6, 5);
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let barley = good(&rules, "barley");
    // The existing cargo is too heavy to pack on the return, while the supplies still fit.
    rules.goods[barley].weight_g = 1_000_000;
    let trip = state.places[0].trade.expeditions[0].clone();
    let mut visit = Visit::new(&rules, &state.places[0], 0, trip).unwrap();
    visit.pool_barred = true;
    let mut dest = state.places[1].clone();
    let before = dest.pops[CLERGY].stock[barley];
    let mut flow = MarketStockFlow::new(rules.goods.len());
    let mut day = PlaceDay::new_with(&rules, &dest, &dest.prices_milli, vec![visit]).unwrap();
    let mut stayed =
        finish_place_visitors(&rules, &mut dest, &mut day, &mut flow, hours(at(10, 12))).unwrap();
    assert_eq!(stayed.len(), 1);
    assert_eq!(stayed[0].expedition.phase, crate::Phase::Waiting);
    assert_eq!(stayed[0].expedition.cargo[barley], 10);
    assert_eq!(dest.pops[CLERGY].stock[barley], before);
    assert_eq!(flow.entered[barley], 0);
    let mut trip = stayed.remove(0).expedition;
    crate::food_expedition::feed_one(&rules, &mut trip, hours(at(10, 18))).unwrap();
    let visit = Visit::new(&rules, &state.places[0], 0, trip).unwrap();
    let mut next = PlaceDay::new_with(&rules, &dest, &dest.prices_milli, vec![visit]).unwrap();
    let finished =
        finish_place_visitors(&rules, &mut dest, &mut next, &mut flow, hours(at(11, 12))).unwrap();
    assert_eq!(finished[0].expedition.phase, crate::Phase::Homeward);
    assert_eq!(finished[0].expedition.cargo[barley], 0);
    assert_eq!(dest.pops[CLERGY].stock[barley], before + 10);
    assert_eq!(flow.entered[barley], 10);
}

#[test]
fn closing_requotes_against_opening_pool_without_mutating_the_market() {
    for (opening, quote, expected) in [
        (10_000_000, u128::MAX, true),
        (0, u128::MAX, false),
        (10_000_000, 0, false),
    ] {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        let farm = rules
            .buildings
            .iter_mut()
            .find(|building| building.id == "farm")
            .unwrap();
        farm.market_capacity_ml_per_unit = opening;
        farm.market_capacity_g_per_unit = opening;
        let plan = the_plan(&rules, 6, 5);
        state
            .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
            .unwrap();
        for hour in 5..=11 {
            tick(&rules, &mut state, at(10, hour));
        }
        let trip = state.places[0].trade.expeditions[0].clone();
        let visit = Visit::new(&rules, &state.places[0], 0, trip).unwrap();
        let place = state.places[1].clone();
        let day = PlaceDay::new_with(&rules, &place, &place.prices_milli, vec![visit]).unwrap();
        let mut group =
            GroupMarket::new(&rules, 1, &[1], vec![place], vec![day], vec![vec![false]]);
        let seller = group
            .participants
            .iter()
            .position(|p| p.is_caravan())
            .unwrap();
        let buyer = group
            .participants
            .iter()
            .position(|p| p.kind == ParticipantKind::Pop(CLERGY))
            .unwrap();
        let good = good(&rules, "barley");
        let amount = group.participant_surplus(seller, good).unwrap();
        let ask = group.participant_asking_price(seller, good, amount);
        group.sales.push(Sale {
            id: 0,
            seller,
            local_place: 0,
            good,
            pm: 1000,
            animals: Vec::new(),
            ask,
            amount,
            bids: vec![Bid::new(buyer, quote, amount)],
        });
        group.days[0].pool = PlacePool {
            volume_ml: 0,
            weight_g: 0,
        };
        group.record_barred_closure(0).unwrap();
        assert_eq!(group.days[0].visitors[0].pool_barred, expected);
        assert_eq!(group.sales[0].amount, amount);
        assert_eq!(group.sales[0].bids.len(), 1);
        assert_eq!(
            group.days[0].pool,
            PlacePool {
                volume_ml: 0,
                weight_g: 0
            }
        );
        assert!(group.trace.is_empty());
        group.days[0].visitors[0].pool_barred = false;
        assert_eq!(group.settle_round(0).unwrap(), 0);
        assert_eq!(group.days[0].visitors[0].pool_barred, expected);
        assert!(group.trace.is_empty());
    }
}

#[test]
fn ck474_successful_trade_sweep_records_a_pending_caravan_sale() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let barley = good(&rules, "barley");
    let fish = good(&rules, "white_fish");
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    farm.market_capacity_ml_per_unit =
        4 * (rules.goods[barley].volume_ml + rules.goods[fish].volume_ml);
    farm.market_capacity_g_per_unit =
        4 * (rules.goods[barley].weight_g + rules.goods[fish].weight_g);
    want(&rules, &mut state.places[1], THIRD, "white_fish", 10);
    spare(&rules, &mut state.places[1], THIRD, "barley", 10);
    let plan = the_plan(&rules, 6, 5);
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let visit = Visit::new(
        &rules,
        &state.places[0],
        0,
        state.places[0].trade.expeditions[0].clone(),
    )
    .unwrap();
    let mut control = None;
    for suppress in [false, true] {
        let place = state.places[1].clone();
        let day =
            PlaceDay::new_with(&rules, &place, &place.prices_milli, vec![visit.clone()]).unwrap();
        let mut group =
            GroupMarket::new(&rules, 1, &[1], vec![place], vec![day], vec![vec![false]]);
        group.suppress_barred_record = suppress;
        let caravan = group.participants.iter().position(|p| p.is_caravan());
        let caravan = caravan.unwrap();
        let pop = |slot| {
            let mut participants = group.participants.iter();
            participants.position(|p| p.kind == ParticipantKind::Pop(slot))
        };
        let (seller, buyer) = (pop(CLERGY).unwrap(), pop(THIRD).unwrap());
        let caravan_amount = group.participant_surplus(caravan, barley).unwrap();
        let caravan_ask = group.participant_asking_price(caravan, barley, caravan_amount);
        group.sales.push(Sale {
            id: 0,
            seller: caravan,
            local_place: 0,
            good: barley,
            pm: 1000,
            animals: Vec::new(),
            ask: caravan_ask,
            amount: caravan_amount,
            bids: vec![Bid::new(seller, u128::MAX, caravan_amount)],
        });
        let amount = group.participant_surplus(seller, fish).unwrap();
        let ask = group.participant_asking_price(seller, fish, amount);
        group.sales.push(Sale {
            id: 1,
            seller,
            local_place: 0,
            good: fish,
            pm: 1000,
            animals: Vec::new(),
            ask,
            amount,
            bids: Vec::new(),
        });
        let valuation = group.seller_valuation(buyer, seller, fish).unwrap();
        let terms = Terms {
            price: ask,
            bid: ask,
        };
        let plan = group
            .find_best_quantity(1, buyer, terms, None, true, &valuation)
            .unwrap()
            .expect("resident trade fits the opening pool");
        group.commit_trade(0, plan).unwrap();
        assert_eq!(group.trace.len(), 1);
        assert_eq!(
            group.sales[0].amount, 0,
            "the sweep closed the caravan sale"
        );
        assert_eq!(group.days[0].visitors[0].pool_barred, !suppress);
        assert!(!group.days[0].visitors[0].traded_today);
        let snapshot = sweep_snapshot(&group);
        if let Some(first) = &control {
            assert_eq!(
                &snapshot, first,
                "recording the barred sale does not change the market"
            );
        } else {
            control = Some(snapshot);
        }
    }
}
