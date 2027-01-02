//! No move leaves the people of a place less food (CK-776 slice 4, rule 5).

use super::chain_support::{FarmOf, method_at, place_of};
use super::chains::coast;
use super::*;
use crate::start_formulas::YEAR_KCAL;
use crate::tests::good_at;
use ck_economy_consumption::fixtures::fresh_food::{made, people};

/// The kcal the people of a place eat of so much, less what work uses up.
fn eaten(eaters: &Eaters, made: &[&[Fraction]], used: &[u128]) -> u128 {
    eaters.meals(eaters.units(made, used).unwrap()).kcal()
}

#[test]
fn the_hold_limits_what_the_loss_of_a_field_costs() {
    let rules = crate::fixtures::shipped();
    let place = people(&rules);
    let (eaters, idle) = (
        Eaters::new(&rules, &place).unwrap(),
        vec![0; rules.goods.len()],
    );
    let oats = good_at(&rules, "oats");
    let hold =
        u128::from(rules.goods[oats].pop_limit_milli) * u128::from(place.pops[0].workers) / 1000;
    let rest = made(&rules, &[("oats", hold)]);
    let field = made(&rules, &[("oats", 70)]);
    let of_rest = eaten(&eaters, &[&rest], &idle);
    assert!(of_rest < eaters.need);
    assert_eq!(eaten(&eaters, &[&rest, &field], &idle), of_rest);
    // What work uses up is nobody's food.
    let mut used = idle;
    used[oats] = 70;
    assert_eq!(eaten(&eaters, &[&rest, &field], &used), of_rest);
    used[oats] = 71;
    assert!(eaten(&eaters, &[&rest, &field], &used) < of_rest);
}

#[test]
fn a_place_with_plenty_has_no_more_food_than_its_people_need() {
    let rules = crate::fixtures::shipped();
    let place = people(&rules);
    let eaters = Eaters::new(&rules, &place).unwrap();
    let plenty = made(
        &rules,
        &["oats", "barley", "peas_beans"].map(|good| (good, 1_000_000_000)),
    );
    let need = u128::from(place.pops[0].workers) * YEAR_KCAL;
    assert_eq!(eaters.need, need);
    assert_eq!(
        eaten(&eaters, &[&plenty], &vec![0; rules.goods.len()]),
        need
    );
}

/// The river fishing among the moves of a farm in a place of so many people, and the look's answer, when fish has `times` its
/// price.
pub(super) fn river(
    rules: &Rules,
    farms: &[FarmOf<'_>],
    workers: u64,
    times: u64,
) -> (Vec<MoveLook>, Option<MoveLook>) {
    let mut place = place_of(rules, farms);
    place.pops[0].workers = workers;
    let mut prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    for fish in ["salmon", "eels", "freshwater_fish"] {
        prices[good_at(rules, fish)] *= times;
    }
    let land = LandCounts {
        river: true,
        ..coast()
    };
    let look = look_in_year(
        rules,
        &place,
        &land,
        0,
        12,
        Some(769),
        &prices,
        &BTreeMap::new(),
    )
    .unwrap();
    let answer = look.answer.map(|index| look.moves[index].clone());
    let fishing = method_at(rules, "river_fishing");
    let moves = look.moves.into_iter().filter(|item| item.method == fishing);
    (moves.collect(), answer)
}

pub(super) fn field(units: u32) -> FarmOf<'static> {
    FarmOf {
        levels: &[("mixed_farming", 1)],
        units,
        stock: &[("iron_tools", 100)],
    }
}

#[test]
fn a_hungry_place_never_gives_a_field_for_less_food_whatever_fish_costs() {
    let rules = crate::fixtures::shipped();
    for times in [1, 4, 1000] {
        let (moves, answer) = river(&rules, &[field(5)], 780, times);
        let gives_field = |item: &MoveLook| !item.plan.as_ref().unwrap().sources.is_empty();
        assert!(moves.iter().any(gives_field), "it is among the moves");
        assert!(moves.iter().all(|item| !item.passes()));
        assert!(answer.is_none_or(|item| item.keeps_food));
        if times == 1000 {
            let stopped = moves.iter().filter(|item| item.surplus.positive());
            assert!(stopped.clone().count() > 0);
            assert!(
                stopped
                    .clone()
                    .all(|item| item.makes_more && !item.keeps_food)
            );
        }
    }
}

#[test]
fn a_fed_place_is_not_made_hungry_and_one_with_plenty_chooses_by_worth() {
    let rules = crate::fixtures::shipped();
    let farms = [field(5), field(5), field(5)];
    let paying = |workers| {
        let (moves, _) = river(&rules, &farms, workers, 1000);
        moves
            .into_iter()
            .filter(|item| item.surplus.positive())
            .map(|item| (item.plan.unwrap().grounds.len(), item.keeps_food))
            .collect::<Vec<_>>()
    };
    // Three fields feed just over 160 people for a year, and two do not, whatever is fished in the room of the third.
    assert_eq!(paying(160), [1, 2, 3, 4, 5].map(|levels| (levels, false)));
    // For 150 people two fields and three fishing levels are enough, and fewer fishing levels are not.
    assert_eq!(
        paying(150),
        [1, 2, 3, 4, 5].map(|levels| (levels, levels >= 3))
    );
    let (moves, answer) = river(&rules, &farms, 20, 1000);
    assert!(moves.iter().any(MoveLook::passes));
    assert_eq!(answer.unwrap().method, method_at(&rules, "river_fishing"));
}

/// Whether a farm that fishes and cures on its own turf may give the turf up for shells, by every such move that gains.
fn turf_for_shells(neighbour: &[(&str, u32)]) -> Vec<bool> {
    let mut rules = crate::fixtures::shipped();
    let shore = method_at(&rules, "shore_gathering");
    let turf = method_at(&rules, "turf_cutting");
    let farm = rules.buildings.iter_mut().find(|def| def.id == "farm");
    let method = &mut farm.unwrap().methods[shore];
    method.annual_output.retain(|good, _| good == "shells");
    method.made_by.retain(|good, _| good == "shells");
    // The brushwood it brings home would burn as well as turf.
    method.byproducts.clear();
    // The store is small, and the month's fish needs room beside these.
    let stock = [("sea_salt", 200), ("iron_tools", 5), ("hemp", 10)];
    let cures = FarmOf {
        levels: &[("sea_fishing", 1), ("fish_curing", 1), ("turf_cutting", 1)],
        units: 8,
        stock: &stock,
    };
    let other = FarmOf {
        levels: neighbour,
        units: 5,
        stock: &stock,
    };
    let mut place = place_of(&rules, &[cures, other]);
    place.pops[0].workers = 10;
    let mut prices = vec![1; rules.goods.len()];
    prices[good_at(&rules, "shells")] = 1_000_000;
    let look = look_in_year(
        &rules,
        &place,
        &coast(),
        0,
        12,
        Some(769),
        &prices,
        &BTreeMap::from([("shells".into(), 1_000_000)]),
    )
    .unwrap();
    let gives_turf = |item: &MoveLook| {
        let given = &item.plan.as_ref().unwrap().sources;
        let records = &place.buildings[0].level_records;
        given.len() == 1
            && records
                .iter()
                .any(|record| record.number == given[0] && record.method as usize == turf)
    };
    look.moves
        .iter()
        .filter(|item| item.method == shore && item.surplus.positive() && gives_turf(item))
        .map(|item| item.keeps_food)
        .collect()
}

#[test]
fn a_feeder_that_goes_takes_the_food_of_its_curer_with_it() {
    let stops = turf_for_shells(&[]);
    assert!(
        !stops.is_empty() && stops.iter().all(|keeps| !keeps),
        "{stops:?}"
    );
    // With a neighbour's turf to burn the curer can go on, and such a move can pass.
    let with_turf = turf_for_shells(&[("turf_cutting", 1)]);
    assert!(with_turf.contains(&true), "{with_turf:?}");
}
