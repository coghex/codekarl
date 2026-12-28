//! The shipped crafts in the opening year.
use super::recipes::{Case, q, stock};
use super::*;
use crate::{Method, Recipe};
use ck_sim::exact_ratio::ExactRatio as Q;

fn method<'a>(rules: &'a Rules, kind: &str) -> &'a Method {
    &rules
        .buildings
        .iter()
        .find(|def| def.id == kind)
        .unwrap()
        .methods[0]
}

fn building(rules: &Rules, kind: &str, levels: u32) -> BuildingState {
    let mut building = building_state(rules, kind, levels, 1);
    building.method_levels[0] = levels;
    sync_levels(rules, &mut building);
    building
}

fn worked(case: &mut Case, rules: &Rules, recipe: &Recipe, batches: Q) -> Q {
    case.setup_work(0, 0, recipe, batches);
    let kind = case.place.buildings[0].kind.clone();
    case.day(rules)
        .execute(0, 0, method(rules, &kind), recipe)
        .unwrap()
        .batches
}

/// The opening part of the spec's first test (CK-657): the source's own room for the main good stops the work, and nothing
/// else does.
#[test]
fn a_workshop_stops_at_its_own_room_for_its_main_good() {
    let rules = shipped();
    let (wood, beams, brush, lime, tools) = (
        good(&rules, "hardwood"),
        good(&rules, "hewn_timber_hard"),
        good(&rules, "brushwood"),
        good(&rules, "lime"),
        good(&rules, "iron_tools"),
    );
    let hewing = &method(&rules, "wright").recipes[0];
    for (room, made, brushwood_full) in [(0, 0_u64, false), (3, 3, false), (20, 10, true)] {
        let mut place = empty_fixture(&rules, building(&rules, "wright", 1));
        // This farm has room for beams, but the wright's own store decides.
        place
            .buildings
            .push(farm(&rules, &[("mixed_farming", 1)], "pasture"));
        stock(&rules, &mut place, 0, &[("hardwood", 25)]);
        for (g, room) in [(beams, room), (brush, if brushwood_full { 0 } else { 60 })] {
            let cap = crate::daily_capacity::good_cap(&rules, &place.buildings[0], g).unwrap();
            place.buildings[0].stock[g] = cap - room;
        }
        let before = place.buildings[0].stock[beams];
        let mut case = Case::new(&rules, place);
        assert_eq!(
            worked(&mut case, &rules, hewing, Q::from(10)),
            Q::from(made)
        );
        // 2.5 loads a beam, opened as whole loads.
        assert_eq!(case.ledger.recipe_opened[wood], (made * 5).div_ceil(2));
        assert_eq!(
            case.ledger.pantry_consumed_milli[wood],
            Q::from(made * 2500)
        );
        assert_eq!(case.ledger.gross_recipe[beams], made);
        case.commit(&rules);
        assert_eq!(case.place.buildings[0].stock[beams], before + made);
        case.finish(&rules);
    }

    // A kiln's lime shares the indoor volume with everything else in the store.
    let burning = &method(&rules, "lime_kiln").recipes[0];
    let mut place = empty_fixture(&rules, building(&rules, "lime_kiln", 1));
    stock(
        &rules,
        &mut place,
        0,
        &[("limestone", 20), ("hardwood", 20)],
    );
    let capacity = crate::receipt_capacity_ml(&rules, &place.buildings[0]).unwrap();
    let used = crate::volume_used(&rules, &place.buildings[0].stock, None).unwrap();
    let free = 3 * u128::from(rules.goods[lime].volume_ml);
    place.buildings[0].stock[tools] =
        u64::try_from((capacity - used - free) / u128::from(rules.goods[tools].volume_ml)).unwrap();
    let mut case = Case::new(&rules, place);
    assert_eq!(worked(&mut case, &rules, burning, Q::from(8)), Q::from(3));
    assert_eq!(worked(&mut case, &rules, burning, Q::from(8)), Q::ZERO);
    assert_eq!(case.ledger.gross_recipe[lime], 3);
    assert_eq!(case.production.carry[0][0][lime], q(0, 1));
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
    stock(&rules, &mut place, 0, &[("hardwood", 32)]);
    stock(&rules, &mut place, 1, &[("bog_ore", 1)]);
    stock(&rules, &mut place, 2, &[("hardwood", 1)]);
    let mut case = Case::new(&rules, place);
    case.setup_work(0, 0, charcoal_recipe, Q::from(24));
    case.setup_work(1, 0, iron_recipe, Q::from(2));
    case.setup_work(2, 0, tool_recipe, Q::ONE);
    case.day(&rules)
        .run(date(769, 1, 2, 12), Hour::Noon)
        .unwrap();
    assert_eq!(case.ledger.gross_recipe[charcoal], 24);
    assert_eq!(case.ledger.gross_recipe[iron], 0);
    assert_eq!(case.ledger.gross_recipe[tools], 0);
    assert_eq!(case.place.buildings[0].stock[charcoal], 0);
    case.commit(&rules);
    // The pile has room for all it makes, and the bloomery and smithy fetch it from there.
    assert_eq!(case.place.buildings[0].stock[charcoal], 24);
    case.protection.free = stock_rows(&case.place).unwrap();
    case.setup_work(0, 0, charcoal_recipe, Q::ZERO);
    case.setup_work(1, 0, iron_recipe, Q::from(2));
    case.setup_work(2, 0, tool_recipe, Q::ONE);
    case.day(&rules)
        .run(date(769, 1, 3, 12), Hour::Noon)
        .unwrap();
    assert_eq!(case.ledger.gross_recipe[iron], 2);
    assert_eq!(case.ledger.gross_recipe[tools], 0);
    case.commit(&rules);
    assert_eq!(case.place.buildings[0].stock[charcoal], 12);
    assert_eq!(case.place.buildings[1].stock[iron], 2);
    case.protection.free = stock_rows(&case.place).unwrap();
    case.setup_work(1, 0, iron_recipe, Q::ZERO);
    case.setup_work(2, 0, tool_recipe, Q::ONE);
    case.day(&rules)
        .run(date(769, 1, 4, 12), Hour::Noon)
        .unwrap();
    assert_eq!(case.ledger.gross_recipe[tools], 1);
    case.commit(&rules);
    case.finish(&rules);
}
