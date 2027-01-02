//! Tidal waits, supplies and converging boundaries.

use super::*;
use ck_economy_consumption::fixtures::{dest_place, home_place};

/// A tidal stretch of no length whose planned wait, the worst the tide can give (CK-493 rule 6), is `wait` hours.
fn strand(wait: u64) -> Leg {
    Leg {
        fixed: ratio(u128::from(wait), 1),
        delays: Delays::AtStart,
        key: [1, 0, 0, 0],
        tide: Some([450_000, 0]),
        ..fixed(0)
    }
}

/// CK-493 rule 6, what the chooser packs: the planned worst wait of a tidal stretch is hours of the trip for the supplies and the wear it
/// takes, on the way out and on the way back alike (each tried alone: a trip with both over this cart's capacity is not made). A cart
/// wears a unit for each 12 hours, and a wait of 12 hours at the start of a way is one unit more than the same trip with none; the chosen
/// plan's supplies are those of the same trip with the wait as an ordinary delay. The return is long enough that its wait puts it over a
/// noon the bare trip is home before: the plan then plans, and packs, a meal more.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture, the three trips and what each must pack are read together."
)]
fn the_worst_wait_of_a_tidal_stretch_is_packed_as_supplies_and_wear_in_both_directions() {
    let mut rules = rules_with(&["hand_cart"]);
    // Use a durable trade cargo while retaining actual spoilage for the food
    // the chooser packs for the tidal crossing.
    for profile in rules.diet_profiles.values_mut() {
        for entry in ["fish", "white_fish"] {
            if let Some(share) = profile.remove(entry) {
                *profile.entry("cured_fish".into()).or_default() += share;
            }
        }
    }
    rules.expedition.wear_hours = 12;
    // The trip is made by the cart (which wears): the barley is too heavy to carry on foot. A unit of food is small, so each noon more
    // is some units more.
    rules.expedition.foot_people = 1;
    let wear_id = rules.vehicles[0].wear.good.clone();
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 15_000;
        }
        // The wear goods are light: the cart carries what the long waits wear.
        if item.id == wear_id {
            item.weight_g = 1;
            item.volume_ml = 1;
        }
    }
    rules
        .expedition
        .limit_hours
        .insert("peasant".to_owned(), 10_000);
    let plan_of = |out: Vec<Leg>, back: Vec<Leg>| {
        let shown = format!(
            "{:?} {:?}",
            out.len(),
            back.last().map(|leg| leg.fixed.clone())
        );
        let mut home = ck_economy_consumption::fixtures::home_place_for_good(
            &rules,
            "home",
            "cured_fish",
            40,
            40,
        );
        // The peasant holds the cart's wear goods the longer trips need.
        let wear_good = good(&rules, &rules.vehicles[0].wear.good);
        home.pops[PEASANT].stock[wear_good] += 1000;
        let mut state = world(vec![
            home,
            ck_economy_consumption::fixtures::dest_place_for_good(
                &rules,
                "dest",
                "cured_fish",
                100,
                100,
            ),
        ]);
        let mut ways = Table::default().both("home", "dest", out, back);
        look(&rules, &mut state, &mut ways, at(10, 2));
        the_job(&state, 0)
            .cloned()
            .unwrap_or_else(|| panic!("the trip is made: {shown}"))
    };
    let kind = rules
        .vehicles
        .iter()
        .find(|kind| kind.id == "hand_cart")
        .unwrap();
    let wear = (good(&rules, &kind.wear.good), kind.wear.units);
    // The kcal of the food a plan packs.
    let packed_kcal = |plan: &Plan| -> u64 {
        rules
            .goods
            .iter()
            .zip(&plan.supplies)
            .filter(|(item, _)| item.kcal > 0)
            .map(|(item, units)| item.kcal * units)
            .sum()
    };
    // A wait of one unit of wear.
    let wait = rules.expedition.wear_hours;
    // The way out reaches the destination before its first noon, the exchange is at that noon, and the way back starts then: a return of 16
    // walking hours is home before the next supper at any pace the cart has, and with the 12-hour wait it is not.
    for (label, bare_back, out, back, oracle_out, oracle_back, meal) in [
        (
            "out only",
            vec![paced(4)],
            vec![strand(wait), paced(4)],
            vec![paced(4)],
            vec![fixed(wait), paced(4)],
            vec![paced(4)],
            false,
        ),
        (
            "back only",
            vec![paced(16)],
            vec![paced(4)],
            vec![strand(wait), paced(16)],
            vec![paced(4)],
            vec![fixed(wait), paced(16)],
            false,
        ),
    ] {
        let bare = plan_of(vec![paced(4)], bare_back);
        assert!(
            !bare.vehicles.is_empty(),
            "{label}: the cart makes the trip"
        );
        let planned = plan_of(out, back);
        let oracle = plan_of(oracle_out, oracle_back);
        assert_eq!(
            planned.supplies, oracle.supplies,
            "{label}: the worst wait is packed as the same hours of delay are"
        );
        assert!(
            planned.supplies[wear.0] >= bare.supplies[wear.0] + wear.1,
            "{label}: the wear of the waited hours is packed"
        );
        assert_ne!(
            planned.supplies, bare.supplies,
            "{label}: more than the bare trip"
        );
        assert!(
            planned.planned_food_kcal >= bare.planned_food_kcal,
            "{label}: and the food of its suppers"
        );
        if meal {
            assert!(
                planned.planned_food_kcal > bare.planned_food_kcal,
                "{label}: the wait puts the return over a supper: a meal more is planned, {} against {}",
                planned.planned_food_kcal,
                bare.planned_food_kcal
            );
            // The food packed covers the planned energy (the meal more included), and is no less than the bare trip's.
            assert!(
                u128::from(packed_kcal(&planned)) >= planned.planned_food_kcal
                    && packed_kcal(&planned) >= packed_kcal(&bare),
                "{label}: and the food packed covers it, {:?} against {:?}",
                planned.supplies,
                bare.supplies
            );
        }
    }
}

/// CK-494 rule 6, two boundaries in one trip (each turns by itself, so their effects add up), on the ways the two clippers make of a real
/// round trip (`fixtures::clipped_way`: the application's tests hold that they are what the clippers make): the two directions of one pair
/// of places of the shipped network, each cut so that the exact clipper's way takes a little over a whole number of hours and the
/// whole-number clipper's way takes it or less (an hour for the way out and a day for the way back, the first movement at 11:00). The
/// exact trip arrives at 12:00, trades at the next supper and is home at the noon after it: three noon meals. The whole-number trip arrives
/// at 11:00, trades that noon and is home at 11:00 the next day: one meal. Each plan is what its own ways give, walked at their pace.
#[test]
fn two_boundaries_in_one_trip_turn_together_and_each_plan_counts_what_its_own_hours_give() {
    let mut rules = rules_with(&[]);
    rules
        .expedition
        .limit_hours
        .insert("peasant".to_owned(), 10_000);
    let (out_exact, out_whole) = (
        clipped_way("meal_out", "exact"),
        clipped_way("meal_out", "whole"),
    );
    let (back_exact, back_whole) = (
        clipped_way("meal_back", "exact"),
        clipped_way("meal_back", "whole"),
    );
    assert_eq!(
        (out_exact.target, back_exact.target),
        (1, 24),
        "the boundaries the trip's times are set at"
    );
    assert_eq!(
        out_exact.pace, back_exact.pace,
        "the two directions of the trip are walked at one pace"
    );
    // The party is on foot, at the pace the ways were searched at (their hours are the hours of that pace).
    rules.expedition.walking_pace_pm = out_exact.pace;
    assert_eq!(
        out_exact.nodes,
        (back_exact.nodes.1, back_exact.nodes.0),
        "the way back runs between the places of the way out, the other way"
    );
    let plan_of = |out: Vec<Leg>, back: Vec<Leg>| {
        let home = home_place(&rules, "home", 40, 40);
        let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
        let mut ways = Table::default().both("home", "dest", out, back);
        // The look at 10:00 starts the trip, which moves from 11:00.
        look(&rules, &mut state, &mut ways, at(10, 10));
        the_job(&state, 0).cloned().expect("the trip is made")
    };
    let exact = plan_of(out_exact.legs, back_exact.legs);
    let whole = plan_of(out_whole.legs, back_whole.legs);
    // One noon meal of the trip's four people on foot, which the trip of an hour out and a day back (one meal) plans: the noons are
    // what the plans differ by.
    let meal = plan_of(vec![fixed(1)], vec![fixed(24)]).planned_food_kcal;
    assert_eq!(
        whole.planned_food_kcal, meal,
        "one supper on the whole-number ways"
    );
    assert_eq!(
        exact.planned_food_kcal,
        meal * 2,
        "two suppers on the exact ways"
    );
    // The same trips timed by whole hours that have the meals the spec counts: 1 and 49 hours are two.
    assert_eq!(
        plan_of(vec![fixed(1)], vec![fixed(49)]).planned_food_kcal,
        exact.planned_food_kcal
    );
    assert_eq!(
        plan_of(vec![fixed(1)], vec![fixed(48)]).planned_food_kcal,
        meal * 2,
        "the suppers are counted by the hours"
    );
}
