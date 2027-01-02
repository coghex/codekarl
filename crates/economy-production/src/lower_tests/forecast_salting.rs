//! Salting in forecasts and offers.

use crate::fixtures::salters::{PLENTY, near, place, prices, rules, salters};
use crate::fixtures::{BOTH, good_at};
use crate::forecast::joint_projection::{JointProjection, LookUpkeep, current_joint_projection};
use crate::forecast::monthly_forecasts::monthly_forecast_values;
use crate::wage_offers::business_value_at;
use ck_economy::internal::hiring::staffed_production::definition;
use ck_economy::internal::salting::GOOD;
use ck_economy::{FarmlandQuality, PlaceState, Rules, WorkInHand};
use ck_sim::Date;
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

/// What one level can salt in a year, in pounds, with iron tools and enough of all it needs.
const LEVEL: u64 = 365 * 50;

/// The year of the first farm as it stands, if it may salt so many pounds.
fn year(rules: &Rules, place: &PlaceState, room: Option<u64>) -> JointProjection {
    let room = room.map(ExactRatio::from);
    let reserved = vec![0; rules.goods.len()];
    let context = LookUpkeep {
        place,
        quality: &FarmlandQuality::uniform(1000),
        reserved: &reserved,
        spare: &[],
        salting: room.as_ref(),
    };
    let building = &place.buildings[0];
    let def = definition(rules, building).unwrap();
    current_joint_projection(rules, building, def, 769, 1, &prices(rules), &context).unwrap()
}

#[test]
fn a_forecast_year_salts_what_it_may_and_opens_no_more_for_it() {
    let rules = rules();
    let place = place(&rules, &[salters(1, &PLENTY)], 0);
    let used = |year: &JointProjection, id: &str| year.used[good_at(&rules, id)];
    let good = good_at(&rules, GOOD);
    let free = year(&rules, &place, None);
    assert!(near(&free.output[good], &ExactRatio::from(LEVEL)));
    // Two thousand pounds are more than a month's work, so the room goes from month to month.
    for (room, most) in [(Some(2000), 2000), (Some(0), 0), (Some(LEVEL), LEVEL)] {
        let limited = year(&rules, &place, room);
        assert_eq!(*limited.salting.made(), ExactRatio::from(most));
        assert!(near(&limited.output[good], &ExactRatio::from(most)));
        // A fifth of a pound of salt, and 1,500 parts of meat at 1,350 to the pound of pork.
        assert_eq!(used(&limited, "sea_salt"), most.div_ceil(5));
        assert_eq!(used(&limited, "pork"), (most * 10).div_ceil(9));
        // Salted meat is never what a carcass gives: it is worth no more than its orders.
        assert!(!limited.cut[good].positive());
        // The hands and their tools are paid for all the same.
        assert!(room == Some(LEVEL) || limited.debit.cmp(&free.debit).is_lt());
    }
    let none = year(&rules, &place, Some(0));
    assert!(none.debit.positive());
    let level = year(&rules, &place, Some(LEVEL));
    assert_eq!((level.output, level.debit), (free.output, free.debit));
}

#[test]
fn a_salter_short_of_tools_makes_less_in_a_year_beside_a_butcher_or_alone() {
    let rules = rules();
    let (salted, pork) = (good_at(&rules, GOOD), good_at(&rules, "pork"));
    let stock = &PLENTY[..3];
    for butchers in [0, 1] {
        let levels = vec![("meat_salting", 1), ("butchering", butchers)];
        let made = [(100, false), (0, true), (0, false)].map(|(iron, ground)| {
            let mut place = place(&rules, &[(levels.clone(), stock.to_vec())], 0);
            let farm = &mut place.buildings[0];
            farm.stock[good_at(&rules, "iron_tools")] = iron;
            if ground {
                farm.local_tools = BOTH;
            }
            let free = year(&rules, &place, None);
            assert!(!free.cut[salted].positive() && !free.cut[pork].positive());
            // Room for a third of a year's work is enough for bare hands too, and all make it.
            let limited = year(&rules, &place, Some(LEVEL / 3));
            assert_eq!(*limited.salting.made(), ExactRatio::from(LEVEL / 3));
            assert_eq!(limited.used[pork], (LEVEL / 3 * 10).div_ceil(9));
            let salt = free.used[good_at(&rules, "sea_salt")];
            let made = free.salting.made();
            assert_eq!(
                ExactRatio::from(salt),
                (made / ExactRatio::from(5_u64)).ceil()
            );
            free.salting.made().clone()
        });
        let level = ExactRatio::from(LEVEL);
        let part = |parts: u64| &level * ExactRatio::from_unsigned(parts.into(), 4);
        assert_eq!(made, [part(4), part(3), part(2)], "{butchers}");
    }
}

#[test]
fn a_wage_offer_counts_slow_salting_but_no_orders() {
    let rules = rules();
    let value = |butchers: u32, iron: u64, orders: u128, held: u64| {
        let levels = vec![("meat_salting", 1), ("butchering", butchers)];
        let mut place = place(&rules, &[(levels, PLENTY.to_vec())], 0);
        if butchers > 0 {
            // Work for a butcher for the whole year.
            let carcass = WorkInHand {
                species: "cattle".into(),
                work_milli: 1_000_000,
                outputs_milli: BTreeMap::from([("hides".into(), 100_000)]),
                ..Default::default()
            };
            let cutting = &mut place.buildings[0].recipe_state.work_in_hand;
            cutting.insert("butchering".into(), carcass);
        }
        place.buildings[0].stock[good_at(&rules, "iron_tools")] = iron;
        place.salted_meat_orders = orders;
        place.pops[0].stock[good_at(&rules, GOOD)] = held;
        place.prices_milli = prices(&rules);
        let quality = FarmlandQuality::uniform(1000);
        let date = Date {
            year: 769,
            month: 4,
            day: 1,
            hour: 12,
        };
        let year = business_value_at(&rules, &place, &place.buildings[0], 0, &quality, date);
        let def = definition(&rules, &place.buildings[0]).unwrap();
        let month = monthly_forecast_values(&rules, &place, 0, def, 4, 30, &quality).unwrap();
        (
            year.unwrap(),
            month
                .iter()
                .fold(ExactRatio::ZERO, |sum, level| sum + level),
        )
    };
    let [alone, beside] = [0, 1].map(|butchers| {
        let sold = value(butchers, 100, 1_000_000, 0);
        assert_eq!(value(butchers, 100, 0, 5000), sold);
        let bare = value(butchers, 0, 1_000_000, 0);
        assert_eq!(value(butchers, 0, 0, 5000), bare);
        assert!(bare.0 < sold.0 && bare.1 < sold.1);
        [sold, bare]
    });
    // The butcher's hides come on top of the salted meat, with good tools and with none.
    for (alone, beside) in alone.iter().zip(&beside) {
        assert!(alone.0 < beside.0, "{alone:?} {beside:?}");
        assert!(alone.1 < beside.1, "{alone:?} {beside:?}");
    }
}
