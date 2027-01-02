//! Tests for barred bids, unsold food on returning caravans, and opening requotes.

use ck_economy_market::internal::testing::{
    NoonFlow, NoonGroup, NoonPlace, NoonVisit, ParticipantKind, PlacePool,
};

use crate::TradeOrders as _;
use crate::common::tick;
use crate::fixtures::expeditions::{at, hours, the_plan};
use crate::fixtures::{CLERGY, PEASANT, THIRD, good, herd_rules};
use ck_economy_consumption::fixtures::expeditions::two_places;
use ck_economy_consumption::fixtures::{spare, want};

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
    let mut visit = NoonVisit::new(&rules, &state.places[0], 0, trip).unwrap();
    visit.set_pool_barred(true);
    let mut dest = state.places[1].clone();
    let before = dest.pops[CLERGY].stock[barley];
    let mut flow = NoonFlow::new(rules.goods.len());
    let mut day = NoonPlace::new(&rules, &dest, &dest.prices_milli, vec![visit]).unwrap();
    let mut stayed = day
        .finish_visitors(&rules, &mut dest, &mut flow, hours(at(10, 12)))
        .unwrap();
    assert_eq!(stayed.len(), 1);
    assert_eq!(stayed[0].trip().phase, crate::Phase::Waiting);
    assert_eq!(stayed[0].trip().cargo[barley], 10);
    assert_eq!(dest.pops[CLERGY].stock[barley], before);
    assert_eq!(flow.entered()[barley], 0);
    let mut trip = stayed.remove(0).into_trip();
    crate::food_expedition::feed_one(&rules, &mut trip, hours(at(10, 18))).unwrap();
    let visit = NoonVisit::new(&rules, &state.places[0], 0, trip).unwrap();
    let mut next = NoonPlace::new(&rules, &dest, &dest.prices_milli, vec![visit]).unwrap();
    let finished = next
        .finish_visitors(&rules, &mut dest, &mut flow, hours(at(11, 12)))
        .unwrap();
    assert_eq!(finished[0].trip().phase, crate::Phase::Homeward);
    assert_eq!(finished[0].trip().cargo[barley], 0);
    assert_eq!(dest.pops[CLERGY].stock[barley], before + 10);
    assert_eq!(flow.entered()[barley], 10);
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
        let visit = NoonVisit::new(&rules, &state.places[0], 0, trip).unwrap();
        let place = state.places[1].clone();
        let day = NoonPlace::new(&rules, &place, &place.prices_milli, vec![visit]).unwrap();
        let mut group = NoonGroup::new(&rules, 1, &[1], vec![place], vec![day], vec![vec![false]]);
        let seller = group.caravan().unwrap();
        let buyer = group.turn_of(ParticipantKind::Pop(CLERGY)).unwrap();
        let good = good(&rules, "barley");
        let amount = group.participant_surplus(seller, good).unwrap();
        let ask = group.participant_asking_price(seller, good, amount);
        group.put_on_sale(seller, good, (ask, amount), &[(buyer, quote, amount)]);
        group.set_pool(PlacePool {
            volume_ml: 0,
            weight_g: 0,
        });
        group.record_barred_closure(0).unwrap();
        assert_eq!(group.visit(0).pool_barred(), expected);
        assert_eq!(group.sale_amount(0), amount);
        assert_eq!(group.sale_bids(0).len(), 1);
        assert_eq!(
            group.pool(),
            PlacePool {
                volume_ml: 0,
                weight_g: 0
            }
        );
        assert!(group.trace().is_empty());
        group.set_visit_barred(0, false);
        assert_eq!(group.settle_round(0).unwrap(), 0);
        assert_eq!(group.visit(0).pool_barred(), expected);
        assert!(group.trace().is_empty());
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
    let visit = NoonVisit::new(
        &rules,
        &state.places[0],
        0,
        state.places[0].trade.expeditions[0].clone(),
    )
    .unwrap();
    let mut control = None;
    for suppress in [false, true] {
        let place = state.places[1].clone();
        let day = NoonPlace::new(&rules, &place, &place.prices_milli, vec![visit.clone()]).unwrap();
        let mut group = NoonGroup::new(&rules, 1, &[1], vec![place], vec![day], vec![vec![false]]);
        group.suppress_barred_record(suppress);
        let caravan = group.caravan();
        let caravan = caravan.unwrap();
        let pop = |slot| group.turn_of(ParticipantKind::Pop(slot));
        let (seller, buyer) = (pop(CLERGY).unwrap(), pop(THIRD).unwrap());
        let caravan_amount = group.participant_surplus(caravan, barley).unwrap();
        let caravan_ask = group.participant_asking_price(caravan, barley, caravan_amount);
        group.put_on_sale(
            caravan,
            barley,
            (caravan_ask, caravan_amount),
            &[(seller, u128::MAX, caravan_amount)],
        );
        let amount = group.participant_surplus(seller, fish).unwrap();
        let ask = group.participant_asking_price(seller, fish, amount);
        group.put_on_sale(seller, fish, (ask, amount), &[]);
        let valuation = group.seller_valuation(buyer, seller, fish).unwrap();
        let plan = group
            .find_best_quantity((1, buyer), (ask, ask), None, true, &valuation)
            .unwrap()
            .expect("resident trade fits the opening pool");
        group.commit_trade(0, plan).unwrap();
        assert_eq!(group.trace().len(), 1);
        assert_eq!(group.sale_amount(0), 0, "the sweep closed the caravan sale");
        assert_eq!(group.visit(0).pool_barred(), !suppress);
        assert!(!group.visit(0).traded_today());
        let snapshot = group.sweep_snapshot();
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
