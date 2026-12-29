//! More food is worth its price where people are hungry, as far as they have room for it beside the rest (CK-781).

use super::place_food::{field, river};
use super::*;
use crate::opening_level_selection::foods;
use crate::tests::good_at;

const JANUARY: usize = 0;
const FEBRUARY: usize = 1;

/// What people hold of every food that keeps, unless a test says otherwise.
const PLENTY: u64 = 10_000;

/// Somebody who needs 3,650 kcal a year, 310 of them in January and 280 in February, and foods of one kcal a unit: salmon and
/// eels that come in January, other river fish that comes in February, and oats, barley and cured fish that keep.
pub(super) fn eaters(oats_held: u64) -> (Rules, Eaters) {
    let mut rules = crate::fixtures::shipped();
    for good in &mut rules.goods {
        good.kcal = 0;
    }
    for (id, month) in [
        ("salmon", JANUARY),
        ("eels", JANUARY),
        ("freshwater_fish", FEBRUARY),
    ] {
        let mut season = vec![0; 12];
        season[month] = 1000;
        rules.seasons.insert(id.into(), season);
        let good = good_at(&rules, id);
        rules.goods[good].kcal = 1;
    }
    for (id, hold) in [
        ("oats", oats_held),
        ("barley", PLENTY),
        ("cured_fish", PLENTY),
    ] {
        let good = good_at(&rules, id);
        rules.goods[good].kcal = 1;
        rules.goods[good].pop_limit_milli = hold * 1000;
    }
    let foods = foods(&rules, 1, |_| true).unwrap();
    (rules, Eaters { need: 3650, foods })
}

/// What a side adds that is worth its price, by food, when the place goes from `rest` to `end`. Its food is past every order
/// but for that of `ordered`.
fn more_with<'a>(
    (rules, eaters): &(Rules, Eaters),
    rest: &[(&'a str, u128)],
    end: &[(&'a str, u128)],
    ordered: &[&str],
) -> Vec<(&'a str, u128)> {
    let units = |made: &[(&str, u128)]| {
        let of = |food: &crate::opening_level_selection::Food| {
            let made = made.iter().find(|(id, _)| good_at(rules, id) == food.good);
            made.map_or(0, |(_, units)| *units)
        };
        eaters.foods.iter().map(of).collect::<Vec<_>>()
    };
    let (before, after) = (units(rest), units(end));
    let asked = eaters
        .foods
        .iter()
        .zip(before.iter().zip(&after))
        .map(|(food, (before, after))| {
            let side = after.saturating_sub(*before);
            if ordered.iter().any(|id| good_at(rules, id) == food.good) {
                Asked {
                    ordered: side,
                    ..Asked::default()
                }
            } else {
                Asked {
                    past: side,
                    ..Asked::default()
                }
            }
        })
        .collect::<Vec<_>>();
    let more = eaters.more(&eaters.meals(before), &after, &asked);
    end.iter()
        .map(|(id, _)| {
            let at = eaters
                .foods
                .iter()
                .position(|food| food.good == good_at(rules, id));
            (*id, more[at.unwrap()])
        })
        .filter(|(_, kcal)| *kcal > 0)
        .collect()
}

fn more<'a>(rest: &[(&'a str, u128)], end: &[(&'a str, u128)]) -> Vec<(&'a str, u128)> {
    more_with(&eaters(PLENTY), rest, end, &[])
}

#[test]
fn fresh_food_in_a_month_that_is_eaten_full_earns_nothing() {
    let rest = [("salmon", 310)];
    let end = [("salmon", 310), ("eels", 100), ("freshwater_fish", 60)];
    // Within its orders the fish of February is valued by them, and nothing is left over for the eels.
    let ordered = more_with(&eaters(PLENTY), &rest, &end, &["freshwater_fish"]);
    assert_eq!(ordered, []);
    assert_eq!(more(&rest, &end), [("freshwater_fish", 60)]);
    // Where January has room for a part, that part earns.
    let some = more(&[("salmon", 270)], &[("salmon", 270), ("eels", 100)]);
    assert_eq!(some, [("eels", 40)]);
}

#[test]
fn food_past_what_people_may_hold_earns_nothing() {
    let held = eaters(500);
    let end = [("oats", 600), ("cured_fish", 100)];
    assert_eq!(
        more_with(&held, &[("oats", 500)], &end, &[]),
        [("cured_fish", 100)]
    );
    // So with a field that is given up: its grain is worth what the people eat of it.
    let field = |held| more_with(&eaters(held), &[("oats", 1000)], &[("oats", 1400)], &[]);
    assert_eq!(field(PLENTY), [("oats", 400)]);
    assert_eq!(field(1000), []);
}

#[test]
fn two_foods_share_the_last_of_the_need_in_the_order_of_the_count() {
    let rest = [("oats", 3550)];
    let end = [("oats", 3550), ("barley", 80), ("cured_fish", 60)];
    assert_eq!(more(&rest, &end), [("barley", 80), ("cured_fish", 20)]);
    // Ordered food is laid first, and takes the room.
    let ordered = more_with(&eaters(PLENTY), &rest, &end, &["cured_fish"]);
    assert_eq!(ordered, [("barley", 40)]);
}

#[test]
fn food_that_takes_the_place_of_a_field_is_not_counted_twice() {
    let rest = [("oats", 2190)];
    assert_eq!(more(&rest, &[("oats", 3650)]), [("oats", 1460)]);
    let end = [("oats", 2190), ("barley", 1460)];
    assert_eq!(more_with(&eaters(PLENTY), &rest, &end, &["barley"]), []);
}

#[test]
fn eaten_fish_that_is_cured_earns_nothing() {
    // In a fed place, in a hungry one, and in one that eats all but a hundredth of its year.
    for (oats, cured) in [(3340, 50), (0, 50), (3303, 73)] {
        let rest = [("oats", oats), ("salmon", 310)];
        let end = [
            ("oats", oats),
            ("salmon", 310 - cured),
            ("cured_fish", cured),
        ];
        assert_eq!(more(&rest, &end), [], "{oats}");
    }
}

#[test]
fn fish_that_would_have_rotted_earns_in_full_when_it_is_cured() {
    let rest = [("salmon", 465)];
    let cured = |units| [("salmon", 465 - units), ("cured_fish", units)];
    assert_eq!(more(&rest, &cured(155)), [("cured_fish", 155)]);
    // Half of what a curer takes would have been eaten.
    assert_eq!(more(&rest, &cured(310)), [("cured_fish", 155)]);
}

#[test]
fn what_a_kept_level_leaves_uneaten_is_not_the_food_of_a_side() {
    let rest = [("salmon", 100), ("eels", 400)];
    assert_eq!(more(&rest, &[("eels", 400)]), []);
    assert_eq!(
        more(&[("eels", 100), ("salmon", 400)], &[("salmon", 400)]),
        []
    );
}

#[test]
fn a_hungry_place_with_free_room_fishes_for_more_than_its_orders() {
    let mut rules = crate::fixtures::shipped();
    // Nobody's diet names fish.
    for diet in rules.diet_profiles.values_mut() {
        *diet = BTreeMap::from([("oats".into(), 1000)]);
    }
    let opened = |farms: &[_], workers, times| {
        let (moves, _) = river(&rules, farms, workers, times);
        let mut open = moves
            .into_iter()
            .filter(|item| item.plan.as_ref().unwrap().sources.is_empty());
        open.next().unwrap()
    };
    let hungry = opened(&[field(6)], 780, 1);
    assert!(hungry.switching.positive() && hungry.keeps_food);
    let dear = opened(&[field(6)], 780, 2);
    assert_eq!(dear.switching, hungry.switching.add(&hungry.switching));
    // Four fields feed sixty people.
    let fed = opened(&[field(6), field(5), field(5), field(5)], 60, 1);
    assert!(!fed.switching.positive());
}

#[test]
fn a_part_of_a_unit_is_never_paid_for_twice() {
    // The side makes 400 and two fifths, of which the people order 100. They may hold 100 and no more.
    let (_, eaters) = eaters(100);
    let nothing = vec![0; eaters.foods.len()];
    let (mut end, mut asked) = (nothing.clone(), vec![Asked::default(); nothing.len()]);
    let oats = eaters
        .foods
        .iter()
        .position(|food| food.year(1)[12] == 1)
        .unwrap();
    end[oats] = 400;
    asked[oats].ordered = 100;
    asked[oats].past = 301;
    assert_eq!(
        eaters.more(&eaters.meals(nothing.clone()), &end, &asked),
        nothing
    );
}
