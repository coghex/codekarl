//! A caravan's whole stay: it posts its cargo, bids, and goes home with what it received.

use crate::Phase;
use crate::TradeOrders as _;
use crate::common::tick;
use crate::fixtures::expeditions::{at, hours, the_plan};
use crate::fixtures::{PEASANT, THIRD, good, herd_rules, stock};
use ck_economy_consumption::fixtures::expeditions::two_places;
use ck_economy_consumption::fixtures::{spare, target, want};

#[test]
fn caravan_posts_cargo_bids_receives_what_fits_never_reposts_and_starts_home() {
    let mut r = herd_rules();
    let mut state = two_places(&mut r);
    let (barley, fish) = (good(&r, "barley"), good(&r, "white_fish"));
    // Add a third pop at dest that ALSO wants white_fish so if the caravan reposted received fish
    // it would be bought away; rule 6/13 guarantees received goods are never surplus or posted!
    want(&r, &mut state.places[1], THIRD, "white_fish", 10);
    spare(&r, &mut state.places[1], THIRD, "oats", 100);
    state
        .order_trade(&r, 0, PEASANT, the_plan(&r, 6, 5), hours(at(10, 5)))
        .unwrap();
    for hour in 5..=12 {
        tick(&r, &mut state, at(10, hour));
    }
    let exp = &state.places[0].trade.expeditions[0];
    assert_eq!(exp.phase, Phase::Waiting);
    assert!(exp.received[fish] > 0, "caravan received fish");
    for day in 11..=15 {
        for hour in 0..=12 {
            tick(&r, &mut state, at(day, hour));
        }
        if state.places[0].trade.expeditions[0].phase == Phase::Homeward {
            break;
        }
        for hour in 13..=23 {
            tick(&r, &mut state, at(day, hour));
        }
    }
    let exp = &state.places[0].trade.expeditions[0];
    assert_eq!(exp.phase, Phase::Homeward);
    assert!(exp.traded);
    assert!(exp.cargo[fish] > 0, "caravan received fish");
    assert_eq!(exp.cargo[barley], 0, "caravan sold/handed off its barley");
    assert!(exp.assigns_home(&r, &exp.cargo));
    // Third pop did not receive the caravan's newly bought fish (never reposted).
    assert_eq!(
        stock(&r, &state.places[1], THIRD, "white_fish"),
        target(&r, &state.places[1], THIRD, "white_fish") - 10
    );
}
