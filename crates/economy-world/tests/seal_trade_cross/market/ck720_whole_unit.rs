//! CK-720: a payment in whole units is also fair when it is worth no more than the buyer's bid.

use ck_economy_market::internal::testing::{NoonGroup, NoonVisit, ParticipantKind, PlacePool};

use crate::TradeOrders as _;
use crate::common::tick;
use crate::fixtures::expeditions::{at, hours, the_plan};
use crate::fixtures::{CLERGY, PEASANT, THIRD, capacity, good, herd_rules};
use crate::{PlaceState, Rules};
use ck_economy_consumption::fixtures::expeditions::two_places;
use ck_economy_consumption::fixtures::{settle_the_rest, spare};

/// Monks with herbs to spare who want barley, labourers with barley who lack herbs, and a visiting trader like them.
struct Fair {
    rules: Rules,
    place: PlaceState,
    visit: NoonVisit,
    barley: usize,
    herbs: usize,
}

impl Fair {
    fn new() -> Self {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        let (barley, herbs) = (good(&rules, "barley"), good(&rules, "herbs"));
        state
            .order_trade(&rules, 0, PEASANT, the_plan(&rules, 6, 5), hours(at(10, 5)))
            .unwrap();
        for hour in 5..=11 {
            tick(&rules, &mut state, at(10, hour));
        }
        let trip = state.places[0].trade.expeditions[0].clone();
        let mut visit = NoonVisit::new(&rules, &state.places[0], 0, trip).unwrap();
        visit.cargo_mut().fill(0);
        visit.cargo_mut()[barley] = 10;
        visit.trip_mut().plan.wanted.fill(0);
        let mut place = state.places.remove(1);
        capacity(&mut rules, &mut place, PEASANT, 1_000_000_000);
        settle_the_rest(&rules, &mut place, &[]);
        spare(&rules, &mut place, CLERGY, "herbs", 20);
        spare(&rules, &mut place, THIRD, "barley", 10);
        place.pops[CLERGY].stock[barley] = 0;
        place.pops[THIRD].stock[herbs] = 0;
        // The monks count a bushel as 173, whether they want one or ten of the thousand they aim for.
        place.prices_milli[barley] = 173;
        Self {
            rules,
            place,
            visit,
            barley,
            herbs,
        }
    }

    /// The market at a price of herbs. The visitor and the labourers each want four, and the visitor has `received` as many as
    /// that before.
    fn market(&self, herbs_price: u64, received: u64, barley_wanted: u128) -> NoonGroup<'_> {
        let mut place = self.place.clone();
        place.prices_milli[self.herbs] = herbs_price;
        let mut visit = self.visit.clone();
        visit.trip_mut().plan.wanted[self.herbs] = 4 + received;
        visit.trip_mut().received[self.herbs] = received;
        let mut group = NoonGroup::quiet(&self.rules, &place, vec![visit]);
        group.wants(CLERGY, self.barley, barley_wanted, 1000);
        group.wants(THIRD, self.herbs, 4, 4);
        group
    }

    /// Puts four herbs of the monks on sale at 50.
    fn offer(&self, group: &mut NoonGroup<'_>, bids: &[(usize, u128)]) {
        group.offer(CLERGY, self.herbs, bids);
    }
}

fn visitor(group: &NoonGroup<'_>) -> usize {
    group.caravan().unwrap()
}

fn resident(group: &NoonGroup<'_>, pop: usize) -> usize {
    group.turn_of(ParticipantKind::Pop(pop)).unwrap()
}

#[test]
fn ck720_a_visitor_and_a_neighbour_buy_with_whole_bushels() {
    let fair = Fair::new();
    for visiting in [true, false] {
        let mut group = fair.market(100, 0, 10);
        fair.offer(&mut group, &[]);
        let buyer = if visiting {
            visitor(&group)
        } else {
            resident(&group, THIRD)
        };
        group.place_bid_turn(1, buyer, None).unwrap();
        assert_eq!(group.sale_bids(0)[0].1, 150);
        assert_eq!(group.settle_round(1).unwrap(), 1);
        assert_eq!(group.deals(), [(4, 50, 346, vec![(fair.barley, 2)])]);
        assert_eq!(group.sale_amount(0), 0);
    }

    // A seller with room for one bushel in its plans sells what one bushel pays for.
    let mut group = fair.market(100, 0, 1);
    let buyer = visitor(&group);
    fair.offer(&mut group, &[(buyer, 150)]);
    assert_eq!(group.settle_round(1).unwrap(), 1);
    assert_eq!(group.deals(), [(3, 50, 173, vec![(fair.barley, 1)])]);
}

#[test]
fn ck720_the_second_bid_is_the_floor_and_the_winners_own_bid_the_ceiling() {
    let fair = Fair::new();
    for (bid, deal) in [
        (150, (4, 100, 519, vec![(fair.barley, 3)])),
        (120, (3, 100, 346, vec![(fair.barley, 2)])),
    ] {
        let mut group = fair.market(100, 0, 10);
        let bids = [(visitor(&group), bid), (resident(&group, THIRD), 100)];
        fair.offer(&mut group, &bids);
        group.settle_round(1).unwrap();
        assert_eq!(group.deals()[0], deal);
        assert_eq!(group.trace()[0].buyer, group.kind(visitor(&group)));
    }
}

#[test]
fn ck720_a_full_pool_is_tried_with_the_bid_that_failed() {
    let fair = Fair::new();
    // The visitor first bid 150 and has half of what it wants, so it bids 80 now. The labourers' 70 is the price, at which no
    // amount fits. At 150 four herbs for two bushels would, and the pool would be blamed.
    let mut group = fair.market(64, 4, 10);
    let bids = [(visitor(&group), 150), (resident(&group, THIRD), 70)];
    fair.offer(&mut group, &bids);
    group.settle_round(1).unwrap();
    assert_eq!(group.deals(), [(3, 50, 173, vec![(fair.barley, 1)])]);
    assert_eq!(group.trace()[0].buyer, ParticipantKind::Pop(THIRD));
    assert!(!group.visit(0).pool_barred());

    // What is left of the pool fits a herb and a bushel, so the sale stays open, but a bushel is too much for one herb.
    let mut group = fair.market(100, 0, 10);
    let bids = [(visitor(&group), 150)];
    fair.offer(&mut group, &bids);
    let [herb, bushel] = [fair.herbs, fair.barley].map(|good| &fair.rules.goods[good]);
    group.set_pool(PlacePool {
        volume_ml: u128::from(herb.volume_ml) + u128::from(bushel.volume_ml),
        weight_g: u128::from(herb.weight_g) + u128::from(bushel.weight_g),
    });
    assert_eq!(group.settle_round(1).unwrap(), 0);
    assert_eq!(group.sale_amount(0), 4);
    assert!(group.visit(0).pool_barred());

    // A sale that closes asks with the least of the bids: 55 finds no payment at 50, and 80 finds three for a bushel.
    for (herbs_price, barred) in [(44, false), (64, true)] {
        let mut group = fair.market(herbs_price, 4, 10);
        let bids = [(visitor(&group), 150)];
        fair.offer(&mut group, &bids);
        group.record_barred_closure(0).unwrap();
        assert_eq!(group.visit(0).pool_barred(), barred);
    }
}
