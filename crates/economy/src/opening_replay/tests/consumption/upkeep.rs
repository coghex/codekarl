use super::super::super::consumption::upkeep::Plan;
use super::*;
use crate::{
    supply::{Input, Purpose, reserve::upkeep_purposes},
    swap_tests::account,
};

fn purpose(input: Input) -> Purpose {
    Purpose {
        input,
        target: Q::ONE,
        daily_use: None,
        backed: BTreeMap::new(),
        makes: Vec::new(),
    }
}

#[test]
fn one_annual_unit_accumulates_until_day_365() {
    let rules = shipped();
    let g = good(&rules, "hardwood");
    let mut place = fixture(&rules, 1);
    let b = owned(&rules, &mut place, "farm", 0);
    place.buildings[b].stock[g] = 1;
    let mut case = Case::new(&rules, place);
    let plan = Plan::new(&rules, &purpose(Input::Good(g)), 365).unwrap();
    let mut balance = Q::ZERO;
    let (mut draw, _) = case.draw(&rules);
    for day in 1..=365 {
        plan.day(&mut draw, b, &mut balance).unwrap();
        assert_eq!(draw.place.buildings[b].stock[g], u64::from(day < 365));
    }
    assert_eq!(balance, Q::ZERO);
    case.finish(&rules);
}

/// The replay opens whole goods: a load of hardwood mends what three and a third faggots do (CK-825).
#[test]
fn ck825_walls_take_a_load_for_what_it_weighs_against_faggots() {
    let rules = shipped();
    let brush = good(&rules, "brushwood");
    let wood = good(&rules, "hardwood");
    let walls = || Input::BuildingClass("wood".into());
    for (units, faggots, used, left) in [
        (7, 0, [0, 2], Q::from_signed(332, 1000)),
        (7, 20, [7, 0], Q::ZERO),
        // Less than a load is due in the whole year, so none is opened.
        (3, 0, [0, 0], Q::from(3_u64)),
    ] {
        let mut place = fixture(&rules, 1);
        let b = owned(&rules, &mut place, "farm", 0);
        place.buildings[b].stock[brush] = faggots;
        place.buildings[b].stock[wood] = 20;
        let mut case = Case::new(&rules, place);
        let due = Purpose {
            target: Q::from(units),
            ..purpose(walls())
        };
        let plan = Plan::new(&rules, &due, 365).unwrap();
        let mut balance = Q::ZERO;
        let (mut draw, _) = case.draw(&rules);
        for _ in 1..=365 {
            plan.day(&mut draw, b, &mut balance).unwrap();
        }
        let opened = &draw.ledger.upkeep_opened;
        assert_eq!([opened[brush], opened[wood]], used, "{units} {faggots}");
        assert_eq!(balance, left, "{units} {faggots}");
        case.finish(&rules);
    }
}

#[test]
fn held_member_sets_the_upkeep_threshold_and_absent_members_expire() {
    let mut rules = shipped();
    let absent = good(&rules, "oats");
    let full = good(&rules, "barley");
    let class = "historical_test";
    for (g, supply) in [(absent, 500), (full, 1000)] {
        rules.goods[g].tags.push(class.into());
        rules.goods[g].supplies.insert(class.into(), supply);
    }
    let plan = Plan::new(
        &rules,
        &purpose(Input::Class {
            id: class.into(),
            quality: BTreeMap::new(),
        }),
        365,
    )
    .unwrap();
    for held in [0, 1] {
        let mut place = fixture(&rules, 1);
        let b = owned(&rules, &mut place, "farm", 0);
        place.buildings[b].stock[full] = held;
        let mut case = Case::new(&rules, place);
        let mut balance = Q::ZERO;
        let (mut draw, _) = case.draw(&rules);
        for day in 1..=730 {
            plan.day(&mut draw, b, &mut balance).unwrap();
            assert_eq!(
                draw.place.buildings[b].stock[full],
                if day < 365 { held } else { 0 }
            );
            assert!(balance < Q::ONE);
        }
        assert_eq!(draw.ledger.upkeep_opened[full], held);
        assert_eq!(balance, Q::ZERO);
        case.finish(&rules);
    }
}

#[test]
fn year_zero_recordless_storage_upkeep_retires_stock_and_age_but_not_personal_accounts() {
    let mut rules = shipped();
    let g = good(&rules, "hardwood");
    let key = u32::try_from(g).unwrap();
    rules
        .building_class_values
        .get_mut("wood")
        .unwrap()
        .insert("hardwood".into(), 1000);
    for kind in ["storehouse", "barn", "granary"] {
        rules
            .building_costs
            .get_mut(kind)
            .unwrap()
            .get_mut("wattle_clay")
            .unwrap()
            .wood = 7300;
    }
    let mut place = fixture(&rules, 1);
    let house = storehouse(&rules, &mut place);
    communal(&mut place, house, g, 5);
    account(&mut place, house, 0, g, 7);
    place.buildings[house]
        .recipe_state
        .communal_spoilage
        .set(key, 250_000);
    for kind in ["barn", "granary"] {
        let b = owned(&rules, &mut place, kind, 0);
        place.buildings[b].stock[g] = 5;
        place.buildings[b]
            .recipe_state
            .stock_spoilage
            .set(key, 250_000);
    }
    let mut case = Case::new(&rules, place);
    let made = (0..case.place.buildings.len())
        .map(|b| (b, g, 5))
        .collect::<Vec<_>>();
    case.make = made_and_kept(&rules, &case.place, &made);
    let (mut draw, history) = case.draw(&rules);
    for building in &draw.place.buildings {
        assert!(building.level_records.is_empty());
        let zero = upkeep_purposes(&rules, building, 0, &draw.prices).unwrap();
        let one = upkeep_purposes(&rules, building, 1, &draw.prices).unwrap();
        assert_eq!(zero.len(), one.len());
        for (a, b) in zero.iter().zip(&one) {
            assert_eq!(a.target, b.target);
        }
        assert!(zero.iter().any(
            |purpose| matches!(&purpose.input, Input::BuildingClass(class) if class == "wood")
                && purpose.target == Q::from(365_u64)
        ));
    }
    history.upkeep.day(&mut draw, 0).unwrap();
    let house = &draw.place.buildings[house];
    let accounts = house.storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.communal[g], 4);
    assert_eq!(accounts.pops[0][g], 7);
    assert_eq!(house.stock[g], 11);
    assert_eq!(house.recipe_state.communal_spoilage.get(key), 200_000);
    for b in &draw.place.buildings[1..] {
        assert_eq!(b.stock[g], 4);
        assert_eq!(b.recipe_state.stock_spoilage.get(key), 200_000);
    }
    assert_eq!(draw.ledger.upkeep_opened[g], 3);
    // A building's own upkeep is not what it made for others (CK-689).
    assert!(draw.make.kept.iter().all(|row| row[g] == 4));
    assert!(draw.make.made.iter().all(|row| row[g] == 4));
    case.finish(&rules);
}

#[test]
fn container_purposes_are_excluded_from_upkeep_but_other_purposes_remain() {
    let rules = shipped();
    let b = farm(&rules, &[("butter_making", 1)], "pasture");
    let definition = rules
        .buildings
        .iter()
        .find(|definition| definition.id == b.kind)
        .unwrap();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let all = crate::supply::annual_targets(&rules, definition, &b, 1, &prices).unwrap();
    let is_container =
        |purpose: &Purpose| matches!(&purpose.input, Input::Class { id, .. } if id == "container");
    assert!(all.iter().any(is_container));
    let upkeep = upkeep_purposes(&rules, &b, 1, &prices).unwrap();
    assert!(!upkeep.is_empty());
    assert!(!upkeep.iter().any(is_container));
}
