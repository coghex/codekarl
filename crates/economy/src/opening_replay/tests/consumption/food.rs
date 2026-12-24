use super::super::super::consumption::food::{food, ranking, salt};
use super::*;
use crate::swap_tests::account;

#[test]
fn cohort_and_empty_cells_food_needs_are_exact() {
    let rules = shipped();
    let mut place = fixture(&rules, 1);
    people(&mut place, 0, 0, 3);
    place.pops[0].cells.women.infants = 3;
    assert_eq!(historical::daily_kcal(&rules, &place, 0).unwrap(), 2800);
    assert_eq!(
        historical::daily_kcal(&rules, &place, 0).unwrap(),
        crate::food_energy::household_burn(&rules, &place, 0)
            .unwrap()
            .total
    );
    people(&mut place, 0, 1, 2);
    assert_eq!(historical::daily_kcal(&rules, &place, 0).unwrap(), 7200);
}

#[test]
fn aged_whole_milk_opening_and_food_pantry_spoilage_balance() {
    let rules = shipped();
    let mut place = fixture(&rules, 1);
    let milk = good(&rules, "cow_milk");
    place.pops[0].stock[milk] = 1;
    place.pops[0]
        .consumption
        .stock_spoilage
        .set(u32::try_from(milk).unwrap(), 500_000);
    let mut case = Case::new(&rules, place);
    let (mut draw, history) = case.draw(&rules);
    food(&mut draw, 0, &mut history.pops[0], &ranking(&rules), 2400).unwrap();
    assert_eq!(
        case.history.pops[0].food[milk],
        historical::FoodBucket {
            kcal: 600,
            age: 300_000_000
        }
    );
    assert_eq!(case.ledger.opened_food_kcal[milk], 3000);
    assert_eq!(case.ledger.food_consumed_kcal[milk], 2400);
    assert_eq!(case.ledger.household_opened[milk], 1);
    case.history.spoil_food(&rules, &mut case.ledger).unwrap();
    assert_eq!(
        case.history.pops[0].food[milk],
        historical::FoodBucket::default()
    );
    assert_eq!(case.ledger.food_pantry_spoiled_kcal[milk], 600);
    case.finish(&rules);
}

#[test]
fn pantry_first_then_all_source_tiers_and_perishability_within_each() {
    let mut rules = shipped();
    let (milk, oats) = (good(&rules, "cow_milk"), good(&rules, "oats"));
    for g in [milk, oats] {
        rules.goods[g].kcal = 1000;
    }
    let mut place = fixture(&rules, 1);
    let barn = owned(&rules, &mut place, "barn", 0);
    let farm = owned(&rules, &mut place, "farm", 0);
    let house = storehouse(&rules, &mut place);
    place.pops[0].stock[milk] = 1;
    place.pops[0].stock[oats] = 1;
    account(&mut place, house, 0, milk, 1);
    account(&mut place, house, 0, oats, 1);
    place.buildings[barn].stock[milk] = 1;
    place.buildings[farm].stock[oats] = 1;
    communal(&mut place, house, milk, 1);
    let mut case = Case::new(&rules, place);
    let (mut draw, history) = case.draw(&rules);
    let ranking = ranking(&rules);
    let h = &mut history.pops[0];
    food(&mut draw, 0, h, &ranking, 500).unwrap();
    assert_eq!(draw.place.pops[0].stock[milk], 0);
    food(&mut draw, 0, h, &ranking, 500).unwrap();
    assert_eq!(draw.place.pops[0].stock[oats], 1);
    food(&mut draw, 0, h, &ranking, 1000).unwrap();
    assert_eq!(draw.place.pops[0].stock[oats], 0);
    food(&mut draw, 0, h, &ranking, 1000).unwrap();
    assert_eq!(
        draw.place.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0][milk],
        0
    );
    assert_eq!(
        draw.place.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0][oats],
        1
    );
    food(&mut draw, 0, h, &ranking, 1000).unwrap();
    assert_eq!(
        draw.place.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0][oats],
        0
    );
    food(&mut draw, 0, h, &ranking, 1000).unwrap();
    assert_eq!(draw.place.buildings[farm].stock[oats], 0);
    assert_eq!(draw.place.buildings[barn].stock[milk], 1);
    food(&mut draw, 0, h, &ranking, 1000).unwrap();
    assert_eq!(draw.place.buildings[barn].stock[milk], 0);
    assert_eq!(
        draw.place.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .communal[milk],
        1
    );
    food(&mut draw, 0, h, &ranking, 1000).unwrap();
    assert_eq!(draw.place.buildings[house].stock[milk], 0);
    case.finish(&rules);
}

#[test]
fn communal_food_allowances_are_fixed_by_pre_loop_owner_weights() {
    let rules = shipped();
    let mut place = fixture(&rules, 2);
    owned(&rules, &mut place, "farm", 0);
    owned(&rules, &mut place, "farm", 1);
    let house = storehouse(&rules, &mut place);
    let milk = good(&rules, "cow_milk");
    communal(&mut place, house, milk, 3);
    let mut case = Case::new(&rules, place);
    let (mut draw, hist) = case.draw(&rules);
    let ranking = ranking(&rules);
    food(&mut draw, 0, &mut hist.pops[0], &ranking, 9000).unwrap();
    assert_eq!(draw.place.buildings[house].stock[milk], 1);
    assert_eq!(draw.ledger.household_opened[milk], 2);
    food(&mut draw, 1, &mut hist.pops[1], &ranking, 6000).unwrap();
    assert_eq!(draw.place.buildings[house].stock[milk], 0);
    assert_eq!(draw.ledger.household_opened[milk], 3);
    case.finish(&rules);
}

#[test]
fn annual_recipe_protection_prevents_household_eating_owned_input() {
    let mut rules = shipped();
    let mi = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|m| m.id == "butter_making")
        .unwrap();
    let method = &mut rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[mi];
    method.recipes = vec![recipes::synthetic(
        crate::RecipeInput::Good("oats".into()),
        1,
    )];
    method.containers_per_output.clear();
    let mut place = fixture(&rules, 1);
    let mut building = farm(&rules, &[("butter_making", 1)], "pasture");
    building.heir = Some(0);
    let oats = good(&rules, "oats");
    building.stock[oats] = 1;
    place.buildings.push(building);
    let mut case = Case::new(&rules, place);
    let (mut draw, history) = case.draw(&rules);
    food(&mut draw, 0, &mut history.pops[0], &ranking(&rules), 2400).unwrap();
    assert_eq!(draw.place.buildings[0].stock[oats], 1);
    assert_eq!(draw.ledger.household_opened[oats], 0);
    case.finish(&rules);
}

#[test]
fn salt_draw_uses_first_owned_building_and_retires_its_make() {
    let rules = shipped();
    let mut place = fixture(&rules, 1);
    let g = good(&rules, "sea_salt");
    for _ in 0..2 {
        let b = owned(&rules, &mut place, "farm", 0);
        place.buildings[b].stock[g] = 1;
    }
    let mut case = Case::new(&rules, place);
    case.make = made_and_kept(&rules, &case.place, &[(0, g, 1)]);
    let (mut draw, history) = case.draw(&rules);
    salt(&mut draw, 0, &mut history.pops[0]).unwrap();
    assert_eq!(case.history.pops[0].salt, 975);
    assert_eq!(case.place.buildings[0].stock[g], 0);
    assert_eq!((case.make.kept[0][g], case.make.made[0][g]), (0, 1));
    assert_eq!(case.place.buildings[1].stock[g], 1);
    case.finish(&rules);
}

#[test]
fn stale_heir_is_not_rewritten_when_valid_owner_eats() {
    let rules = shipped();
    let mut place = fixture(&rules, 2);
    people(&mut place, 1, 0, 0);
    let b = owned(&rules, &mut place, "farm", 0);
    place.buildings[b].opening_owner = Some(0);
    place.buildings[b].heir = Some(1);
    let g = good(&rules, "cow_milk");
    place.buildings[b].stock[g] = 1;
    let before = place.clone();
    let mut case = Case::new(&rules, place);
    let (mut draw, history) = case.draw(&rules);
    food(&mut draw, 0, &mut history.pops[0], &ranking(&rules), 2400).unwrap();
    assert_eq!(draw.place.buildings[b].stock[g], 0);
    case.finish(&rules);
    case.place.buildings[b].stock[g] = 1;
    assert!(case.place == before);
}

#[test]
fn historical_pantry_above_sixty_days_excludes_non_labourer_from_alms() {
    let rules = shipped();
    let mut place = fixture(&rules, 1);
    place.pops[0].kind = "peasant".into();
    let milk = good(&rules, "cow_milk");
    let mut history = Households::new(&rules, &place);
    history.pops[0].food[milk].kcal = 61 * 2400;
    assert_eq!(
        Receipts::new(&rules, &place)
            .historical_alms_order(&rules, &place)
            .unwrap(),
        [0]
    );
    assert!(
        Receipts::with_food(&rules, &place, &history)
            .historical_alms_order(&rules, &place)
            .unwrap()
            .is_empty()
    );
    assert_eq!(place.pops[0].consumption.pantry_kcal[milk], 0);
}
