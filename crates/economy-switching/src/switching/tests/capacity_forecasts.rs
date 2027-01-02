//! Capacity forecasts.

use super::*;

#[test]
fn ck499_structural_charges_stay_out_of_pause_and_capacity_decisions() {
    let (mut rules, mut place, land, prices) = capacity_review_fixture();
    crate::fixtures::without_byproducts(&mut rules);
    crate::tests::stock_fixture_upkeep(&rules, &mut place.buildings[0]);
    let def = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    def.methods[0].annual_output.insert("oats".into(), 100);
    def.methods[1].size_units = 2;
    def.methods[1].annual_output.insert("oats".into(), 59);
    test_offers(def, &mut place.buildings[0]);
    let mut costly = rules.clone();
    costly
        .building_costs
        .get_mut("farm")
        .unwrap()
        .get_mut(place.buildings[0].form.key())
        .unwrap()
        .straw += 1_000_000;
    let cost = |rules: &Rules| {
        let def = rules
            .buildings
            .iter()
            .find(|kind| kind.id == "farm")
            .unwrap();
        crate::building_condition::forecast_annual_maintenance_cost(
            rules,
            def,
            &place.buildings[0],
            &prices,
        )
        .unwrap()
    };
    assert!(cost(&costly) > cost(&rules));
    let orders = BTreeMap::from([("oats".into(), 100_000)]);
    let base = test_look_in_year(&rules, &place, &land, 0, 5, Some(768), &prices, &orders).unwrap();
    let expensive =
        test_look_in_year(&costly, &place, &land, 0, 5, Some(768), &prices, &orders).unwrap();
    let base_move = base.moves.iter().rfind(|entry| entry.method == 1).unwrap();
    let costly_move = expensive
        .moves
        .iter()
        .rfind(|entry| entry.method == 1)
        .unwrap();
    assert_eq!(base_move.staying, Fraction::integer(100));
    assert_eq!(base_move.switching, Fraction::integer(118));
    assert!(base_move.surplus.negative);
    // The margin is a fifth of what the level earns once its tools of 1 are paid (CK-784).
    assert_eq!(base_move.surplus.magnitude, Fraction::ratio(9, 5));
    assert!(base.answer.is_none());
    assert_eq!(base_move.staying, costly_move.staying);
    assert_eq!(base_move.switching, costly_move.switching);
    assert_eq!(base_move.surplus, costly_move.surplus);
    assert_eq!(
        base_move.plan.as_ref().unwrap().grounds,
        costly_move.plan.as_ref().unwrap().grounds
    );
    let mut ordinary_pause = place.clone();
    let mut costly_pause = place;
    monthly_pause(
        &rules,
        &mut ordinary_pause,
        5,
        &crate::FarmlandQuality::uniform(1000),
    )
    .unwrap();
    monthly_pause(
        &costly,
        &mut costly_pause,
        5,
        &crate::FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert!(!ordinary_pause.buildings[0].level_records[0].paused);
    assert_eq!(
        ordinary_pause.buildings[0].level_records[0].paused,
        costly_pause.buildings[0].level_records[0].paused
    );
}

#[test]
fn ck499_capacity_move_ignores_building_wide_maintenance_charge() {
    let (mut rules, mut place, land, prices) = capacity_review_fixture();
    crate::fixtures::without_byproducts(&mut rules);
    let def = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    def.methods[0].size_units = 1;
    def.methods[0].jobs[0].places = 1;
    def.methods[0].annual_output.insert("oats".into(), 1);
    def.methods[1].size_units = 2;
    def.methods[1].jobs[0].places = 2;
    def.methods[1].annual_output.insert("oats".into(), 100);
    place.buildings[0].method_levels = vec![4, 0];
    crate::tests::sync_levels(&rules, &mut place.buildings[0]);
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    test_offers(def, &mut place.buildings[0]);
    crate::tests::stock_fixture_upkeep(&rules, &mut place.buildings[0]);
    let mut costly = rules.clone();
    costly
        .building_costs
        .get_mut("farm")
        .unwrap()
        .get_mut(place.buildings[0].form.key())
        .unwrap()
        .straw += 1_000_000;
    let orders = BTreeMap::from([("oats".into(), 100_000)]);
    let base = test_look_in_year(&rules, &place, &land, 0, 5, Some(768), &prices, &orders).unwrap();
    let expensive =
        test_look_in_year(&costly, &place, &land, 0, 5, Some(768), &prices, &orders).unwrap();
    let base_move = &base.moves[base.answer.unwrap()];
    let costly_move = &expensive.moves[expensive.answer.unwrap()];
    assert_eq!(base_move.method, 1);
    assert_eq!(base_move.plan.as_ref().unwrap().sources.len(), 1);
    assert_eq!(base_move.staying, costly_move.staying);
    assert_eq!(base_move.switching, costly_move.switching);
    assert_eq!(base_move.surplus, costly_move.surplus);
    assert_eq!(
        base_move.plan.as_ref().unwrap().sources,
        costly_move.plan.as_ref().unwrap().sources
    );
}

#[test]
fn the_decision_readers_value_a_methods_byproducts_with_its_output() {
    let (mut rules, place, land, mut prices) = capacity_review_fixture();
    let brushwood = crate::tests::good_at(&rules, "brushwood");
    let straw = crate::tests::good_at(&rules, "straw");
    let oats = crate::tests::good_at(&rules, "oats");
    prices[brushwood] = 2;
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    def.methods[0].annual_output.insert("oats".into(), 1200);
    def.methods[0].byproducts = BTreeMap::from([("brushwood".into(), 12_000)]);
    def.methods[0]
        .made_by
        .insert("brushwood".into(), "maker".into());
    def.methods[0].weight_byproducts = vec![crate::WeightByproduct {
        good: "straw".into(),
        from: vec!["oats".into()],
        ratio_pm: 1500,
    }];
    let def = def.clone();
    let values = output(
        &rules,
        &place,
        &place.buildings[0],
        &def,
        &def.methods[0],
        Some("pasture"),
        13,
        1,
        &crate::FarmlandQuality::uniform(1000),
        true,
        None,
        None,
    )
    .unwrap();
    // Five workers in five places on a method of one level: the fixed 12,000 a year in the winter months the season gives it.
    assert_eq!(values[brushwood], Fraction::integer(12_000));
    // The straw is the weight of the oats at the ratio, in trusses of 25 kg: 14.5 kg a bushel at one and a half.
    let weight = u128::from(rules.goods[oats].weight_g);
    assert_eq!(
        values[straw],
        values[oats].mul(&Fraction::ratio(
            weight * 1500,
            1000 * u128::from(rules.goods[straw].weight_g)
        ))
    );
    assert!(values[straw].cmp(&Fraction::integer(0)) == Ordering::Greater);
    // The look weighs the value of staying on the method against the value of switching: with the faggots the level's own method is
    // worth more than the processor's ten bushels, and without them it is worth nothing and the level moves.
    rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap()
        .methods[0]
        .annual_output
        .insert("oats".into(), 0);
    let orders = BTreeMap::from([("oats".into(), 100_000), ("brushwood".into(), 100_000)]);
    let weighed = |rules: &Rules| {
        let look =
            test_look_in_year(rules, &place, &land, 0, 1, Some(768), &prices, &orders).unwrap();
        let entry = look
            .moves
            .iter()
            .find(|entry| entry.method == 1 && entry.level == 0)
            .unwrap();
        (entry.staying.clone(), entry.switching.clone())
    };
    let (staying, switching) = weighed(&rules);
    assert!(staying.cmp(&switching) == Ordering::Greater);
    assert!(staying.cmp(&Fraction::integer(12_000)) != Ordering::Less);
    let mut bare = rules.clone();
    let farm = bare
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    farm.methods[0].byproducts.clear();
    farm.methods[0].weight_byproducts.clear();
    let (staying, switching) = weighed(&bare);
    assert!(staying.cmp(&Fraction::integer(12_000)) == Ordering::Less);
    assert!(switching.cmp(&staying) == Ordering::Greater);
}
