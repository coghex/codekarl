use super::super::super::consumption::{
    comfort::consume,
    food::{food, ranking},
};
use super::*;

#[test]
fn comfort_credits_one_ale_opened_as_food_then_draws_six() {
    let rules = shipped();
    let mut place = fixture(&rules, 1);
    people(&mut place, 0, 100, 0);
    place.pops[0].kind = "labourer".into();
    let ale = good(&rules, "ale");
    place.pops[0].stock[ale] = 7;
    let mut case = Case::new(&rules, place);
    let (mut draw, history) = case.draw(&rules);
    food(
        &mut draw,
        0,
        &mut history.pops[0],
        &ranking(&rules),
        rules.goods[ale].kcal,
    )
    .unwrap();
    consume(&mut draw, 0, &mut history.pops[0]).unwrap();
    assert_eq!(draw.ledger.household_opened[ale], 7);
    assert_eq!(history.pops[0].comfort[ale], q(14, 100));
    case.finish(&rules);
}

#[test]
fn fractional_labourer_ale_entitlement_draws_twenty_six_in_365_formula_days() {
    let rules = shipped();
    let mut place = fixture(&rules, 1);
    place.pops[0].kind = "labourer".into();
    let ale = good(&rules, "ale");
    place.pops[0].stock[ale] = 26;
    let mut case = Case::new(&rules, place);
    for _ in 0..365 {
        let (mut draw, hist) = case.draw(&rules);
        consume(&mut draw, 0, &mut hist.pops[0]).unwrap();
    }
    assert_eq!(case.ledger.household_opened[ale], 26);
    assert_eq!(case.history.pops[0].comfort[ale], q(61, 1000));
    case.finish(&rules);
}

#[test]
fn shipped_clergy_herbs_use_comfort_without_stock_then_ticking_with_stock() {
    let rules = shipped();
    let mut place = fixture(&rules, 1);
    people(&mut place, 0, 100, 0);
    place.pops[0].kind = "clergy".into();
    let herbs = good(&rules, "herbs");
    let mut case = Case::new(&rules, place);
    let (mut draw, hist) = case.draw(&rules);
    consume(&mut draw, 0, &mut hist.pops[0]).unwrap();
    assert_eq!(hist.pops[0].comfort[herbs], q(44, 100));
    assert_eq!(draw.ledger.household_opened[herbs], 0);
    case.place.pops[0].stock[herbs] = 1;
    case.ledger.gross_raw[herbs] = 1;
    case.ledger.gross_produced[herbs] = 1;
    let (mut draw, hist) = case.draw(&rules);
    consume(&mut draw, 0, &mut hist.pops[0]).unwrap();
    assert_eq!(hist.pops[0].comfort[herbs], q(4, 100));
    assert_eq!(draw.ledger.household_opened[herbs], 1);
    case.finish(&rules);
}

#[test]
fn ticking_dominance_personal_only_and_comfort_dominance_owned_source() {
    let mut rules = shipped();
    rules
        .ticking_rates_million
        .get_mut("herbs")
        .unwrap()
        .insert("clergy".into(), 30000);
    let herbs = good(&rules, "herbs");
    for personal in [0, 1] {
        let mut place = fixture(&rules, 1);
        people(&mut place, 0, 100, 0);
        place.pops[0].kind = "clergy".into();
        place.pops[0].stock[herbs] = personal;
        let b = owned(&rules, &mut place, "farm", 0);
        place.buildings[b].stock[herbs] = 5;
        let mut case = Case::new(&rules, place);
        case.history.pops[0].comfort[herbs] = q(6, 10);
        let (mut draw, history) = case.draw(&rules);
        consume(&mut draw, 0, &mut history.pops[0]).unwrap();
        assert_eq!(draw.ledger.household_opened[herbs], 1);
        assert_eq!(
            draw.place.buildings[b].stock[herbs],
            if personal == 1 { 5 } else { 4 }
        );
        assert_eq!(
            history.pops[0].comfort[herbs],
            if personal == 1 { q(6, 10) } else { q(4, 100) }
        );
        case.finish(&rules);
    }
}

#[test]
fn positive_comfort_and_ticking_use_maximum_not_sum() {
    let rules = shipped();
    let mut place = fixture(&rules, 1);
    people(&mut place, 0, 100, 0);
    place.pops[0].kind = "clergy".into();
    let herbs = good(&rules, "herbs");
    place.pops[0].stock[herbs] = 1;
    let mut case = Case::new(&rules, place);
    let (mut draw, hist) = case.draw(&rules);
    consume(&mut draw, 0, &mut hist.pops[0]).unwrap();
    assert_eq!(hist.pops[0].comfort[herbs], q(6, 10));
    assert_eq!(draw.ledger.household_opened[herbs], 0);
    case.finish(&rules);
}

#[test]
fn ck728_the_year_before_burns_a_nobles_light_from_its_own_stock_tallow_first() {
    let rules = shipped();
    let mut place = fixture(&rules, 1);
    // The list gives 1,050 nobles 8.82 of light a day, more than the 8.4 they burn: three pounds of tallow and a pound of wax, and
    // 0.82 waits.
    people(&mut place, 0, 1050, 0);
    place.pops[0].kind = "noble".into();
    let (tallow, wax) = (good(&rules, "tallow"), good(&rules, "beeswax"));
    place.pops[0].stock[tallow] = 3;
    place.pops[0].stock[wax] = 2;
    let farm = owned(&rules, &mut place, "farm", 0);
    place.buildings[farm].stock[tallow] = 5;
    let mut case = Case::new(&rules, place);
    let (mut draw, hist) = case.draw(&rules);
    consume(&mut draw, 0, &mut hist.pops[0]).unwrap();
    assert_eq!(draw.ledger.household_opened[tallow], 3);
    assert_eq!(draw.ledger.household_opened[wax], 1);
    assert_eq!(hist.pops[0].comfort[wax], q(82, 100));
    assert_eq!(draw.place.buildings[farm].stock[tallow], 5);
    case.finish(&rules);
}

#[test]
fn ck729_the_year_before_draws_a_listed_class_from_the_home_then_the_account_then_the_buildings() {
    let rules = shipped();
    let mut place = fixture(&rules, 1);
    // 1,000 monks burn eight of light a day, as much as their list gives.
    people(&mut place, 0, 1000, 0);
    place.pops[0].kind = "clergy".into();
    let (tallow, wax) = (good(&rules, "tallow"), good(&rules, "beeswax"));
    place.pops[0].stock[tallow] = 1;
    let house = owned(&rules, &mut place, "storehouse", 0);
    let mut accounts = crate::empty_storehouse_accounts(&rules, 1);
    accounts.pops[0][tallow] = 1;
    place.buildings[house].storehouse_accounts = Some(accounts);
    place.buildings[house].stock.fill(0);
    place.buildings[house].stock[tallow] = 1;
    let monastery = owned(&rules, &mut place, "monastery", 0);
    place.buildings[monastery].stock[tallow] = 1;
    place.buildings[monastery].stock[wax] = 9;
    let mut case = Case::new(&rules, place);
    let (mut draw, hist) = case.draw(&rules);
    consume(&mut draw, 0, &mut hist.pops[0]).unwrap();
    assert_eq!(draw.ledger.household_opened[tallow], 3);
    assert_eq!(draw.ledger.household_opened[wax], 1);
    assert_eq!(hist.pops[0].comfort[wax], q(0, 1));
    assert_eq!(draw.place.buildings[monastery].stock[wax], 8);
    case.finish(&rules);
}
