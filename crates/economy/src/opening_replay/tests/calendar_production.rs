use super::*;
use crate::{Method, WeightByproduct};

#[test]
fn exact_noon_window_including_virtual_year_zero() {
    for (start, first, last, count) in [
        (
            date(768, 10, 9, 0),
            date(767, 10, 9, 0),
            date(768, 10, 8, 0),
            366,
        ),
        (
            date(768, 11, 1, 11),
            date(767, 11, 1, 0),
            date(768, 10, 31, 0),
            366,
        ),
        (
            date(768, 11, 1, 12),
            date(767, 11, 1, 0),
            date(768, 10, 31, 0),
            366,
        ),
        (
            date(768, 11, 1, 13),
            date(767, 11, 2, 0),
            date(768, 11, 1, 0),
            366,
        ),
        (
            date(768, 2, 29, 0),
            date(767, 2, 28, 0),
            date(768, 2, 28, 0),
            366,
        ),
        (
            date(769, 2, 28, 0),
            date(768, 2, 28, 0),
            date(769, 2, 27, 0),
            366,
        ),
        (
            date(768, 10, 9, 14),
            date(767, 10, 10, 0),
            date(768, 10, 9, 0),
            366,
        ),
        (date(1, 1, 1, 0), date(0, 1, 1, 0), date(0, 12, 31, 0), 365),
        (date(1, 10, 1, 0), date(0, 10, 1, 0), date(1, 9, 30, 0), 365),
    ] {
        let days = calendar::window(start).unwrap();
        assert_eq!((days[0], days[count - 1], days.len()), (first, last, count));
    }
    assert_eq!(calendar::month_days(0, 2), 28);
    let rules = shipped();
    let mut place = empty_fixture(&rules, farm(&rules, &[("mixed_farming", 1)], "pasture"));
    let ledger = replay_place(
        &rules,
        &mut place,
        &land(rules.fertility_reference_pm),
        530_000,
        date(1, 1, 1, 0),
    )
    .unwrap();
    assert!(ledger.gross_produced.iter().any(|&units| units > 0));
}

pub(super) fn method_mut<'a>(rules: &'a mut Rules, id: &str) -> &'a mut Method {
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
        .iter_mut()
        .find(|m| m.id == id)
        .unwrap()
}

pub(super) fn only_output(method: &mut Method, good: &str, annual: u64) {
    method.annual_output = BTreeMap::from([(good.to_owned(), annual)]);
    method.byproducts.clear();
    method.weight_byproducts.clear();
    method.made_by.clear();
}

#[test]
fn carries_are_separate_for_methods_of_the_same_building() {
    let mut rules = shipped();
    rules.seasons.remove("hemp");
    for id in ["mixed_farming", "sea_fishing"] {
        let method = method_mut(&mut rules, id);
        only_output(method, "hemp", 200);
        method.resource = "none".into();
    }
    let building = farm(
        &rules,
        &[("mixed_farming", 1), ("sea_fishing", 1)],
        "pasture",
    );
    let place = empty_fixture(&rules, building);
    let mut production = Production::new(&rules, &place, date(769, 1, 1, 0)).unwrap();
    let output = production
        .day(
            &rules,
            &place.buildings[0],
            &land(1000),
            0,
            date(769, 1, 1, 0),
        )
        .unwrap();
    assert_eq!(output[good(&rules, "hemp")], 0);
    let second = production
        .day(
            &rules,
            &place.buildings[0],
            &land(1000),
            0,
            date(769, 1, 2, 0),
        )
        .unwrap();
    assert_eq!(second[good(&rules, "hemp")], 2);
}

#[test]
fn working_levels_sum_before_floor_and_use_exact_fertility() {
    let mut rules = shipped();
    rules.seasons.remove("hemp");
    rules.fertility_reference_pm = 1000;
    rules
        .suitability
        .get_mut("pasture")
        .unwrap()
        .insert("hemp".into(), 500);
    only_output(method_mut(&mut rules, "mixed_farming"), "hemp", 20);
    let building = farm(&rules, &[("mixed_farming", 2)], "pasture");
    let total = raw_window(&rules, building, &land(1250), date(770, 1, 1, 0));
    assert_eq!(total[good(&rules, "hemp")], 25);
}

#[test]
fn season_share_is_divided_by_month_days_or_year_days() {
    let mut rules = shipped();
    let method = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[0]
        .clone();
    rules
        .seasons
        .insert("hemp".into(), vec![250, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 750]);
    only_output(method_mut(&mut rules, "mixed_farming"), "hemp", 101);
    method_mut(&mut rules, "mixed_farming").resource = "none".into();
    let building = farm(&rules, &[("mixed_farming", 1)], "pasture");
    let place = empty_fixture(&rules, building);
    let mut production = Production::new(&rules, &place, date(769, 1, 1, 0)).unwrap();
    let g = good(&rules, "hemp");
    let mut january = 0;
    for day in 1..=31 {
        january += production
            .day(
                &rules,
                &place.buildings[0],
                &land(1000),
                0,
                date(769, 1, day, 0),
            )
            .unwrap()[g];
    }
    assert_eq!(january, 25);
    assert_eq!(
        production
            .day(
                &rules,
                &place.buildings[0],
                &land(1000),
                0,
                date(769, 2, 1, 0)
            )
            .unwrap()[g],
        0
    );
    rules.seasons.remove("hemp");
    assert_eq!(
        production::season(&rules, &method, "hemp", date(768, 2, 1, 0)),
        ck_sim::exact_ratio::ExactRatio::from_unsigned(1, 366)
    );
}

#[test]
fn fixed_brushwood_byproduct_does_not_inherit_ground_or_fertility() {
    let rules = shipped();
    for ground in ["pasture", "forest"] {
        let building = farm(&rules, &[("mixed_farming", 1)], ground);
        let total = raw_window(
            &rules,
            building,
            &land(rules.fertility_reference_pm / 2),
            date(768, 10, 9, 0),
        );
        assert_eq!(total[good(&rules, "brushwood")], 270, "{ground}");
    }
}

#[test]
fn weight_byproduct_uses_exact_grain_before_emission() {
    let mut rules = shipped();
    rules.seasons.remove("grain");
    let oats = good(&rules, "oats");
    let straw = good(&rules, "straw");
    rules.goods[oats].weight_g = 1;
    rules.goods[straw].weight_g = 1;
    rules
        .suitability
        .get_mut("pasture")
        .unwrap()
        .insert("oats".into(), 500);
    let method = method_mut(&mut rules, "mixed_farming");
    only_output(method, "oats", 5);
    method.weight_byproducts = vec![WeightByproduct {
        good: "straw".into(),
        from: vec!["oats".into()],
        ratio_pm: 2000,
    }];
    let building = farm(&rules, &[("mixed_farming", 1)], "pasture");
    let total = raw_window(
        &rules,
        building,
        &land(rules.fertility_reference_pm),
        date(770, 1, 1, 0),
    );
    assert_eq!((total[oats], total[straw]), (2, 5));
}

#[test]
fn doubling_the_hemp_rule_doubles_historical_production() {
    let mut rules = shipped();
    let original = empty_fixture(&rules, farm(&rules, &[("mixed_farming", 1)], "pasture"));
    let land = land(rules.fertility_reference_pm);
    let mut first = original.clone();
    let mut second = original;
    method_mut(&mut rules, "mixed_farming")
        .annual_output
        .insert("hemp".into(), 30);
    let before = replay_place(&rules, &mut first, &land, 530_000, date(768, 10, 9, 0)).unwrap();
    let method = method_mut(&mut rules, "mixed_farming");
    method.annual_output.insert("hemp".into(), 60);
    let after = replay_place(&rules, &mut second, &land, 530_000, date(768, 10, 9, 0)).unwrap();
    let hemp = good(&rules, "hemp");
    assert!(before.gross_produced[hemp] > 0);
    assert_eq!(after.gross_produced[hemp], 2 * before.gross_produced[hemp]);
    assert_eq!(
        first.buildings[0].method_levels,
        second.buildings[0].method_levels
    );
}
