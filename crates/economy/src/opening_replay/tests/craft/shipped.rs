//! Actual shipped craft recipes, output caps, and a three-day production chain.
use super::*;

#[test]
fn shipped_charcoal_pile_and_bloomery_deliver_to_smithy_with_zero_own_cap() {
    let mut rules = shipped();
    output_good(&mut rules, FILLER, 1);
    for (kind, output, held) in [
        ("charcoal_pile", "charcoal", vec![(WOOD, 3)]),
        (
            "bloomery",
            "wrought_iron",
            vec![("bog_ore", 1), ("charcoal", 12)],
        ),
    ] {
        let recipe = &method(&rules, kind).recipes[0];
        let mut place = fixture(&rules, kind);
        place.buildings.push(building(&rules, "smithy", 1));
        stock(&rules, &mut place, 0, &held);
        let g = good(&rules, output);
        assert_eq!(
            rules.goods[g].pop_limit_milli,
            if kind == "charcoal_pile" { 1000 } else { 200 }
        );
        assert_eq!(
            crate::daily_capacity::good_cap(&rules, &place.buildings[0], g).unwrap(),
            0
        );
        if rules.goods[g].stacked_outside {
            let target = crate::building_target_cap(&rules, &place.buildings[1], g).unwrap();
            place.buildings[1].stock[g] = target - 1;
        } else {
            room(
                &rules,
                &mut place.buildings[1],
                u128::from(rules.goods[g].volume_ml),
            );
        }
        let held_before = place.buildings[1].stock[g];
        let mut case = Case::new(&rules, place);
        assert_eq!(
            case.receipts
                .operational_room(&rules, &case.place, 0, g)
                .unwrap(),
            1
        );
        // Reserve all pre-existing charcoal in the smithy for its own group.
        if kind == "charcoal_pile" {
            let row = case.protection.free.get_mut(&Holding::Building(1)).unwrap();
            let mut reserved = vec![0; rules.goods.len()];
            reserved[g] = row[g];
            row[g] = 0;
            case.protection.reserved_recipe.insert((1, 0), reserved);
        }
        let selected = execute(&mut case, &rules, 0, recipe, &Q::from(2));
        assert_eq!(selected.batches, Q::ONE);
        assert_eq!(case.ledger.gross_recipe[g], 1);
        assert_eq!(case.receipts.today_own_make[0][g], 0);
        case.commit(&rules);
        assert_eq!(case.place.buildings[1].stock[g], held_before + 1);
        case.finish(&rules);
    }
}

#[test]
fn shipped_hewing_obeys_the_smaller_joint_output_limit() {
    let rules = shipped();
    let recipe = &method(&rules, "wright").recipes[0];
    let mut place = fixture(&rules, "wright");
    stock(&rules, &mut place, 0, &[(WOOD, 5)]);
    let (timber, brush) = (good(&rules, "hewn_timber_hard"), good(&rules, "brushwood"));
    let timber_cap = crate::daily_capacity::good_cap(&rules, &place.buildings[0], timber).unwrap();
    let brush_cap = crate::daily_capacity::good_cap(&rules, &place.buildings[0], brush).unwrap();
    place.buildings[0].stock[timber] = timber_cap - 1;
    place.buildings[0].stock[brush] = brush_cap - 2;
    let mut case = Case::new(&rules, place);
    assert_eq!(
        case.receipts
            .operational_room(&rules, &case.place, 0, timber)
            .unwrap(),
        1
    );
    assert_eq!(
        case.receipts
            .operational_room(&rules, &case.place, 0, brush)
            .unwrap(),
        2
    );
    assert_eq!(
        execute(&mut case, &rules, 0, recipe, &Q::from(2)).batches,
        Q::ONE
    );
    assert_eq!(
        (
            case.ledger.gross_recipe[timber],
            case.ledger.gross_recipe[brush]
        ),
        (1, 2)
    );
    assert_eq!(case.production.carry[0][0][brush], q(1, 2));
    case.commit(&rules);
    case.finish(&rules);
}

#[test]
fn shipped_charcoal_iron_and_smithing_chain_uses_previous_day_stock_only() {
    let rules = shipped();
    let charcoal_recipe = &method(&rules, "charcoal_pile").recipes[0];
    let iron_recipe = &method(&rules, "bloomery").recipes[0];
    let tool_recipe = &method(&rules, "smithy").recipes[0];
    let (charcoal, iron, tools) = (
        good(&rules, "charcoal"),
        good(&rules, "wrought_iron"),
        good(&rules, "iron_tools"),
    );
    let mut place = empty_fixture(&rules, building(&rules, "charcoal_pile", 2));
    place.buildings.push(building(&rules, "bloomery", 2));
    place.buildings.push(building(&rules, "smithy", 1));
    place
        .buildings
        .push(farm(&rules, &[("mixed_farming", 1)], "pasture"));
    // The two-level pile keeps one charcoal. Twenty-three remain to share
    // between the bloomery (twelve, enough for two iron) and the smithy (eleven).
    assert_eq!(
        crate::daily_capacity::good_cap(&rules, &place.buildings[0], charcoal).unwrap(),
        1
    );
    stock(&rules, &mut place, 0, &[(WOOD, 32)]);
    stock(&rules, &mut place, 1, &[("bog_ore", 1)]);
    let mut case = Case::new(&rules, place);
    case.setup_work(0, 0, charcoal_recipe, Q::from(24));
    case.setup_work(1, 0, iron_recipe, Q::from(2));
    case.setup_work(2, 0, tool_recipe, Q::ONE);
    case.day(&rules).run(date(769, 1, 2, 12)).unwrap();
    assert_eq!(case.ledger.gross_recipe[charcoal], 24);
    assert_eq!(case.ledger.gross_recipe[iron], 0);
    assert_eq!(case.ledger.gross_recipe[tools], 0);
    assert_eq!(case.place.buildings[1].stock[charcoal], 0);
    case.commit(&rules);
    assert_eq!(case.place.buildings[0].stock[charcoal], 1);
    assert_eq!(case.place.buildings[1].stock[charcoal], 12);
    assert_eq!(case.place.buildings[2].stock[charcoal], 11);
    case.protection.free = stock_rows(&case.place).unwrap();
    case.setup_work(0, 0, charcoal_recipe, Q::ZERO);
    case.setup_work(1, 0, iron_recipe, Q::from(2));
    case.setup_work(2, 0, tool_recipe, Q::ONE);
    case.day(&rules).run(date(769, 1, 3, 12)).unwrap();
    assert_eq!(case.ledger.gross_recipe[iron], 2);
    assert_eq!(case.ledger.gross_recipe[tools], 0);
    assert_eq!(case.place.buildings[2].stock[iron], 0);
    case.commit(&rules);
    assert_eq!(case.place.buildings[2].stock[iron], 2);
    case.protection.free = stock_rows(&case.place).unwrap();
    case.setup_work(1, 0, iron_recipe, Q::ZERO);
    case.setup_work(2, 0, tool_recipe, Q::ONE);
    case.day(&rules).run(date(769, 1, 4, 12)).unwrap();
    assert_eq!(case.ledger.gross_recipe[tools], 1);
    case.commit(&rules);
    case.finish(&rules);
}
